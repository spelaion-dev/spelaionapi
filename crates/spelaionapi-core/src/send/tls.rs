//! TLS: whom to trust, and why a server is not. The system decides (ADR-003), and nothing here
//! turns that off: there is no such setting.

use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::task::{Context, Poll};

use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{AlertDescription, CertificateError, ClientConfig, Error as TlsError};
use rustls_platform_verifier::Verifier;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use super::error::{SendProblem, TlsProblem, chain};

/// How a server is verified. A connection opened with one is never used with another.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct TlsSettings {
    /// Authorities trusted besides the system's, for these sends alone.
    pub authorities: Vec<CertificateDer<'static>>,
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
            .with_custom_certificate_verifier(verifier)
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
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = if settings.authorities.is_empty() {
        Verifier::new(provider.clone())?
    } else {
        Verifier::new_with_extra_roots(settings.authorities.iter().cloned(), provider.clone())?
    };
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        // `dangerous` is how rustls takes a verifier that is not its own: this is the system's.
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(config)
}

/// A server that wants a client certificate says so after the handshake (TLS 1.3), when the
/// request is already on its way and hyper no longer tells one error from another.
#[derive(Clone, Default)]
pub(super) struct Refusal(Arc<OnceLock<()>>);

impl Refusal {
    pub fn happened(&self) -> bool {
        self.0.get().is_some()
    }

    fn look(&self, error: &io::Error) {
        if matches!(
            tls_error(error),
            Some(TlsError::AlertReceived(
                AlertDescription::CertificateRequired
            ))
        ) {
            let _ = self.0.set(());
        }
    }
}

pub(super) struct Secured<S> {
    stream: TlsStream<S>,
    pub refusal: Refusal,
}

impl<S> Secured<S> {
    pub fn speaks_http2(&self) -> bool {
        self.stream.get_ref().1.alpn_protocol() == Some(b"h2")
    }
}

/// Secures `stream` with the server `name`, or says why not.
pub(super) async fn secure<S: AsyncRead + AsyncWrite + Unpin>(
    configs: &TlsConfigs,
    settings: &TlsSettings,
    name: &str,
    stream: S,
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
    match TlsConnector::from(config).connect(server, stream).await {
        Ok(stream) => Ok(Secured {
            stream,
            refusal: Refusal::default(),
        }),
        Err(error) => Err(failed(
            tls_error(&error).map_or(TlsProblem::Other, why),
            chain(&error),
        )),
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
        TlsError::PeerIncompatible(_)
        | TlsError::NoApplicationProtocol
        | TlsError::AlertReceived(
            AlertDescription::ProtocolVersion
            | AlertDescription::HandshakeFailure
            | AlertDescription::InsufficientSecurity
            | AlertDescription::NoApplicationProtocol,
        ) => TlsProblem::NothingInCommon,
        TlsError::AlertReceived(AlertDescription::CertificateRequired) => {
            TlsProblem::ClientCertificate
        }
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
        let read = Pin::new(&mut self.stream).poll_read(cx, buf);
        if let Poll::Ready(Err(error)) = &read {
            self.refusal.look(error);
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
