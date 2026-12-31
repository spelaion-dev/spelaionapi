//! Opening a connection, one part after another: the name's addresses, TCP, TLS (ADR-003).

use std::future::poll_fn;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use hyper::client::conn::{http1, http2};
use hyper::header::{HeaderMap, HeaderName, HeaderValue};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::runtime::{Handle, RuntimeFlavor};
use tokio::task::{JoinSet, block_in_place};
use url::Host;

use super::error::{SendError, SendProblem, Unreached, chain};
use super::greeting::Greeted;
use super::idle::Key;
use super::lifecycle::{ConnectPhase, Lifecycle, Phase};
use super::outgoing::Server;
use super::payload::Upload;
use super::pulse::{ASKED_AFTER, Heard, Pulse};
use super::route::{Opened, Routes};
use super::sent_secrets::SentSecrets;
use super::tls::{Refusal, TlsConfigs, TlsSettings, secure};
use crate::collections::OnlyHttp;

/// Between the start of one address and the next (RFC 8305).
const APART: Duration = Duration::from_millis(250);
/// The same when every address is this machine's, which answers at once or never. `localhost` is
/// IPv6 first, and many servers under development listen on IPv4 only.
const APART_HERE: Duration = Duration::from_millis(25);

/// The most headers an answer may have, and the most they may take, by either version. Far more
/// than an API sends: they only keep one answer from filling the memory.
pub(super) const MOST_HEADERS: usize = 5_000;
pub(super) const MOST_HEADER_BYTES: usize = 400 * 1024;

/// Past its own limit, HTTP/2's library only says that something was wrong with the answer, or
/// ends the whole connection. So its limit is far above ours, which is looked at when the answer
/// is here (`has_too_many`).
const HTTP2_HEADER_BYTES: u32 = 8 * 1024 * 1024;

const A_DAY: Duration = Duration::from_secs(24 * 60 * 60);

pub(super) fn has_too_many(headers: &HeaderMap) -> bool {
    // `name: value` and the end of the line.
    let bytes = |(name, value): (&HeaderName, &HeaderValue)| name.as_str().len() + value.len() + 4;
    headers.len() > MOST_HEADERS || headers.iter().map(bytes).sum::<usize>() > MOST_HEADER_BYTES
}

pub(super) enum Sender {
    Http1(http1::SendRequest<Upload>),
    Http2(http2::SendRequest<Upload>, Pulse),
}

/// A connection open and ready for a request.
pub(super) struct Connection {
    pub sender: Sender,
    pub refusal: Refusal,
    /// The way that it goes by. `None`: directly.
    pub way: Option<Opened>,
    /// Whether it is to the proxy of `way`, which is asked for what is asked of the server.
    pub forwards: bool,
}

impl Connection {
    /// Whether another send can go by it.
    pub fn is_good(&self) -> bool {
        if self.way.as_ref().is_some_and(Opened::is_refused) {
            return false;
        }
        match &self.sender {
            Sender::Http1(sender) => !sender.is_closed(),
            Sender::Http2(sender, pulse) => !sender.is_closed() && !pulse.is_lost(),
        }
    }

    /// Waits until it can take another request. `false`: it never will.
    pub async fn ready(&mut self) -> bool {
        match &mut self.sender {
            Sender::Http1(sender) => sender.ready().await.is_ok(),
            Sender::Http2(sender, _) => sender.ready().await.is_ok(),
        }
    }
}

/// Opens a connection to the server of `key`, by its route if there is one. What whoever is on the
/// way is told is noted in `secrets` before it is, and is not in the error: they may repeat it as
/// they say why it failed.
pub(super) async fn open(
    key: Key,
    routes: Arc<Routes>,
    configs: Arc<TlsConfigs>,
    secrets: SentSecrets,
    lifecycle: Arc<Lifecycle>,
) -> Result<Connection, SendError> {
    // Apart from the ones of the request, of which nothing goes yet.
    let told = SentSecrets::default();
    secrets.note_way(&told);
    let opened = open_noting(key, &routes, &configs, &told, &lifecycle).await;
    opened.map_err(|error| told.out_of(error))
}

async fn open_noting(
    key: Key,
    routes: &Arc<Routes>,
    configs: &TlsConfigs,
    told: &SentSecrets,
    lifecycle: &Arc<Lifecycle>,
) -> Result<Connection, SendError> {
    let Key {
        environment,
        route,
        forwards,
        server,
        tls,
        http,
    } = key;
    let Some(route) = route else {
        let stream = directly(&server, lifecycle).await?;
        return speak(stream, &server, &tls, http, configs, lifecycle).await;
    };
    let way = routes
        .way_to(&environment, &route, &server, forwards, told, lifecycle)
        .await?;
    // Its name is looked up at the far end, and never here: what is asked of this network would
    // say where the person goes, and another server could have that name in it.
    let connection = if forwards {
        // All that is opened is the way: whether the server is reached is the proxy's to say.
        lifecycle.connecting(ConnectPhase::Route);
        let stream = routes.to_proxy(&way).await?;
        http1(stream, Refusal::default(), Phase::Route).await?
    } else {
        lifecycle.connecting(ConnectPhase::Tcp);
        let stream = routes.stream(&way, &server).await?;
        speak(stream, &server, &tls, http, configs, lifecycle).await?
    };
    Ok(Connection {
        way: Some(way),
        forwards,
        ..connection
    })
}

async fn directly(server: &Server, lifecycle: &Lifecycle) -> Result<TcpStream, SendError> {
    let addresses = find(server, lifecycle).await?;
    lifecycle.connecting(ConnectPhase::Tcp);
    connect(addresses).await.map_err(|error| {
        let problem = SendProblem::NotReached {
            host: server.name(),
            port: server.port,
            reason: unreached(&error),
            detail: chain(&error),
        };
        SendError::new(Phase::Tcp, problem)
    })
}

/// HTTP over `stream`, which goes to `server`, inside TLS if it is so. With `only`, that version and
/// never the other: a server that does not speak it is asked for nothing.
async fn speak<S>(
    stream: S,
    server: &Server,
    tls: &TlsSettings,
    only: Option<OnlyHttp>,
    configs: &TlsConfigs,
    lifecycle: &Lifecycle,
) -> Result<Connection, SendError>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let other = |phase, version| {
        let host = server.name();
        SendError::new(phase, SendProblem::OtherHttp { host, version })
    };
    if !server.secure {
        return match only {
            None | Some(OnlyHttp::Http1_1) => http1(stream, Refusal::default(), Phase::Tcp).await,
            Some(version @ OnlyHttp::Http2) => {
                let (stream, greeting) = Greeted::new(stream);
                let connection = http2(stream, Refusal::default(), Phase::Tcp).await?;
                match greeting.says_http2().await {
                    true => Ok(connection),
                    false => Err(other(Phase::Tcp, version)),
                }
            }
        };
    }
    lifecycle.connecting(ConnectPhase::Tls);
    let stream = aside(secure(configs, tls, only, &server.name(), stream))
        .await
        .map_err(|problem| SendError::new(Phase::Tls, problem))?;
    let refusal = stream.refusal.clone();
    match (stream.speaks_http2(), only) {
        (true, None | Some(OnlyHttp::Http2)) => http2(stream, refusal, Phase::Tls).await,
        // One that agrees on nothing speaks HTTP/1.1.
        (false, None | Some(OnlyHttp::Http1_1)) => http1(stream, refusal, Phase::Tls).await,
        (true, Some(version @ OnlyHttp::Http1_1)) | (false, Some(version @ OnlyHttp::Http2)) => {
            Err(other(Phase::Tls, version))
        }
    }
}

async fn http2<S>(stream: S, refusal: Refusal, phase: Phase) -> Result<Connection, SendError>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let (stream, pulse) = Heard::new(stream);
    let (sender, connection) = http2::Builder::new(TokioExecutor::new())
        .timer(TokioTimer::new())
        .keep_alive_interval(ASKED_AFTER)
        .keep_alive_while_idle(true)
        // hyper would end the sends that are waiting too. Whether the connection is used again
        // is decided by its pulse.
        .keep_alive_timeout(A_DAY)
        .max_header_list_size(HTTP2_HEADER_BYTES)
        .handshake(TokioIo::new(stream))
        .await
        .map_err(|error| lost(phase, &error))?;
    // It ends when nobody has it any more. How it ended is said by the send that was using it.
    tokio::spawn(connection);
    Ok(Connection {
        sender: Sender::Http2(sender, pulse),
        refusal,
        way: None,
        forwards: false,
    })
}

/// Does `work`, which can block its thread, without holding up anything else. That thread may be
/// the one that was about to look after every timer and socket: with it blocked, no limit passes
/// and no cancel is heard. So it hands that over first.
async fn aside<T>(work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    poll_fn(|context| match Handle::current().runtime_flavor() {
        RuntimeFlavor::MultiThread => block_in_place(|| work.as_mut().poll(context)),
        // With a single thread there is no other to hand it to: only tests are like that.
        _ => work.as_mut().poll(context),
    })
    .await
}

pub(super) async fn http1<S>(
    stream: S,
    refusal: Refusal,
    phase: Phase,
) -> Result<Connection, SendError>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let (sender, connection) = http1::Builder::new()
        // hyper keeps names in lower case, and old servers expect `Content-Type`.
        .title_case_headers(true)
        // Of their size, hyper reads little more than `MOST_HEADER_BYTES`.
        .max_headers(MOST_HEADERS)
        .handshake(TokioIo::new(stream))
        .await
        .map_err(|error| lost(phase, &error))?;
    tokio::spawn(connection);
    Ok(Connection {
        sender: Sender::Http1(sender),
        refusal,
        way: None,
        forwards: false,
    })
}

fn lost(phase: Phase, error: &hyper::Error) -> SendError {
    let detail = chain(error);
    SendError::new(phase, SendProblem::Lost { detail })
}

/// The addresses of the server. One written in numbers has nothing to look up.
async fn find(server: &Server, lifecycle: &Lifecycle) -> Result<Vec<SocketAddr>, SendError> {
    let name = match &server.host {
        Host::Ipv4(address) => return Ok(vec![(IpAddr::V4(*address), server.port).into()]),
        Host::Ipv6(address) => return Ok(vec![(IpAddr::V6(*address), server.port).into()]),
        Host::Domain(name) => name,
    };
    lifecycle.connecting(ConnectPhase::Dns);
    let not_found = |detail| {
        let host = name.clone();
        SendError::new(Phase::Dns, SendProblem::NameNotFound { host, detail })
    };
    let found: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), server.port))
        .await
        .map_err(|error| not_found(chain(&error)))?
        .collect();
    if found.is_empty() {
        return Err(not_found("the name has no address".to_owned()));
    }
    Ok(by_turns(found))
}

/// A connection to a proxy, by its name or its address.
pub(super) async fn reach(host: &str, port: u16) -> io::Result<TcpStream> {
    let found = tokio::net::lookup_host((host, port)).await?.collect();
    connect(by_turns(found)).await
}

/// One IPv6 and one IPv4, by turns.
fn by_turns(found: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let (six, four): (Vec<_>, Vec<_>) = found.into_iter().partition(SocketAddr::is_ipv6);
    let (mut six, mut four) = (six.into_iter(), four.into_iter());
    let mut turns = Vec::new();
    loop {
        match (six.next(), four.next()) {
            (None, None) => return turns,
            (a, b) => turns.extend(a.into_iter().chain(b)),
        }
    }
}

/// The first of `addresses` that answers: each is tried a moment after the one before, or as
/// soon as that one fails.
async fn connect(addresses: Vec<SocketAddr>) -> io::Result<TcpStream> {
    let here = addresses.iter().all(|address| address.ip().is_loopback());
    let apart = if here { APART_HERE } else { APART };
    let mut waiting = addresses.into_iter().peekable();
    let mut attempts = JoinSet::new();
    let mut problem: Option<io::Error> = None;
    loop {
        if let Some(next) = waiting.next() {
            attempts.spawn(TcpStream::connect(next));
        }
        let more = waiting.peek().is_some();
        tokio::select! {
            done = attempts.join_next() => match done {
                Some(Ok(Ok(stream))) => {
                    // A request is written whole: waiting to fill a packet only delays it.
                    stream.set_nodelay(true)?;
                    return Ok(stream);
                }
                Some(Ok(Err(error))) => {
                    // A machine without IPv6 has no route to the first address: that one
                    // refused the second is what the person needs to know.
                    if problem.as_ref().is_none_or(|had| unreached(had) != Unreached::Refused) {
                        problem = Some(error);
                    }
                }
                Some(Err(error)) => return Err(error.into()),
                None if more => {}
                None => return Err(problem.unwrap_or_else(|| io::ErrorKind::NotFound.into())),
            },
            () = tokio::time::sleep(apart), if more => {}
        }
    }
}

fn unreached(error: &io::Error) -> Unreached {
    match error.kind() {
        io::ErrorKind::ConnectionRefused => Unreached::Refused,
        io::ErrorKind::TimedOut => Unreached::NoAnswer,
        io::ErrorKind::HostUnreachable
        | io::ErrorKind::NetworkUnreachable
        | io::ErrorKind::NetworkDown => Unreached::NoRoute,
        _ => Unreached::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_go_by_turns_ipv6_first() {
        let address = |text: &str| -> SocketAddr { text.parse().unwrap() };
        let four = [address("1.1.1.1:80"), address("2.2.2.2:80")];
        let six = [address("[::1]:80")];
        assert_eq!(
            by_turns([four, [six[0]; 2]].concat()[..3].to_vec()),
            [six[0], four[0], four[1]]
        );
        assert_eq!(by_turns(four.to_vec()), four);
    }
}
