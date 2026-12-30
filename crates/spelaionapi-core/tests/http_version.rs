//! A send that speaks only one version of HTTP (ADR-019): what is agreed, what is asked of a server
//! that does not speak it, which is nothing, and that no connection is shared with another version.

mod servers;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hyper::Response;
use hyper::header::{HeaderValue, LOCATION};
use servers::*;
use spelaionapi_core::collections::OnlyHttp;
use spelaionapi_core::send::{
    Answer, Arrival, Client, Failure, Following, HttpVersion, Limit, Outgoing, Phase, Redirects,
    SendProblem, SendState, Terms,
};

const SECRET: &str = "s3cr3t-of-the-request";
const BOTH: [Option<OnlyHttp>; 3] = [None, Some(OnlyHttp::Http1_1), Some(OnlyHttp::Http2)];

fn only(http: Option<OnlyHttp>, terms: &Terms) -> Terms {
    Terms {
        http,
        ..terms.clone()
    }
}

fn done(state: SendState) -> Arc<Answer> {
    match state {
        SendState::Done(answer) => answer,
        other => panic!("{other:?}"),
    }
}

fn failed(state: SendState) -> Arc<Failure> {
    match state {
        SendState::Failed(failure) => failure,
        other => panic!("{other:?}"),
    }
}

fn other_http(failure: &Failure, version: OnlyHttp, phase: Phase) {
    let SendProblem::OtherHttp { version: said, .. } = &failure.error.problem else {
        panic!("{failure:?}");
    };
    assert_eq!((*said, failure.error.phase), (version, phase));
    assert_eq!(failure.error.arrival, Arrival::No);
}

/// One with something to lose.
fn telling(address: &str) -> Outgoing {
    let headers = [("Authorization".to_owned(), format!("Bearer {SECRET}"))];
    Outgoing::new("POST", address, &headers, SECRET).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn by_tls_only_that_version_is_spoken_or_nothing_is_asked() {
    let authority = Authority::new();
    let trusted = authority.trusted();
    // What the server speaks, and with what each of `BOTH` ends.
    let (one, two) = (Some(HttpVersion::Http1_1), Some(HttpVersion::Http2));
    for (speaks, expected) in [
        (&["h2", "http/1.1"][..], [two, one, two]),
        // Of what it is offered it takes the one that it likes most.
        (&["http/1.1", "h2"], [one, one, two]),
        (&["h2"], [two, None, two]),
        (&["http/1.1"], [one, one, None]),
        // One that does not know of versions speaks the first.
        (&[], [one, one, None]),
    ] {
        let answer = |_| async { Ok(Response::new(Pieces::whole("fine"))) };
        let server = secure(&authority, &["localhost"], VALID, speaks, answer).await;
        let address = format!("https://localhost:{}/", server.port);
        for (http, expected) in BOTH.into_iter().zip(expected) {
            let before = server.seen.times("POST");
            let mut sending = Client::new().send(telling(&address), only(http, &trusted));
            let state = end(&mut sending).await;
            let asked = server.seen.times("POST") - before;
            match expected {
                Some(version) => {
                    assert_eq!(done(state).head.version, version, "{speaks:?} {http:?}");
                    assert_eq!(asked, 1);
                }
                None => {
                    other_http(&failed(state), http.unwrap(), Phase::Tls);
                    assert_eq!(asked, 0, "{speaks:?} {http:?}");
                }
            }
        }
    }
}

#[tokio::test]
async fn in_the_clear_http2_is_spoken_from_the_first_byte() {
    let server = clear_http2().await;
    let address = format!("http://127.0.0.1:{}/a", server.port);
    let client = Client::new();
    let http2 = only(Some(OnlyHttp::Http2), &Terms::default());
    for _ in 0..2 {
        let answer = done(fetch(&client, &address, http2.clone()).await);
        assert_eq!(answer.head.version, HttpVersion::Http2);
        assert_eq!(text(&answer), format!("GET {address} HTTP/2.0"));
    }
    // Once each, by the same connection.
    assert_eq!(server.seen.times("GET"), 2);
    assert_eq!(server.seen.connections(), 1);
}

/// All that arrives to a server that starts by saying `says`, and closes then or not.
async fn that_says(says: &'static [u8], closes: bool) -> (Server, Arc<Mutex<Vec<u8>>>) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let ours = heard.clone();
    let server = server(move |mut talk| {
        let ours = ours.clone();
        async move {
            // What a server of HTTP/1.1 takes for the head of a request.
            let head = talk.head().await;
            ours.lock().unwrap().extend(format!("{head:?}").bytes());
            talk.write(says).await;
            if closes {
                return;
            }
            let mut rest = Vec::new();
            let _ = tokio::io::AsyncReadExt::read_to_end(&mut talk.stream, &mut rest).await;
            ours.lock().unwrap().extend(rest);
        }
    })
    .await;
    (server, heard)
}

/// Each server that does not speak it is told nothing of the request, whatever it answers.
#[tokio::test]
async fn in_the_clear_a_server_that_does_not_speak_http2_is_asked_for_nothing() {
    for (says, closes) in [
        (
            &b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n"[..],
            false,
        ),
        (b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nfine", true),
        (b"", true),
        (b"\x00\x00", true),
        // A frame of HTTP/2 that is not its settings, and one that answers the ones of here.
        (b"\x00\x00\x08\x06\x00\x00\x00\x00\x0012345678", false),
        (b"\x00\x00\x00\x04\x01\x00\x00\x00\x00", false),
    ] {
        let (server, heard) = that_says(says, closes).await;
        let address = format!("http://127.0.0.1:{}/{SECRET}", server.port);
        let terms = only(Some(OnlyHttp::Http2), &within(5_000, None));
        let failure = failed(end(&mut Client::new().send(telling(&address), terms)).await);
        other_http(&failure, OnlyHttp::Http2, Phase::Tcp);
        let heard = heard.lock().unwrap().clone();
        let heard = String::from_utf8_lossy(&heard).into_owned();
        assert!(heard.contains("PRI * HTTP/2.0"), "{heard}");
        for told in [SECRET, "POST", "GET", "uthorization"] {
            assert!(!heard.contains(told), "{heard}");
        }
        assert_eq!(server.seen.connections(), 1);
    }
}

#[tokio::test]
async fn one_that_never_says_what_it_speaks_is_waited_for_as_a_connection() {
    let (server, heard) = that_says(b"", false).await;
    let address = format!("http://127.0.0.1:{}/", server.port);
    let terms = only(Some(OnlyHttp::Http2), &within(300, None));
    let failure = failed(end(&mut Client::new().send(telling(&address), terms)).await);
    let after = Duration::from_millis(300);
    let limit = Limit::Connect;
    assert_eq!(
        failure.error.problem,
        SendProblem::TimedOut { limit, after }
    );
    assert_eq!(failure.error.arrival, Arrival::No);
    let heard = String::from_utf8_lossy(&heard.lock().unwrap()).into_owned();
    assert!(!heard.contains(SECRET), "{heard}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_is_used_again_only_for_the_same_version() {
    let authority = Authority::new();
    let trusted = authority.trusted();
    let answer = |_| async { Ok(Response::new(Pieces::whole("fine"))) };
    let alpn = ["h2", "http/1.1"];
    let tls = secure(&authority, &["localhost"], VALID, &alpn, answer).await;
    let clear = parrot().await;
    let client = Client::new();
    for http in BOTH.into_iter().chain(BOTH) {
        let address = format!("https://localhost:{}/", tls.port);
        let answer = done(fetch(&client, &address, only(http, &trusted)).await);
        let expected = match http {
            Some(OnlyHttp::Http1_1) => HttpVersion::Http1_1,
            Some(OnlyHttp::Http2) | None => HttpVersion::Http2,
        };
        assert_eq!(answer.head.version, expected);
        if http != Some(OnlyHttp::Http2) {
            let address = format!("http://127.0.0.1:{}/", clear.port);
            done(fetch(&client, &address, only(http, &trusted)).await);
        }
    }
    assert_eq!(tls.seen.connections(), 3);
    assert_eq!(clear.seen.connections(), 2);
}

/// It is of the whole send: another server that does not speak it is asked for nothing either.
#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_speaks_the_same_version() {
    let authority = Authority::new();
    let answer = |_| async { Ok(Response::new(Pieces::whole("fine"))) };
    let old = secure(&authority, &["localhost"], VALID, &["http/1.1"], answer).await;
    let to = format!("https://localhost:{}/", old.port);
    let points = move |_| {
        let mut answer = Response::new(Pieces::whole(""));
        *answer.status_mut() = hyper::StatusCode::FOUND;
        let to = HeaderValue::from_str(&to).unwrap();
        answer.headers_mut().insert(LOCATION, to);
        async { Ok(answer) }
    };
    let alpn = ["h2", "http/1.1"];
    let server = secure(&authority, &["localhost"], VALID, &alpn, points).await;
    let address = format!("https://localhost:{}/", server.port);
    let follow = Terms {
        redirects: Redirects::Follow(Following::default()),
        ..authority.trusted()
    };
    let http2 = only(Some(OnlyHttp::Http2), &follow);
    let failure = failed(fetch(&Client::new(), &address, http2).await);
    let SendProblem::OtherHttp { version, .. } = failure.error.problem else {
        panic!("{failure:?}");
    };
    assert_eq!((version, failure.hops.len()), (OnlyHttp::Http2, 1));
    assert_eq!((server.seen.times("GET"), old.seen.times("GET")), (1, 0));
    // With no version of its own each one speaks what it can.
    let answer = done(fetch(&Client::new(), &address, follow).await);
    assert_eq!(answer.head.version, HttpVersion::Http1_1);
}
