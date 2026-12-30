//! Whether an HTTP proxy of the person's is told who goes by it, and by which connection.
//!
//! The password goes as it is, with no TLS, so only a proxy that asks for it in that way (`Basic`)
//! is told it. To know, the proxy is asked for a tunnel to the server, by nobody, and nothing goes
//! by it. Only a proxy answers that, so a server that would like the password has no say. The same
//! tells a 407 of the proxy from one of the server that the proxy was asked for.

use std::time::Duration;

use hyper::header::{
    HOST, HeaderMap, HeaderValue, PROXY_AUTHENTICATE, PROXY_AUTHORIZATION, WWW_AUTHENTICATE,
};
use hyper::{Request, StatusCode};

use super::connect::{Connection, Sender, http1};
use super::error::{SendError, SendProblem};
use super::lifecycle::Phase;
use super::outgoing::Server;
use super::overheard::Listening;
use super::payload::{Payload, Upload};
use super::route::{Credential, Opened, RouteParts};
use super::tls::Refusal;
use crate::proxy::with_port;

/// How long a proxy that is asked for what goes in the clear has to say who it wants. One that
/// says nothing is looking for the server, which may not be there: it has not asked.
const AT_ONCE: Duration = Duration::from_secs(3);

/// Where every proxy lets a tunnel go. To another port many say no before they ask who goes.
const USUAL: u16 = 443;

/// The most ways that are shown, and the longest name of one. The proxy writes them.
const MOST_WAYS: usize = 5;
const LONGEST: usize = 30;

/// What a proxy says to who asks it for a tunnel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Says {
    /// That it wants to know who, in one of these ways.
    Who(Vec<String>),
    /// Yes, or that it went and did not get there: who asked was let by.
    Goes,
    /// Neither.
    Neither,
}

/// Whether the password can be told in one of `ways`.
pub(super) fn have_basic(ways: &[String]) -> bool {
    ways.iter().any(|way| way.eq_ignore_ascii_case("basic"))
}

/// Tells who goes by the proxy, if `connection` is to the proxy itself: what goes through it, to
/// the server, never has it. What the person wrote stays.
pub(super) fn say_who(headers: &mut HeaderMap, connection: &Connection) {
    let way = connection.way.as_ref().filter(|_| connection.forwards);
    if let Some(credential) = way.and_then(Opened::credential)
        && !headers.contains_key(PROXY_AUTHORIZATION)
        && let Some(value) = credential.header()
    {
        headers.insert(PROXY_AUTHORIZATION, value);
    }
}

/// What the proxy of `parts` says to `credential`, or to nobody, of a tunnel to `server`.
/// `forwards`: what goes there is asked of the proxy, and not through a tunnel.
pub(super) async fn says(
    parts: &RouteParts,
    server: &Server,
    forwards: bool,
    credential: Option<&Credential>,
) -> Result<Says, SendError> {
    if !forwards {
        // The one that is asked for next, to go by it, takes as long.
        return tunnel(server.port, parts, server, credential).await;
    }
    for port in [server.port, USUAL] {
        let asking = tunnel(port, parts, server, credential);
        match tokio::time::timeout(AT_ONCE, asking).await {
            Ok(Ok(Says::Neither)) if port != USUAL => {}
            Ok(says) => return says,
            Err(_) => break,
        }
    }
    Ok(Says::Neither)
}

/// What it says of one to `port` of `server`. Nothing goes by it, and it is closed at once.
async fn tunnel(
    port: u16,
    parts: &RouteParts,
    server: &Server,
    credential: Option<&Credential>,
) -> Result<Says, SendError> {
    let internal = || SendError::new(Phase::Route, SendProblem::Internal);
    let stream = parts.reach_proxy().await?;
    // It is not of the send, which is not told what is said here.
    let nobody = Listening::default();
    let connection = http1(stream, Refusal::default(), Phase::Route, &nobody).await?;
    let Sender::Http1(mut sender) = connection.sender else {
        return Err(internal());
    };
    let to = with_port(&server.name(), port);
    let (nothing, _) = Upload::new(Payload::default());
    let mut request = Request::connect(&to)
        .header(HOST, &to)
        .body(nothing)
        .map_err(|_| internal())?;
    if let Some(value) = credential.and_then(Credential::header) {
        request.headers_mut().insert(PROXY_AUTHORIZATION, value);
    }
    let Ok(answer) = sender.send_request(request).await else {
        return Ok(Says::Neither);
    };
    let headers = answer.headers();
    let asks = headers.get_all(PROXY_AUTHENTICATE).iter();
    Ok(match answer.status() {
        StatusCode::PROXY_AUTHENTICATION_REQUIRED => Says::Who(ways_in(asks)),
        // Some say this in its place, as if they were the server.
        StatusCode::UNAUTHORIZED => {
            Says::Who(ways_in(asks.chain(headers.get_all(WWW_AUTHENTICATE))))
        }
        // Of another port, some say that they never go there with one of these.
        StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT
            if port == USUAL =>
        {
            Says::Goes
        }
        status if status.is_success() => Says::Goes,
        _ => Says::Neither,
    })
}

/// The names of the ways that `values` offer: `Negotiate, Basic realm="a, b"` has two.
fn ways_in<'a>(values: impl Iterator<Item = &'a HeaderValue>) -> Vec<String> {
    let mut ways: Vec<String> = Vec::new();
    for value in values {
        let text = String::from_utf8_lossy(value.as_bytes());
        for one in between_commas(&text) {
            let one = one.trim_start();
            let is_of_name = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
            let end = one.find(|c| !is_of_name(c)).unwrap_or(one.len());
            let (name, rest) = one.split_at(end);
            // `realm="a"` is of the way before it.
            let is_way = !name.is_empty() && !rest.trim_start().starts_with('=');
            let is_new = !ways.iter().any(|way| way.eq_ignore_ascii_case(name));
            if is_way && is_new && name.len() <= LONGEST {
                ways.push(name.to_owned());
            }
        }
    }
    // Being able to go by it matters more than which others there are.
    ways.sort_by_key(|way| !way.eq_ignore_ascii_case("basic"));
    ways.truncate(MOST_WAYS);
    ways
}

/// The parts of `text` between its commas, without the ones inside quotes.
fn between_commas(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut from, mut is_quoted, mut is_escaped) = (0, false, false);
    for (at, c) in text.char_indices() {
        match c {
            _ if is_escaped => is_escaped = false,
            '\\' if is_quoted => is_escaped = true,
            '"' => is_quoted = !is_quoted,
            ',' if !is_quoted => {
                parts.push(&text[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[from..]);
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(offers: &[&str], expected: &[&str]) {
        let values: Vec<HeaderValue> = offers
            .iter()
            .map(|offer| HeaderValue::from_bytes(offer.as_bytes()).unwrap())
            .collect();
        assert_eq!(ways_in(values.iter()), expected, "{offers:?}");
    }

    #[test]
    fn the_ways_are_told_from_what_is_written_in_them() {
        check(&[], &[]);
        check(&["", " , ,"], &[]);
        check(&["Basic"], &["Basic"]);
        check(&["NTLM", "Negotiate"], &["NTLM", "Negotiate"]);
        check(&["Negotiate,NTLM , ntlm"], &["Negotiate", "NTLM"]);
        check(&["Negotiate YWJj==, NTLM"], &["Negotiate", "NTLM"]);
        check(
            &[r#"Digest realm="a, Basic b", nonce="c\", Basic d", Basic = "e", qop=auth"#],
            &["Digest"],
        );
        check(&[r#"Digest realm="Basic, it never ends"#], &["Digest"]);
        // What says that it can go by it is never left out by how many there are.
        check(
            &["A, B, C, D, E, F, basic realm=\"x\""],
            &["basic", "A", "B", "C", "D"],
        );
        check(&[&"x".repeat(LONGEST + 1), "é, NTLM"], &["NTLM"]);
    }
}
