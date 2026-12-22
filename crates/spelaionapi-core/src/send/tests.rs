//! What only shows with a piece of the client replaced.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error, ServerConfig, SignatureScheme};
use tokio::net::TcpListener;

use super::tls::TlsConfigs;
use super::*;

const BLOCKED: Duration = Duration::from_secs(2);

/// Takes its time and its thread, as Windows does to ask whether a certificate was revoked.
#[derive(Debug)]
struct Blocking;

impl ServerCertVerifier for Blocking {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        std::thread::sleep(BLOCKED);
        Err(Error::General("too late".into()))
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("never asked".into()))
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("never asked".into()))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::aws_lc_rs::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// A server with TLS and a certificate of its own. It only shakes hands.
async fn server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let made = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
    let key = PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![made.cert.der().clone()], key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(acceptor.accept(stream));
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn neither_a_limit_nor_a_cancel_waits_for_a_verification_that_blocks() {
    let client = Client {
        shared: Arc::new(Shared {
            idle: Arc::default(),
            tls: Arc::new(TlsConfigs::verified_by(Arc::new(Blocking))),
        }),
    };
    let port = server().await;
    let outgoing = || Outgoing::new("GET", &format!("https://localhost:{port}/"), &[], "").unwrap();

    let started = Instant::now();
    let terms = Terms {
        limits: Limits {
            connect: Duration::from_millis(300),
            whole: None,
        },
        ..Terms::default()
    };
    let state = client.send(outgoing(), terms).ended().await;
    assert!(started.elapsed() < BLOCKED / 2, "{:?}", started.elapsed());
    assert!(
        matches!(&state, SendState::Failed(failure)
            if failure.error.phase == Phase::Tls
                && matches!(failure.error.problem, SendProblem::TimedOut { .. })),
        "{state:?}"
    );

    // The thread is free again.
    tokio::time::sleep(BLOCKED).await;
    let started = Instant::now();
    let mut sending = client.send(outgoing(), Terms::default());
    tokio::time::sleep(Duration::from_millis(300)).await;
    sending.cancel();
    assert!(matches!(sending.ended().await, SendState::Cancelled));
    assert!(started.elapsed() < BLOCKED / 2, "{:?}", started.elapsed());
}
