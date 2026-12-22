//! What only shows with a piece of the client replaced.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error, ServerConfig, SignatureScheme};
use tokio::net::TcpListener;

use super::tls::TlsConfigs;
use super::*;

const BLOCKED: Duration = Duration::from_secs(3);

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

async fn client_that_blocks() -> (Client, Outgoing) {
    let shared = Shared {
        idle: Arc::default(),
        tls: Arc::new(TlsConfigs::verified_by(Arc::new(Blocking))),
    };
    let client = Client {
        shared: Arc::new(shared),
    };
    // In numbers: with all of them at once, looking up a name takes most of the limit.
    let address = format!("https://127.0.0.1:{}/", server().await);
    (client, Outgoing::new("GET", &address, &[], "").unwrap())
}

async fn a_limit_passes() {
    let (client, outgoing) = client_that_blocks().await;
    let limits = Limits {
        connect: Duration::from_millis(600),
        whole: None,
    };
    let terms = Terms {
        limits,
        ..Terms::default()
    };
    let started = Instant::now();
    let state = client.send(outgoing, terms).ended().await;
    assert!(started.elapsed() < BLOCKED / 2, "{:?}", started.elapsed());
    assert!(
        matches!(&state, SendState::Failed(failure)
            if failure.error.phase == Phase::Tls
                && matches!(failure.error.problem, SendProblem::TimedOut { .. })),
        "{state:?}"
    );
}

async fn a_cancel_is_heard() {
    let (client, outgoing) = client_that_blocks().await;
    let started = Instant::now();
    let mut sending = client.send(outgoing, Terms::default());
    tokio::time::sleep(Duration::from_millis(300)).await;
    sending.cancel();
    assert!(matches!(sending.ended().await, SendState::Cancelled));
    assert!(started.elapsed() < BLOCKED / 2, "{:?}", started.elapsed());
}

/// A blocked thread only holds the rest up when it was the one looking after the timers, about
/// one time in ten. So it is tried many times, each with threads of its own.
#[test]
fn neither_a_limit_nor_a_cancel_waits_for_a_verification_that_blocks() {
    std::thread::scope(|scope| {
        for at in 0..40 {
            scope.spawn(move || {
                let mut runtime = tokio::runtime::Builder::new_multi_thread();
                let runtime = runtime.worker_threads(2).enable_all().build().unwrap();
                if at % 2 == 0 {
                    runtime.block_on(a_limit_passes());
                } else {
                    runtime.block_on(a_cancel_is_heard());
                }
            });
        }
    });
}
