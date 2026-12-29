//! What goes and comes by the network in a send, noted as it does: how each connection was opened,
//! and the first lines and headers that really went and came by it. It has the send's secrets:
//! only `conversation` reads it, which takes them out.

use std::io::{self, IoSlice};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::task::{Context, Poll, ready};

use hyper::body::Body as _;
use hyper::header::{
    CONNECTION, CONTENT_LENGTH, HeaderMap, HeaderName, TE, TRANSFER_ENCODING, UPGRADE,
};
use hyper::{Method, Request, Response};
use rustls::pki_types::CertificateDer;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use super::payload::{Payload, Sent, Upload};
use super::way::Way;

/// What is noted of the lines and headers of a request, or of its answer. A server can say a lot
/// more than this before it is an error.
const MOST_HEAD: usize = 64 * 1024;

/// Every request of a send, in order: the one that was asked for, and each one that followed an
/// answer.
#[derive(Clone, Default)]
pub(crate) struct Overheard(Arc<Mutex<Vec<Listening>>>);

/// One of them, which is noted as it goes.
#[derive(Clone, Default)]
pub(crate) struct Listening(Arc<Mutex<Exchange>>);

/// A request and its answer, as far as they got.
#[derive(Clone, Default)]
pub(crate) struct Exchange {
    /// `https://api.test:8443`.
    pub to: String,
    pub reached: Reached,
    pub sent: Lines,
    pub body: SentBody,
    /// Whether it followed an answer: the server said its address.
    pub follows: bool,
    pub came: Lines,
}

/// How far a connection got while it was opened.
#[derive(Clone, Default)]
pub(crate) struct Reached {
    /// It was open from another send. What follows is from when it was opened.
    pub was_open: bool,
    /// What it goes by, which looks the name up at its end. `None`: it goes directly.
    pub way: Option<Way>,
    /// The name that was looked up, and what it gave, in the order that they are tried.
    pub name: Option<String>,
    pub addresses: Vec<SocketAddr>,
    /// The one that answered.
    pub connected: Option<SocketAddr>,
    /// The certificates that the server showed, its own first. Also when it was not believed.
    pub shown: Vec<CertificateDer<'static>>,
    pub tls: Option<Agreed>,
}

/// What both sides of TLS agreed on, by the names that everybody gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Agreed {
    pub version: String,
    pub cipher: String,
    /// `h2`. `None`: the server did not choose any.
    pub protocol: Option<String>,
    /// Whether the server was verified.
    pub is_verified: bool,
}

/// The first line of a request or of an answer, and its headers.
#[derive(Clone, Default)]
pub(crate) struct Lines {
    pub lines: Vec<Line>,
    /// Whether there was more.
    pub is_cut: bool,
    raw: Raw,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Line {
    /// What is no header: a first line, or something that is not HTTP.
    Whole(String),
    /// With the space that it has after its `:`.
    Header { name: String, value: String },
    /// More of the header before, as was done once.
    More(String),
    /// What there was of a line that never ended. It can have half of a secret, that nobody would
    /// know for one.
    Half(String),
}

/// The bytes of a head by HTTP/1.1, until the empty line that ends it.
#[derive(Clone, Default)]
struct Raw {
    bytes: Vec<u8>,
    /// Where the one that is coming starts: `100 Continue` goes before another.
    at: usize,
    is_over: bool,
}

/// The body of a request, as it is told: the start of what is text, and how long its files are.
#[derive(Clone, Default)]
pub(crate) struct SentBody {
    pub start: Vec<u8>,
    /// Where each file was in `start`, and its length.
    pub files: Vec<(usize, u64)>,
    pub len: u64,
    /// Whether `start` is not all of it.
    pub is_cut: bool,
    sent: Option<Sent>,
}

impl SentBody {
    /// Whether all of it was handed over.
    pub fn is_whole(&self) -> bool {
        self.len == 0 || self.sent.as_ref().is_some_and(|sent| sent.at().is_some())
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Overheard {
    /// The next request, to `to`.
    pub(super) fn next(&self, to: String) -> Listening {
        let mut all = lock(&self.0);
        let exchange = Exchange {
            to,
            follows: !all.is_empty(),
            ..Exchange::default()
        };
        let listening = Listening(Arc::new(Mutex::new(exchange)));
        all.push(listening.clone());
        listening
    }

    /// What there is until now.
    pub(crate) fn exchanges(&self) -> Vec<Exchange> {
        let all = lock(&self.0).clone();
        all.iter().map(Listening::told).collect()
    }
}

impl Listening {
    fn told(&self) -> Exchange {
        let mut told = lock(&self.0).clone();
        told.sent.read();
        told.came.read();
        told
    }

    /// It goes by a connection that is about to be opened.
    pub(super) fn opens(&self) {
        lock(&self.0).reached = Reached::default();
    }

    /// Notes something of how the connection is opened.
    pub(super) fn reached(&self, note: impl FnOnce(&mut Reached)) {
        note(&mut lock(&self.0).reached);
    }

    /// How it was opened, for whoever uses it again.
    pub(super) fn how(&self) -> Reached {
        lock(&self.0).reached.clone()
    }

    /// `body` goes now, and `sent` says how it does.
    pub(super) fn sends(&self, body: &Payload, sent: &Sent) {
        let mut told = body.start();
        told.sent = Some(sent.clone());
        lock(&self.0).body = told;
    }

    /// What went by HTTP/2, which is not text on its way.
    pub(super) fn sent(&self, lines: Vec<Line>) {
        lock(&self.0).sent.lines = lines;
    }

    /// The same of what came.
    pub(super) fn came<T>(&self, answer: &Response<T>) {
        let status = answer.status().as_str().to_owned();
        let mut room = MOST_HEAD;
        let mut has_room = |line: &Line| {
            let len = match line {
                Line::Header { name, value } => name.len() + value.len(),
                Line::Whole(text) | Line::More(text) | Line::Half(text) => text.len(),
            };
            let left = room.checked_sub(len);
            room = left.unwrap_or_default();
            left.is_some()
        };
        let all = [header(":status", &status)].into_iter();
        let all = all.chain(headers(answer.headers()));
        let lines: Vec<Line> = all.take_while(|line| has_room(line)).collect();
        let mut exchange = lock(&self.0);
        exchange.came.is_cut = lines.len() <= answer.headers().len();
        exchange.came.lines = lines;
    }
}

impl Lines {
    /// Its lines, of what was noted in bytes.
    fn read(&mut self) {
        if self.raw.bytes.is_empty() {
            return;
        }
        self.is_cut = self.raw.bytes.len() >= MOST_HEAD;
        let mut is_first = true;
        for line in self.raw.bytes.split_inclusive(|byte| *byte == b'\n') {
            let Some(line) = line.strip_suffix(b"\n") else {
                if !self.is_cut {
                    self.lines.push(Line::Half(text_of(line)));
                }
                break;
            };
            let line = text_of(line.strip_suffix(b"\r").unwrap_or(line));
            // It ends a head, and another one can follow it.
            if line.is_empty() {
                is_first = true;
                continue;
            }
            let read = match line.split_once(':') {
                _ if is_first => Line::Whole(line),
                _ if line.starts_with([' ', '\t']) => Line::More(line),
                Some((name, value)) => Line::Header {
                    name: name.to_owned(),
                    value: value.to_owned(),
                },
                None => Line::Whole(line),
            };
            self.lines.push(read);
            is_first = false;
        }
    }
}

impl Raw {
    fn hear(&mut self, bytes: &[u8]) {
        if self.is_over {
            return;
        }
        let from = self.bytes.len().saturating_sub(3).max(self.at);
        let room = MOST_HEAD - self.bytes.len();
        self.bytes
            .extend_from_slice(&bytes[..room.min(bytes.len())]);
        let mut from = from;
        while let Some(end) = end_of_head(&self.bytes, from) {
            if !is_interim(&self.bytes[self.at..end]) {
                self.bytes.truncate(end);
                self.is_over = true;
                return;
            }
            (self.at, from) = (end, end);
        }
        self.is_over = self.bytes.len() >= MOST_HEAD;
    }
}

/// Past the empty line that ends a head, looked for from `from`.
fn end_of_head(bytes: &[u8], from: usize) -> Option<usize> {
    let mut rest = from;
    loop {
        let line = rest + bytes[rest..].iter().position(|byte| *byte == b'\n')?;
        match &bytes[line + 1..] {
            [b'\n', ..] => return Some(line + 2),
            [b'\r', b'\n', ..] => return Some(line + 3),
            _ => rest = line + 1,
        }
    }
}

/// Whether `head` says that the answer comes later: `HTTP/1.1 100 Continue`.
fn is_interim(head: &[u8]) -> bool {
    let status = head
        .strip_prefix(b"HTTP/1.")
        .and_then(|rest| rest.get(2..5));
    status.is_some_and(|status| status.starts_with(b"1") && status != b"101")
}

/// What is written in `bytes`. What is not UTF-8 is what headers were once, a letter each byte: so
/// a secret that comes back in that is still known for one.
fn text_of(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|byte| char::from(*byte)).collect(),
    }
}

fn header(name: &str, value: &str) -> Line {
    Line::Header {
        name: name.to_owned(),
        value: format!(" {value}"),
    }
}

fn headers(headers: &HeaderMap) -> impl Iterator<Item = Line> {
    headers
        .iter()
        .map(|(name, value)| header(name.as_str(), &text_of(value.as_bytes())))
}

/// What hyper sends of `request` by HTTP/2, where the first line is headers too. What is of a
/// connection of HTTP/1.1 does not go, and how long the body is does.
pub(super) fn by_http2(request: &Request<Upload>) -> Vec<Line> {
    let uri = request.uri();
    let target = uri.path_and_query().map_or("/", |target| target.as_str());
    let authority = uri.authority().map_or("", |authority| authority.as_str());
    let mut lines = vec![
        header(":method", request.method().as_str()),
        header(":scheme", uri.scheme_str().unwrap_or("https")),
        header(":authority", authority),
        header(":path", target),
    ];
    let mut sent = request.headers().clone();
    let of_the_connection: Vec<HeaderName> = sent
        .get_all(CONNECTION)
        .iter()
        .filter_map(|names| names.to_str().ok())
        .flat_map(|names| names.split(','))
        .filter_map(|name| HeaderName::from_bytes(name.trim().as_bytes()).ok())
        .collect();
    let never = [
        CONNECTION,
        TRANSFER_ENCODING,
        UPGRADE,
        HeaderName::from_static("keep-alive"),
        HeaderName::from_static("proxy-connection"),
    ];
    for name in never.into_iter().chain(of_the_connection) {
        sent.remove(name);
    }
    if sent.get(TE).is_some_and(|value| value != "trailers") {
        sent.remove(TE);
    }
    let len = request.body().size_hint().exact().unwrap_or_default();
    let has_none = [Method::GET, Method::HEAD, Method::DELETE, Method::CONNECT];
    if len > 0 || !has_none.contains(request.method()) {
        sent.entry(CONTENT_LENGTH).or_insert_with(|| len.into());
    }
    lines.extend(headers(&sent));
    lines
}

/// Whoever hears what goes by a connection of HTTP/1.1, which has one request at a time. It does not
/// hold what was heard: the connection is kept after the send that it had is let go.
#[derive(Clone, Default)]
pub(super) struct Tap(Arc<Mutex<Weak<Mutex<Exchange>>>>);

impl Tap {
    /// What goes from now on is of that request.
    pub fn open(&self, listening: &Listening) {
        *lock(&self.0) = Arc::downgrade(&listening.0);
    }

    fn hear<'a>(
        &self,
        of: impl FnOnce(&mut Exchange) -> &mut Lines,
        bytes: impl Iterator<Item = &'a [u8]>,
    ) {
        let heard = lock(&self.0).upgrade();
        if let Some(exchange) = heard {
            let mut exchange = lock(&exchange);
            let raw = &mut of(&mut exchange).raw;
            bytes.for_each(|bytes| raw.hear(bytes));
        }
    }
}

/// A connection that is heard.
pub(super) struct Tapped<S> {
    stream: S,
    tap: Tap,
}

impl<S> Tapped<S> {
    pub fn new(stream: S) -> (Self, Tap) {
        let tap = Tap::default();
        let tapped = Self {
            stream,
            tap: tap.clone(),
        };
        (tapped, tap)
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Tapped<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        ready!(Pin::new(&mut self.stream).poll_read(cx, buf))?;
        let came = &buf.filled()[before..];
        self.tap
            .hear(|exchange| &mut exchange.came, [came].into_iter());
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Tapped<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let went = ready!(Pin::new(&mut self.stream).poll_write(cx, buf))?;
        let went_of = [&buf[..went]].into_iter();
        self.tap.hear(|exchange| &mut exchange.sent, went_of);
        Poll::Ready(Ok(went))
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let went = ready!(Pin::new(&mut self.stream).poll_write_vectored(cx, bufs))?;
        let mut left = went;
        let went_of = bufs.iter().map(|buf| {
            let of_it = left.min(buf.len());
            left -= of_it;
            &buf[..of_it]
        });
        self.tap.hear(|exchange| &mut exchange.sent, went_of);
        Poll::Ready(Ok(went))
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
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
    use super::*;

    fn lines(pieces: &[&str]) -> Lines {
        let mut lines = Lines::default();
        for piece in pieces {
            lines.raw.hear(piece.as_bytes());
        }
        lines.read();
        lines
    }

    fn written(lines: &Lines) -> Vec<String> {
        let one = |line: &Line| match line {
            Line::Whole(text) => format!("={text}"),
            Line::Header { name, value } => format!("{name}|{value}"),
            Line::More(text) => format!("+{text}"),
            Line::Half(text) => format!("~{text}"),
        };
        lines.lines.iter().map(one).collect()
    }

    #[test]
    fn a_head_is_heard_until_its_empty_line_however_it_is_cut() {
        let whole =
            "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nA: 1\r\nb:2\r\n\r\nbody: x\r\n\r\n";
        let expected = ["=HTTP/1.1 100 Continue", "=HTTP/1.1 200 OK", "A| 1", "b|2"];
        for at in 0..=whole.len() {
            let (start, end) = whole.split_at(at);
            assert_eq!(written(&lines(&[start, end])), expected, "{at}");
        }
        let one_by_one: Vec<&str> = whole.split_inclusive(|_| true).collect();
        assert_eq!(written(&lines(&one_by_one)), expected);
        let old = "HTTP/1.0 200 OK\nA: 1\n more\n\nbody";
        assert_eq!(
            written(&lines(&[old])),
            ["=HTTP/1.0 200 OK", "A| 1", "+ more"]
        );
        // It changes what is spoken: nothing of what follows is a head.
        let other = "HTTP/1.1 101 Switching Protocols\r\n\r\nhello\r\n\r\n";
        assert_eq!(written(&lines(&[other])).len(), 1);
    }

    #[test]
    fn what_is_no_http_is_heard_too_and_not_for_ever() {
        assert_eq!(written(&lines(&["SSH-2.0-x\r\n"])), ["=SSH-2.0-x"]);
        let long = lines(&["220 hello\r\n", &"x".repeat(MOST_HEAD), "\r\nmore"]);
        // The one that does not fit goes whole: it could have half of a secret.
        assert_eq!(written(&long), ["=220 hello"]);
        assert!(long.is_cut);
        assert!(long.raw.bytes.len() <= MOST_HEAD);
    }
}
