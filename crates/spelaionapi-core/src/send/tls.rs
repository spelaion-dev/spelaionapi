//! TLS: whom to trust, who this side says it is, and why a server is not trusted. The system
//! decides (ADR-003), unless the terms of a send say that its server is not verified: that is
//! asked for send by send, and never for all of them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::task::{Context, Poll};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::sign::{CertifiedKey, SigningKey, SingleCertAndKey};
use rustls::{
    AlertDescription, CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName,
    Error as TlsError, ProtocolVersion, SignatureScheme,
};
use rustls_platform_verifier::Verifier;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use super::error::{SendProblem, TlsProblem, chain};
use super::overheard::{Agreed, Listening};
use super::tls_certificate::PublicKey;

/// How a server is verified. A connection opened with one is never used with another.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct TlsSettings {
    /// Authorities trusted besides the system's, for these sends alone.
    pub authorities: Vec<CertificateDer<'static>>,
    /// Who this side is, for a server that asks.
    pub identity: Option<ClientIdentity>,
    /// Whether anybody can be the server: its certificate is not looked at.
    pub unverified: bool,
}

/// A client certificate and its private key, which are of each other.
#[derive(Clone)]
pub struct ClientIdentity(Arc<Identity>);

struct Identity {
    /// Its own first, and then the ones of who signed it.
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
    signs: Arc<dyn SigningKey>,
}

/// Why a certificate and a key are no identity. It says nothing of the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IdentityProblem {
    #[error("the key is not the certificate's")]
    AnotherKey,
    #[error("the key is of a kind that cannot be used, or is damaged")]
    BadKey,
    #[error("the certificate cannot be used")]
    BadCertificate,
}

impl ClientIdentity {
    pub fn new(
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<Self, IdentityProblem> {
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        let signs = provider
            .key_provider
            .load_private_key(key.clone_key())
            .map_err(|_| IdentityProblem::BadKey)?;
        let own = chain.first().ok_or(IdentityProblem::BadCertificate)?;
        let own = PublicKey::of(own).map_err(|_| IdentityProblem::BadCertificate)?;
        if signs.public_key().is_some_and(|key| *key != *own.whole) {
            return Err(IdentityProblem::AnotherKey);
        }
        Ok(Self(Arc::new(Identity { chain, key, signs })))
    }
}

impl PartialEq for ClientIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.0.chain == other.0.chain && self.0.key == other.0.key
    }
}

impl Eq for ClientIdentity {}

impl Hash for ClientIdentity {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.chain.hash(state);
    }
}

/// Its key is never written.
impl fmt::Debug for ClientIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ClientIdentity(…)")
    }
}

/// The configuration of each settings in use: making one reads the system's authorities.
#[derive(Default)]
pub(super) struct TlsConfigs {
    made: Mutex<HashMap<TlsSettings, Arc<ClientConfig>>>,
}

impl TlsConfigs {
    /// With the default settings verified by `verifier`.
    #[cfg(test)]
    pub fn verified_by(verifier: Arc<dyn rustls::client::danger::ServerCertVerifier>) -> Self {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Noting(verifier)))
            .with_no_client_auth();
        let made = HashMap::from([(TlsSettings::default(), Arc::new(config))]);
        Self {
            made: Mutex::new(made),
        }
    }

    fn of(&self, settings: &TlsSettings) -> Result<Arc<ClientConfig>, TlsError> {
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(config) = made.get(settings) {
            return Ok(config.clone());
        }
        let config = Arc::new(configure(settings)?);
        made.insert(settings.clone(), config.clone());
        Ok(config)
    }
}

fn configure(settings: &TlsSettings) -> Result<ClientConfig, TlsError> {
    let TlsSettings {
        authorities,
        identity,
        unverified,
    } = settings;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier: Arc<dyn ServerCertVerifier> = if *unverified {
        Arc::new(Anybody(provider.clone()))
    } else if authorities.is_empty() {
        Arc::new(Verifier::new(provider.clone())?)
    } else {
        let authorities = authorities.iter().cloned();
        Arc::new(Verifier::new_with_extra_roots(
            authorities,
            provider.clone(),
        )?)
    };
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        // `dangerous` is how rustls takes a verifier that is not its own: this is the system's,
        // but for a send that is not verified.
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Noting(verifier)));
    let mut config = match identity {
        Some(ClientIdentity(identity)) => {
            // They were found to be of each other already.
            let shown = CertifiedKey::new(identity.chain.clone(), identity.signs.clone());
            config.with_client_cert_resolver(Arc::new(SingleCertAndKey::from(shown)))
        }
        None => config.with_no_client_auth(),
    };
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(config)
}

tokio::task_local! {
    /// What the server of a handshake showed. When it is not believed, nobody else says it.
    static SHOWN: RefCell<Vec<CertificateDer<'static>>>;
}

/// Verifies as the one that it has, whatever that says, and notes what was shown.
#[derive(Debug)]
struct Noting(Arc<dyn ServerCertVerifier>);

impl ServerCertVerifier for Noting {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        let _ = SHOWN.try_with(|shown| {
            let all = [end_entity].into_iter().chain(intermediates);
            *shown.borrow_mut() = all.map(|one| one.clone().into_owned()).collect();
        });
        self.0
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        self.0.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        self.0.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_verify_schemes()
    }

    fn requires_raw_public_keys(&self) -> bool {
        self.0.requires_raw_public_keys()
    }

    fn root_hint_subjects(&self) -> Option<&[DistinguishedName]> {
        self.0.root_hint_subjects()
    }
}

/// Takes any certificate. The server still has to prove that it has the key of the one that it
/// shows, as TLS says: only who it is goes unknown.
#[derive(Debug)]
struct Anybody(Arc<CryptoProvider>);

impl ServerCertVerifier for Anybody {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        let algorithms = &self.0.signature_verification_algorithms;
        PublicKey::of(cert)?.verify_tls12(message, dss, algorithms)?;
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        let algorithms = &self.0.signature_verification_algorithms;
        PublicKey::of(cert)?.verify_tls13(message, dss, algorithms)?;
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// A server that wants a client certificate, or does not accept the one that it is shown, says so
/// after the handshake (TLS 1.3), when the request is already on its way and hyper no longer
/// tells one error from another.
#[derive(Clone, Default)]
pub(super) struct Refusal {
    why: Arc<OnceLock<TlsProblem>>,
    /// Whether this side has a certificate to show.
    has_identity: bool,
}

impl Refusal {
    pub fn why(&self) -> Option<TlsProblem> {
        self.why.get().copied()
    }

    fn look(&self, error: &io::Error, was_heard: bool) {
        let Some(TlsError::AlertReceived(alert)) = tls_error(error) else {
            return;
        };
        if let Some(why) = of_the_client(*alert, self.has_identity, was_heard) {
            let _ = self.why.set(why);
        }
    }
}

/// What `alert` says of this side's certificate, if it does. After the server `was_heard`, some
/// can be of something else.
fn of_the_client(
    alert: AlertDescription,
    has_identity: bool,
    was_heard: bool,
) -> Option<TlsProblem> {
    match alert {
        AlertDescription::CertificateRequired => Some(TlsProblem::ClientCertificate),
        AlertDescription::BadCertificate
        | AlertDescription::UnsupportedCertificate
        | AlertDescription::CertificateRevoked
        | AlertDescription::CertificateExpired
        | AlertDescription::CertificateUnknown
        | AlertDescription::UnknownCA
            if has_identity =>
        {
            Some(TlsProblem::ClientCertificateRefused)
        }
        AlertDescription::AccessDenied | AlertDescription::DecryptError
            if has_identity && !was_heard =>
        {
            Some(TlsProblem::ClientCertificateRefused)
        }
        // Not our enum: rustls adds to it.
        _ => None,
    }
}

pub(super) struct Secured<S> {
    stream: TlsStream<S>,
    pub refusal: Refusal,
    was_heard: bool,
}

impl<S> Secured<S> {
    pub fn speaks_http2(&self) -> bool {
        self.stream.get_ref().1.alpn_protocol() == Some(b"h2")
    }

    fn agreed(&self, is_verified: bool) -> Option<Agreed> {
        let connection = self.stream.get_ref().1;
        let version = match connection.protocol_version()? {
            ProtocolVersion::TLSv1_2 => "TLS 1.2".to_owned(),
            ProtocolVersion::TLSv1_3 => "TLS 1.3".to_owned(),
            // Not our enum, and this client speaks no other.
            other => format!("{other:?}"),
        };
        let cipher = connection.negotiated_cipher_suite()?.suite();
        let cipher = cipher.as_str().map_or(format!("{cipher:?}"), str::to_owned);
        let protocol = connection.alpn_protocol();
        Some(Agreed {
            version,
            // rustls says the version there too. Nobody else does.
            cipher: match cipher.strip_prefix("TLS13_") {
                Some(name) => format!("TLS_{name}"),
                None => cipher,
            },
            protocol: protocol.map(|name| String::from_utf8_lossy(name).into_owned()),
            is_verified,
        })
    }
}

/// Secures `stream` with the server `name`, or says why not. What it showed is told to `listening`
/// either way.
pub(super) async fn secure<S: AsyncRead + AsyncWrite + Unpin>(
    configs: &TlsConfigs,
    settings: &TlsSettings,
    name: &str,
    stream: S,
    listening: &Listening,
) -> Result<Secured<S>, SendProblem> {
    let failed = |reason, detail| SendProblem::Tls {
        host: name.to_owned(),
        reason,
        detail,
    };
    let config = configs
        .of(settings)
        .map_err(|error| failed(TlsProblem::Other, chain(&error)))?;
    let server = ServerName::try_from(name.to_owned())
        .map_err(|error| failed(TlsProblem::OtherName, chain(&error)))?;
    let has_identity = settings.identity.is_some();
    let shaken = async {
        let done = TlsConnector::from(config).connect(server, stream).await;
        (done, SHOWN.with(RefCell::take))
    };
    let (done, shown) = SHOWN.scope(RefCell::default(), shaken).await;
    listening.reached(|reached| reached.shown = shown);
    match done {
        Ok(stream) => {
            let secured = Secured {
                stream,
                refusal: Refusal {
                    why: Arc::default(),
                    has_identity,
                },
                was_heard: false,
            };
            let connection = secured.stream.get_ref().1;
            listening.reached(|reached| {
                // A server that was spoken to before is not verified again, and shows nothing.
                if let Some(shown) = connection.peer_certificates() {
                    reached.shown = shown.to_vec();
                }
                reached.tls = secured.agreed(!settings.unverified);
            });
            Ok(secured)
        }
        Err(error) => {
            let reason = match tls_error(&error) {
                Some(TlsError::AlertReceived(alert)) => {
                    of_the_client(*alert, has_identity, false).unwrap_or_else(|| of_alert(*alert))
                }
                Some(error) => why(error),
                None => TlsProblem::Other,
            };
            Err(failed(reason, chain(&error)))
        }
    }
}

fn tls_error(error: &io::Error) -> Option<&TlsError> {
    error.get_ref()?.downcast_ref()
}

fn why(error: &TlsError) -> TlsProblem {
    match error {
        TlsError::InvalidCertificate(certificate) => match certificate {
            CertificateError::UnknownIssuer => TlsProblem::Untrusted,
            CertificateError::Expired | CertificateError::ExpiredContext { .. } => {
                TlsProblem::Expired
            }
            CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
                TlsProblem::NotValidYet
            }
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
                TlsProblem::OtherName
            }
            CertificateError::Revoked => TlsProblem::Revoked,
            CertificateError::Other(said) => said_by_macos(&said.0.to_string()),
            // Not our enum: rustls adds to it.
            _ => TlsProblem::BadCertificate,
        },
        TlsError::InvalidMessage(_) => TlsProblem::NotTls,
        TlsError::PeerIncompatible(_) | TlsError::NoApplicationProtocol => {
            TlsProblem::NothingInCommon
        }
        TlsError::AlertReceived(alert) => of_alert(*alert),
        _ => TlsProblem::Other,
    }
}

/// What the server said to end the handshake, but for what it says of this side's certificate.
fn of_alert(alert: AlertDescription) -> TlsProblem {
    match alert {
        AlertDescription::ProtocolVersion
        | AlertDescription::HandshakeFailure
        | AlertDescription::InsufficientSecurity
        | AlertDescription::NoApplicationProtocol => TlsProblem::NothingInCommon,
        // Not our enum: rustls adds to it.
        _ => TlsProblem::Other,
    }
}

/// What macOS says of a certificate, when `rustls-platform-verifier` does not tell it apart: its
/// text, and its number at the end.
fn said_by_macos(said: &str) -> TlsProblem {
    match said.rsplit_once(": ").map(|(_, number)| number) {
        // errSecCertificateExpired and errSecCertificateNotValidYet.
        Some("-67818") => TlsProblem::Expired,
        Some("-67819") => TlsProblem::NotValidYet,
        Some(_) | None => TlsProblem::BadCertificate,
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for Secured<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let read = Pin::new(&mut self.stream).poll_read(cx, buf);
        match &read {
            Poll::Ready(Err(error)) => self.refusal.look(error, self.was_heard),
            Poll::Ready(Ok(())) if buf.filled().len() > before => self.was_heard = true,
            Poll::Ready(Ok(())) | Poll::Pending => {}
        }
        read
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for Secured<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::Arc;

    use rustls::OtherError;

    use super::*;

    #[test]
    fn what_a_server_says_of_a_certificate_is_told_when_one_was_shown() {
        use AlertDescription::{AccessDenied, CertificateRequired, DecryptError, UnknownCA};
        let refused = Some(TlsProblem::ClientCertificateRefused);
        for (alert, has_identity, was_heard, expected) in [
            (UnknownCA, true, false, refused),
            (UnknownCA, true, true, refused),
            (UnknownCA, false, false, None),
            (DecryptError, true, false, refused),
            (AccessDenied, true, true, None),
            (
                CertificateRequired,
                false,
                false,
                Some(TlsProblem::ClientCertificate),
            ),
            (AlertDescription::InternalError, true, false, None),
        ] {
            let told = of_the_client(alert, has_identity, was_heard);
            assert_eq!(told, expected, "{alert:?}");
        }
    }

    #[test]
    fn what_macos_says_of_a_date_is_told_apart() {
        let told = |said: &str| {
            let said = OtherError(Arc::new(io::Error::other(said.to_owned())));
            why(&TlsError::InvalidCertificate(CertificateError::Other(said)))
        };
        let expired = "“a cert” certificate is expired: -67818";
        assert_eq!(told(expired), TlsProblem::Expired);
        assert_eq!(told("not yet: -67819"), TlsProblem::NotValidYet);
        for other in ["", "-67818", "a: -67843", "-67818: a"] {
            assert_eq!(told(other), TlsProblem::BadCertificate, "{other}");
        }
    }
}
