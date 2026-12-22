//! Where testing/docker's servers are, and the two servers this spike adds because no path of
//! theirs does it: one that closes an idle connection at a chosen moment, and one that refuses
//! every HTTP/2 stream.
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use rustls::ClientConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls_platform_verifier::Verifier;
use spelaion_transport::{
    AuthMethod, HopSpec, KnownHosts, NonInteractive, Route, RouteSpec, TransportError,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub const HTTP: u16 = 24401;
pub const HTTPS: u16 = 24402;
pub const MUTUAL: u16 = 24404;
pub const SILENT: u16 = 24405;
const BASTION: u16 = 24421;

pub fn keys() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testing/docker/keys")
}

fn provider() -> rustls::crypto::CryptoProvider {
    #[cfg(feature = "aws-lc-rs")]
    return rustls::crypto::aws_lc_rs::default_provider();
    #[cfg(not(feature = "aws-lc-rs"))]
    #[allow(deprecated)] // Since rustls 0.23.48, for having no post-quantum key exchange.
    return rustls::crypto::ring::default_provider();
}

/// The system's own verification, plus testing/docker's CA when `own_ca`.
pub fn tls(own_ca: bool, client: bool, protocols: &[&str]) -> Result<Arc<ClientConfig>> {
    let provider = Arc::new(provider());
    let roots = if own_ca {
        vec![CertificateDer::from_pem_file(keys().join("ca.pem")).context("ca.pem")?]
    } else {
        Vec::new()
    };
    let verifier = Verifier::new_with_extra_roots(roots, provider.clone())?;
    let builder = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier));
    let mut config = if client {
        builder.with_client_auth_cert(
            vec![CertificateDer::from_pem_file(keys().join("client.pem"))?],
            PrivateKeyDer::from_pem_file(keys().join("client-key.pem"))?,
        )?
    } else {
        builder.with_no_client_auth()
    };
    config.alpn_protocols = protocols.iter().map(|p| p.as_bytes().to_vec()).collect();
    Ok(Arc::new(config))
}

/// Both bastions, their keys checked against testing/docker's `known_hosts`.
pub async fn route() -> Result<Route, TransportError> {
    let hop = |host: &str, port| HopSpec {
        host: host.into(),
        port,
        user: "spelaion".into(),
        auth: vec![AuthMethod::Key],
        identity_file: Some(keys().join("id_ed25519")),
        certificate: None,
        password: None,
        command: None,
    };
    let spec = RouteSpec {
        hops: vec![hop("127.0.0.1", BASTION), hop("bastion2", 22)],
        ..RouteSpec::default()
    };
    let known_hosts = KnownHosts {
        team_files: Vec::new(),
        user_file: Some(keys().join("known_hosts")),
        app_file: std::env::temp_dir().join("spelaionapi-http-spike-known_hosts"),
    };
    Route::connect(&spec, &known_hosts, Arc::new(NonInteractive)).await
}

/// Answers the first request of each connection and closes it `after` that, without having
/// announced it. Notes the path of every other request that arrives in the meantime, and
/// closes without answering it.
pub async fn closes_when_idle(after: Duration) -> Result<(u16, Arc<Mutex<HashSet<String>>>)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let arrived = Arc::new(Mutex::new(HashSet::new()));
    let noted = arrived.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let noted = noted.clone();
            tokio::spawn(async move {
                // Every request of this spike fits in one read, and has no body.
                let mut buffer = [0u8; 4096];
                let _ = socket.read(&mut buffer).await;
                let answer = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok";
                let _ = socket.write_all(answer).await;
                if let Ok(Ok(read)) = tokio::time::timeout(after, socket.read(&mut buffer)).await
                    && let Some(path) = String::from_utf8_lossy(&buffer[..read]).split(' ').nth(1)
                {
                    noted.lock().expect("not poisoned").insert(path.to_string());
                }
            });
        }
    });
    Ok((port, arrived))
}

/// HTTP/2 without TLS: every request arrives, is counted, and is reset with REFUSED_STREAM.
pub async fn refuses_every_stream() -> Result<(u16, Arc<AtomicUsize>)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let arrived = Arc::new(AtomicUsize::new(0));
    let count = arrived.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let count = count.clone();
            tokio::spawn(async move {
                let Ok(mut connection) = h2::server::handshake(socket).await else {
                    return;
                };
                while let Some(Ok((_, mut respond))) = connection.accept().await {
                    count.fetch_add(1, Ordering::SeqCst);
                    respond.send_reset(h2::Reason::REFUSED_STREAM);
                }
            });
        }
    });
    Ok((port, arrived))
}

/// Takes one connection, and gives back the head of the request as it came by the wire.
pub async fn raw() -> Result<(u16, tokio::task::JoinHandle<Result<String>>)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let head = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await?;
        let mut seen = Vec::new();
        let mut buffer = [0u8; 4096];
        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
            let read = socket.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            seen.extend_from_slice(&buffer[..read]);
        }
        socket
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n")
            .await?;
        Ok(String::from_utf8_lossy(&seen).into_owned())
    });
    Ok((port, head))
}
