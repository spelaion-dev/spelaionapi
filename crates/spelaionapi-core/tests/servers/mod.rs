//! The tests' own servers, in this process and on every system: one that does with each
//! connection what the test says, byte by byte, and one with TLS that speaks HTTP/1.1 or HTTP/2.
//! What only a separate machine shows is tested against `testing/docker` (`send_docker.rs`).
#![allow(dead_code)] // Each test file uses a part of it.

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use hyper::body::{Body, Frame, Incoming};
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, KeyUsagePurpose};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use spelaionapi_core::conversation::{Conversation, Head, Piece, Text};
use spelaionapi_core::send::{
    Answer, Client, Limits, Outgoing, SendState, Sending, Terms, TlsSettings,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio_rustls::TlsAcceptor;

/// What has reached a server: the first line of each request, and how many connections.
#[derive(Clone, Default)]
pub struct Seen {
    requests: Arc<Mutex<Vec<String>>>,
    connections: Arc<AtomicUsize>,
    agreed: Arc<Mutex<Vec<(String, String)>>>,
}

impl Seen {
    fn note(&self, request: &str) {
        self.requests.lock().unwrap().push(request.to_owned());
    }

    /// How many requests have `what` in their first line.
    pub fn times(&self, what: &str) -> usize {
        let requests = self.requests.lock().unwrap();
        requests.iter().filter(|line| line.contains(what)).count()
    }

    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    /// The version and the cipher of TLS of each connection, as `TLSv1_3` and
    /// `TLS13_AES_256_GCM_SHA384`.
    pub fn agreed(&self) -> Vec<(String, String)> {
        self.agreed.lock().unwrap().clone()
    }
}

pub struct Server {
    pub port: u16,
    pub seen: Seen,
    /// The certificates that it shows, its own first. Empty in clear.
    pub shows: Vec<CertificateDer<'static>>,
}

/// A connection that a test's server is attending.
pub struct Talk {
    pub stream: BufReader<TcpStream>,
    /// 0 for the first connection.
    pub number: usize,
    seen: Seen,
}

impl Talk {
    /// The lines of the next request up to the empty one, or `None` when the connection ends.
    /// Its body is not read.
    pub async fn head(&mut self) -> Option<Vec<String>> {
        let mut lines: Vec<String> = Vec::new();
        loop {
            let mut line = String::new();
            if self.stream.read_line(&mut line).await.ok()? == 0 {
                return None;
            }
            let line = line.trim_end();
            if line.is_empty() {
                self.seen.note(&lines[0]);
                return Some(lines);
            }
            lines.push(line.to_owned());
        }
    }

    pub async fn body(&mut self, length: usize) -> Vec<u8> {
        let mut body = vec![0; length];
        self.stream.read_exact(&mut body).await.unwrap();
        body
    }

    /// A client that has gone is not the server's problem.
    pub async fn write(&mut self, bytes: impl AsRef<[u8]>) {
        let _ = self.stream.get_mut().write_all(bytes.as_ref()).await;
    }

    pub async fn answer(&mut self, body: &str) {
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
        self.write(head + body).await;
    }

    /// Waits until the client ends the connection.
    pub async fn left(&mut self) {
        let mut rest = [0; 1024];
        while matches!(self.stream.read(&mut rest).await, Ok(read) if read > 0) {}
    }
}

/// A server in clear that gives each connection to `attend`.
pub async fn server<F>(attend: impl Fn(Talk) -> F + Send + 'static) -> Server
where
    F: Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Seen::default();
    let ours = seen.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let number = ours.connections.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(attend(Talk {
                stream: BufReader::new(stream),
                number,
                seen: ours.clone(),
            }));
        }
    });
    Server {
        port,
        seen,
        shows: Vec::new(),
    }
}

/// A server that answers every request with its own first line.
pub async fn parrot() -> Server {
    server(|mut talk| async move {
        while let Some(head) = talk.head().await {
            talk.answer(&head[0]).await;
        }
    })
    .await
}

/// What is between a client and a server, and can go quiet without closing anything, as a VPN or
/// a NAT does.
pub struct Between {
    pub port: u16,
    connections: Arc<AtomicUsize>,
    quiet: watch::Sender<usize>,
}

impl Between {
    /// Nothing more that the client says by its first `connections` arrives, until fewer are
    /// told.
    pub fn hold(&self, connections: usize) {
        self.quiet.send_replace(connections);
    }

    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

pub async fn between(server: &Server) -> Between {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let to = server.port;
    let connections = Arc::new(AtomicUsize::new(0));
    let quiet = watch::Sender::new(0);
    let (ours, told) = (connections.clone(), quiet.subscribe());
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let number = ours.fetch_add(1, Ordering::SeqCst);
            let server = TcpStream::connect(("127.0.0.1", to)).await.unwrap();
            let (mut said, mut to_client) = client.into_split();
            let (mut answered, mut to_server) = server.into_split();
            let mut told = told.clone();
            tokio::spawn(async move {
                let mut bytes = vec![0; 16 * 1024];
                while let Ok(read @ 1..) = said.read(&mut bytes).await {
                    if told.wait_for(|quiet| number >= *quiet).await.is_err()
                        || to_server.write_all(&bytes[..read]).await.is_err()
                    {
                        return;
                    }
                }
            });
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut answered, &mut to_client).await;
            });
        }
    });
    Between {
        port,
        connections,
        quiet,
    }
}

/// A port of this machine where nothing listens: the one that a connection goes out from. One
/// that is only bound would do on Windows and Linux, but macOS does not answer who calls it.
pub fn closed_port() -> ClosedPort {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let from = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (to, _) = listener.accept().unwrap();
    ClosedPort {
        number: from.local_addr().unwrap().port(),
        _kept: (from, to),
    }
}

/// It is taken, and nothing listens in it: whoever calls is refused, and no other test is given it.
pub struct ClosedPort {
    pub number: u16,
    _kept: (std::net::TcpStream, std::net::TcpStream),
}

/// A body whose pieces come when the test sends them.
pub struct Pieces(mpsc::Receiver<Bytes>);

impl Pieces {
    pub fn whole(body: impl Into<Bytes>) -> Self {
        let (send, pieces) = mpsc::channel(1);
        send.try_send(body.into()).unwrap();
        Self(pieces)
    }

    pub fn channel() -> (mpsc::Sender<Bytes>, Self) {
        let (send, pieces) = mpsc::channel(1);
        (send, Self(pieces))
    }
}

impl Body for Pieces {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0
            .poll_recv(cx)
            .map(|piece| piece.map(|piece| Ok(Frame::data(piece))))
    }
}

/// An authority of the test's own, that no system trusts.
pub struct Authority {
    pub certificate: CertificateDer<'static>,
    issuer: Issuer<'static, KeyPair>,
    /// Whether its servers want a client certificate, of its own.
    pub asks_who: bool,
    /// Whether the certificates that it makes are of version 1.
    pub old: bool,
    /// Whether its servers show a certificate whose key they do not have.
    pub lies: bool,
    /// Whether its servers show its own certificate after theirs.
    pub shows_itself: bool,
    /// The version of TLS that its servers speak, when it is only one.
    pub only: Option<&'static rustls::SupportedProtocolVersion>,
}

/// `certificate` as one of version 1, which says neither its version nor any extension. Who
/// issued it did not sign that.
fn of_version_1(certificate: &[u8]) -> CertificateDer<'static> {
    /// The values in a DER, each one whole, and where what is in it starts.
    fn values(mut from: &[u8]) -> Vec<(&[u8], usize)> {
        let mut values = Vec::new();
        while !from.is_empty() {
            let more = usize::from(from[1].saturating_sub(0x80));
            let start = 2 + more;
            let long = from[2..start]
                .iter()
                .fold(0, |len, byte| len * 256 + usize::from(*byte));
            let len = if more == 0 { from[1].into() } else { long };
            values.push((&from[..start + len], start));
            from = &from[start + len..];
        }
        values
    }
    fn sequence(inside: &[u8]) -> Vec<u8> {
        let len = u16::try_from(inside.len()).unwrap().to_be_bytes();
        [&[0x30, 0x82], &len[..], inside].concat()
    }
    let (whole, start) = values(certificate)[0];
    let parts = values(&whole[start..]);
    let (signed, start) = parts[0];
    let kept: Vec<u8> = values(&signed[start..])
        .into_iter()
        .filter(|(value, _)| !matches!(value[0], 0xA0 | 0xA3))
        .flat_map(|(value, _)| value.to_vec())
        .collect();
    let all = [sequence(&kept), parts[1].0.to_vec(), parts[2].0.to_vec()].concat();
    sequence(&all).into()
}

/// Days from today a certificate is valid: Apple's systems refuse one of more than 825.
pub const VALID: (i64, i64) = (-2, 90);

impl Authority {
    pub fn new() -> Self {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(Vec::new()).unwrap();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "A test's CA");
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        dated(&mut params, VALID);
        let certificate = params.self_signed(&key).unwrap().der().clone();
        let issuer = Issuer::new(params, key);
        Self {
            certificate,
            issuer,
            asks_who: false,
            old: false,
            lies: false,
            shows_itself: false,
            only: None,
        }
    }

    /// A client certificate and its key, as PEM.
    pub fn client(&self) -> (String, String) {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(Vec::new()).unwrap();
        params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        dated(&mut params, VALID);
        let certificate = self.made(&params, &key);
        (
            pem("CERTIFICATE", &certificate),
            pem("PRIVATE KEY", &key.serialize_der()),
        )
    }

    fn made(&self, params: &CertificateParams, key: &KeyPair) -> CertificateDer<'static> {
        let certificate = params.signed_by(key, &self.issuer).unwrap().der().clone();
        if self.old {
            of_version_1(&certificate)
        } else {
            certificate
        }
    }

    pub fn pem(&self) -> String {
        pem("CERTIFICATE", &self.certificate)
    }

    /// And the certificates that it shows.
    fn server(
        &self,
        names: &[&str],
        valid: (i64, i64),
        alpn: &[&str],
    ) -> (Arc<ServerConfig>, Vec<CertificateDer<'static>>) {
        let key = KeyPair::generate().unwrap();
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let mut params = CertificateParams::new(names).unwrap();
        params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.use_authority_key_identifier_extension = true;
        dated(&mut params, valid);
        let certificate = self.made(&params, &key);
        let own = if self.lies {
            KeyPair::generate().unwrap()
        } else {
            key
        };
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let own = PrivateKeyDer::Pkcs8(own.serialize_der().into());
        let own = provider.key_provider.load_private_key(own).unwrap();
        let versions = self
            .only
            .map_or(rustls::ALL_VERSIONS.to_vec(), |one| vec![one]);
        let config = ServerConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&versions)
            .unwrap();
        let config = if self.asks_who {
            let mut ours = rustls::RootCertStore::empty();
            ours.add(self.certificate.clone()).unwrap();
            let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(ours), provider);
            config.with_client_cert_verifier(verifier.build().unwrap())
        } else {
            config.with_no_client_auth()
        };
        // Not `with_single_cert`, which takes neither an old one nor another's.
        let mut shows = vec![certificate];
        if self.shows_itself {
            shows.push(self.certificate.clone());
        }
        let shown = SingleCertAndKey::from(CertifiedKey::new(shows.clone(), own));
        let mut config = config.with_cert_resolver(Arc::new(shown));
        config.alpn_protocols = alpn.iter().map(|name| name.as_bytes().to_vec()).collect();
        (Arc::new(config), shows)
    }

    /// The terms of a send that trusts it.
    pub fn trusted(&self) -> Terms {
        Terms {
            tls: TlsSettings {
                authorities: vec![self.certificate.clone()],
                ..TlsSettings::default()
            },
            ..Terms::default()
        }
    }
}

fn pem(what: &str, der: &[u8]) -> String {
    let text = STANDARD.encode(der);
    let lines: Vec<_> = text
        .as_bytes()
        .chunks(64)
        .map(String::from_utf8_lossy)
        .collect();
    format!(
        "-----BEGIN {what}-----\n{}\n-----END {what}-----\n",
        lines.join("\n")
    )
}

fn dated(params: &mut CertificateParams, (from, to): (i64, i64)) {
    let today = time::OffsetDateTime::now_utc();
    params.not_before = today + time::Duration::days(from);
    params.not_after = today + time::Duration::days(to);
}

/// What a server with TLS answers, or how it resets that request's stream.
pub type Answered = Result<Response<Pieces>, h2::Error>;

/// A server with TLS, with a certificate for `names`, that speaks the first of `alpn` that the
/// client does too.
pub async fn secure<F>(
    authority: &Authority,
    names: &[&str],
    valid: (i64, i64),
    alpn: &[&str],
    attend: impl Fn(Request<Incoming>) -> F + Send + Sync + 'static,
) -> Server
where
    F: Future<Output = Answered> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (config, shows) = authority.server(names, valid, alpn);
    let acceptor = TlsAcceptor::from(config);
    let seen = Seen::default();
    let ours = seen.clone();
    let attend = Arc::new(attend);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            ours.connections.fetch_add(1, Ordering::SeqCst);
            let (acceptor, attend, ours) = (acceptor.clone(), attend.clone(), ours.clone());
            tokio::spawn(async move {
                // A client that does not trust it goes away here.
                let stream = match acceptor.accept(stream).into_fallible().await {
                    Ok(stream) => stream,
                    Err((_, mut stream)) => {
                        // To close with something left to read would lose what it was told.
                        let _ = stream.shutdown().await;
                        let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
                        return;
                    }
                };
                let tls = stream.get_ref().1;
                let http2 = tls.alpn_protocol() == Some(b"h2");
                ours.agreed.lock().unwrap().push((
                    format!("{:?}", tls.protocol_version().unwrap()),
                    format!("{:?}", tls.negotiated_cipher_suite().unwrap().suite()),
                ));
                let service = service_fn(move |request: Request<Incoming>| {
                    ours.note(&format!(
                        "{} {} {:?}",
                        request.method(),
                        request.uri(),
                        request.version()
                    ));
                    attend(request)
                });
                let io = TokioIo::new(stream);
                if http2 {
                    let server = hyper::server::conn::http2::Builder::new(TokioExecutor::new());
                    let _ = server.serve_connection(io, service).await;
                } else {
                    let server = hyper::server::conn::http1::Builder::new();
                    let _ = server.serve_connection(io, service).await;
                }
            });
        }
    });
    Server { port, seen, shows }
}

pub fn get(address: impl AsRef<str>) -> Outgoing {
    Outgoing::new("GET", address.as_ref(), &[], "").unwrap()
}

pub fn within(connect: u64, whole: Option<u64>) -> Terms {
    Terms {
        limits: Limits {
            connect: Duration::from_millis(connect),
            whole: whole.map(Duration::from_millis),
        },
        ..Terms::default()
    }
}

/// The end of a send, which has to come: a test never waits for ever.
pub async fn end(sending: &mut Sending) -> SendState {
    tokio::time::timeout(Duration::from_secs(30), sending.ended())
        .await
        .expect("the send never ended")
}

/// Sends a GET and waits for its end.
pub async fn fetch(client: &Client, address: impl AsRef<str>, terms: Terms) -> SendState {
    end(&mut client.send(get(address), terms)).await
}

/// A whole body, for one that is short.
pub fn text(answer: &Answer) -> String {
    String::from_utf8(answer.body.bytes(0, usize::MAX).unwrap()).unwrap()
}

/// Waits, for a while, until `true`.
pub async fn until(what: &str, holds: impl Fn() -> bool) {
    for _ in 0..500 {
        if holds() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("it never happened: {what}");
}

/// A text as it is shown and copied.
pub fn told(text: &Text) -> String {
    let one = |piece: &Piece| match piece {
        Piece::Said(said) => said.clone(),
        Piece::Hidden { .. } => "***".to_owned(),
        Piece::File { bytes } => format!("[{bytes}]"),
    };
    text.iter().map(one).collect()
}

pub fn lines(head: &Head) -> Vec<String> {
    head.lines.iter().map(told).collect()
}

/// All that there is to see and to copy of it.
pub fn all_of(conversation: &Conversation) -> String {
    let mut all = format!("{conversation:?}\n");
    for exchange in &conversation.exchanges {
        let opened = &exchange.opened;
        let mut texts: Vec<&Text> = vec![&exchange.to];
        texts.extend(&opened.name);
        texts.extend(&opened.addresses);
        texts.extend(&opened.connected);
        for says in opened
            .certificates
            .iter()
            .filter_map(|one| one.says.as_ref())
        {
            texts.extend([&says.subject, &says.issuer]);
            texts.extend(&says.names);
        }
        texts.extend(&exchange.sent.lines);
        texts.extend(exchange.body.iter().filter_map(|body| body.text.as_ref()));
        texts.extend(&exchange.came.lines);
        for text in texts {
            all += &told(text);
            all.push('\n');
            // What each one is called is shown too.
            for piece in text {
                if let Piece::Hidden { name, .. } = piece {
                    all += name;
                    all.push('\n');
                }
            }
        }
    }
    all
}
