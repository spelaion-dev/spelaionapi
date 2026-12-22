//! The client the ADR proposes: one connection opened step by step, each step timed, and
//! hyper's connection-level API on top. No pool, no retry: nothing here sends twice.
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::{Body, Frame, SizeHint};
use hyper::client::conn::{TrySendError, http1, http2};
use hyper::{Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::ClientConfig;
use rustls::pki_types::ServerName;
use spelaion_transport::{Route, Target};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio_rustls::TlsConnector;

/// What a connection goes over.
pub trait Bytes2: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Bytes2 for T {}
type Stream = Box<dyn Bytes2>;

/// How long each part took. `None`: that part did not happen.
#[derive(Debug, Clone, Copy, Default)]
pub struct Timings {
    pub route: Option<Duration>,
    pub dns: Option<Duration>,
    pub tcp: Option<Duration>,
    pub tls: Option<Duration>,
    pub upload: Duration,
    pub wait: Duration,
    pub download: Duration,
}

/// A request body, in pieces, that notes when its last one was asked for. hyper asks for a piece
/// only when it has room, so that is about when the body was written. In one piece, a body of
/// any size would be "sent" at once and its time counted as the server's.
pub struct Timed {
    left: Bytes,
    ended: Arc<OnceLock<Instant>>,
}

const PIECE: usize = 64 * 1024;

impl Body for Timed {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        if self.left.is_empty() {
            return Poll::Ready(None);
        }
        let piece = PIECE.min(self.left.len());
        let piece = self.left.split_to(piece);
        if self.left.is_empty() {
            let _ = self.ended.set(Instant::now());
        }
        Poll::Ready(Some(Ok(Frame::data(piece))))
    }

    fn is_end_stream(&self) -> bool {
        self.left.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left.len() as u64)
    }
}

pub enum Sender {
    Http1(http1::SendRequest<Timed>),
    Http2(http2::SendRequest<Timed>),
}

pub struct Connection {
    pub sender: Sender,
    pub opened: Timings,
    /// What TLS agreed on: version, key exchange and cipher.
    pub agreed: String,
}

pub struct Answer {
    pub head: Response<()>,
    pub body: Bytes,
    pub timings: Timings,
}

/// Addresses by turns, IPv6 first, each a quarter of a second after the one before (RFC 8305):
/// a name whose first address does not answer does not stop the send. This machine's own
/// addresses answer at once or never, so there it is 25 ms: `localhost` is IPv6 first too, and
/// most servers under development listen on IPv4 only.
pub async fn connect_first(found: Vec<SocketAddr>) -> Result<TcpStream> {
    let (six, four): (Vec<_>, Vec<_>) = found.into_iter().partition(SocketAddr::is_ipv6);
    let mut addresses = Vec::new();
    let (mut six, mut four) = (six.into_iter(), four.into_iter());
    loop {
        match (six.next(), four.next()) {
            (None, None) => break,
            (a, b) => addresses.extend(a.into_iter().chain(b)),
        }
    }
    let apart = if addresses.iter().all(|address| address.ip().is_loopback()) {
        Duration::from_millis(25)
    } else {
        Duration::from_millis(250)
    };
    let mut waiting = addresses.into_iter().peekable();
    let mut attempts = JoinSet::new();
    let mut last = anyhow!("the name has no address");
    loop {
        if let Some(next) = waiting.next() {
            attempts.spawn(async move { (next, TcpStream::connect(next).await) });
        }
        let more = waiting.peek().is_some();
        tokio::select! {
            done = attempts.join_next() => match done {
                Some(Ok((_, Ok(stream)))) => return Ok(stream),
                Some(Ok((address, Err(error)))) => last = anyhow!("{address}: {error}"),
                Some(Err(error)) => return Err(error.into()),
                None if more => {}
                None => return Err(last),
            },
            () = tokio::time::sleep(apart), if more => {}
        }
    }
}

/// `Content-Type`, not `content-type`: hyper keeps names in lower case, and cannot send them as
/// they were typed.
fn http1() -> http1::Builder {
    let mut builder = http1::Builder::new();
    builder.title_case_headers(true);
    builder
}

/// Opens a connection to `host`, through `route` if there is one, timing each part. With a
/// route the name is resolved at its far end, so there is no DNS of ours to time.
pub async fn open(
    route: Option<&Route>,
    host: &str,
    port: u16,
    tls: Option<(&str, Arc<ClientConfig>)>,
) -> Result<Connection> {
    let mut opened = Timings::default();
    let stream: Stream = match route {
        Some(route) => {
            let started = Instant::now();
            let target = Target {
                host: host.into(),
                port,
            };
            let stream = route.stream(&target).await?;
            opened.tcp = Some(started.elapsed());
            Box::new(stream)
        }
        None => {
            let started = Instant::now();
            let found = tokio::net::lookup_host((host, port)).await?.collect();
            opened.dns = Some(started.elapsed());
            let started = Instant::now();
            let stream = connect_first(found).await?;
            stream.set_nodelay(true)?;
            opened.tcp = Some(started.elapsed());
            Box::new(stream)
        }
    };
    let Some((name, config)) = tls else {
        let (sender, connection) = http1().handshake(TokioIo::new(stream)).await?;
        tokio::spawn(connection);
        return Ok(Connection {
            sender: Sender::Http1(sender),
            opened,
            agreed: String::new(),
        });
    };
    let started = Instant::now();
    let stream = TlsConnector::from(config)
        .connect(ServerName::try_from(name.to_string())?, stream)
        .await
        .context("TLS")?;
    opened.tls = Some(started.elapsed());
    let (agreed, http2) = {
        let session = stream.get_ref().1;
        let agreed = format!(
            "{:?}, {:?}, {:?}",
            session.protocol_version().context("no version")?,
            session
                .negotiated_key_exchange_group()
                .context("no group")?
                .name(),
            session
                .negotiated_cipher_suite()
                .context("no cipher")?
                .suite(),
        );
        (agreed, session.alpn_protocol() == Some(b"h2"))
    };
    let io = TokioIo::new(stream);
    let sender = if http2 {
        let (sender, connection) = http2::handshake(TokioExecutor::new(), io).await?;
        tokio::spawn(connection);
        Sender::Http2(sender)
    } else {
        let (sender, connection) = http1().handshake(io).await?;
        tokio::spawn(connection);
        Sender::Http1(sender)
    };
    Ok(Connection {
        sender,
        opened,
        agreed,
    })
}

/// HTTP/2 without TLS, for the server of this spike that refuses every stream.
pub async fn open_http2_in_clear(port: u16) -> Result<Connection> {
    let stream = TcpStream::connect(("127.0.0.1", port)).await?;
    let (sender, connection) = http2::handshake(TokioExecutor::new(), TokioIo::new(stream)).await?;
    tokio::spawn(connection);
    Ok(Connection {
        sender: Sender::Http2(sender),
        opened: Timings::default(),
        agreed: String::new(),
    })
}

/// Why a request got no answer.
pub enum NotAnswered {
    /// hyper gave the request back: not a byte of it was written.
    Unsent(String),
    /// It was written, at least in part. Whether it arrived cannot be known.
    Unknown(String),
}

impl Connection {
    pub fn protocol(&self) -> &'static str {
        match self.sender {
            Sender::Http1(_) => "HTTP/1.1",
            Sender::Http2(_) => "HTTP/2.0",
        }
    }

    pub fn is_closed(&self) -> bool {
        match &self.sender {
            Sender::Http1(sender) => sender.is_closed(),
            Sender::Http2(sender) => sender.is_closed(),
        }
    }

    /// Waits until another request can go by this connection.
    pub async fn ready(&mut self) -> Result<()> {
        match &mut self.sender {
            Sender::Http1(sender) => sender.ready().await?,
            Sender::Http2(sender) => sender.ready().await?,
        }
        Ok(())
    }

    fn request(
        &self,
        method: &str,
        authority: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Bytes,
    ) -> Result<(Request<Timed>, Arc<OnceLock<Instant>>)> {
        let ended = Arc::new(OnceLock::new());
        let builder = Request::builder().method(method);
        // HTTP/1.1 sends the path and a Host; HTTP/2 takes both from the whole address.
        let mut builder = match self.sender {
            Sender::Http1(_) => builder.uri(path).header("host", authority),
            Sender::Http2(_) => builder.uri(format!("https://{authority}{path}")),
        };
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let body = Timed {
            left: body,
            ended: ended.clone(),
        };
        Ok((builder.body(body)?, ended))
    }

    /// Sends once, and reads the whole answer.
    pub async fn send(
        &mut self,
        method: &str,
        authority: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Bytes,
    ) -> Result<std::result::Result<Answer, NotAnswered>> {
        let (request, ended) = self.request(method, authority, path, headers, body)?;
        let started = Instant::now();
        let answered = match &mut self.sender {
            Sender::Http1(sender) => sender.try_send_request(request).await,
            Sender::Http2(sender) => sender.try_send_request(request).await,
        };
        let head_at = Instant::now();
        let response = match answered {
            Ok(response) => response,
            Err(error) => return Ok(Err(not_answered(error))),
        };
        let sent_at = ended.get().copied().unwrap_or(started).min(head_at);
        let (parts, body) = response.into_parts();
        let body = match body.collect().await {
            Ok(body) => body.to_bytes(),
            Err(error) => bail!("the body was cut: {}", chain(&error)),
        };
        let mut timings = self.opened;
        timings.upload = sent_at - started;
        timings.wait = head_at - sent_at;
        timings.download = head_at.elapsed();
        Ok(Ok(Answer {
            head: Response::from_parts(parts, ()),
            body,
            timings,
        }))
    }

    pub async fn get(&mut self, authority: &str, path: &str) -> Result<Answer> {
        match self.send("GET", authority, path, &[], Bytes::new()).await? {
            Ok(answer) => Ok(answer),
            Err(NotAnswered::Unsent(why)) => bail!("not sent: {why}"),
            Err(NotAnswered::Unknown(why)) => bail!("no answer: {why}"),
        }
    }
}

fn not_answered(mut error: TrySendError<Request<Timed>>) -> NotAnswered {
    let unsent = error.take_message().is_some();
    let why = chain(error.error());
    if unsent {
        NotAnswered::Unsent(why)
    } else {
        NotAnswered::Unknown(why)
    }
}

/// An error and everything under it, in one line.
pub fn chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut next = error.source();
    while let Some(error) = next {
        text = format!("{text}: {error}");
        next = error.source();
    }
    text
}
