//! Sending a request, against servers of the test's own.

mod servers;

use std::time::{Duration, Instant};

use hyper::Response;
use servers::*;
use spelaionapi_core::body::{Look, NotFormatted};
use spelaionapi_core::collections::{Body, Content, Row};
use spelaionapi_core::send::{
    Answer, Arrival, Client, ConnectPhase, Draft, Failure, HttpVersion, Limit, Outgoing, Phase,
    SendProblem, SendState, Terms, TlsProblem, Unreached,
};
use std::sync::Arc;

const BOTH: &[&str] = &["h2", "http/1.1"];
const OLD: &[&str] = &["http/1.1"];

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

fn row(name: &str, value: &str) -> (String, String) {
    (name.to_owned(), value.to_owned())
}

#[tokio::test]
async fn a_request_goes_as_it_was_written() {
    let server = server(|mut talk| async move {
        let head = talk.head().await.unwrap();
        let body = String::from_utf8(talk.body(7).await).unwrap();
        talk.answer(&format!("{}\n\n{body}", head.join("\n"))).await;
    })
    .await;
    let rows = [
        row("x-first", "1"),
        row("Accept", "text/csv"),
        row("X-FIRST", "ñ"),
        row("User-Agent", "me"),
    ];
    let address = format!("http://127.0.0.1:{}/a b?q=1#part", server.port);
    let outgoing = Outgoing::new("PROPFIND", &address, &rows, "{\"a\":1}").unwrap();
    let answer = done(end(&mut Client::new().send(outgoing, Terms::default())).await);
    assert_eq!(
        text(&answer),
        format!(
            "PROPFIND /a%20b?q=1 HTTP/1.1\nHost: 127.0.0.1:{}\nX-First: 1\nX-First: ñ\n\
             Accept: text/csv\nUser-Agent: me\nAccept-Encoding: gzip, br, zstd\n\
             Content-Length: 7\n\n{{\"a\":1}}",
            server.port
        )
    );
    assert_eq!((answer.head.status, &*answer.head.reason), (200, "OK"));
    assert_eq!(answer.head.version, HttpVersion::Http1_1);
}

#[tokio::test]
async fn what_a_tab_has_goes_as_it_shows_it() {
    let server = server(|mut talk| async move {
        let head = talk.head().await.unwrap();
        talk.answer(&head.join("\n")).await;
    })
    .await;
    let draft = Draft {
        method: "PUT".into(),
        address: format!(
            "http://127.0.0.1:{}/users/{{id}}?tag=a b&tag=c%26d&{{x}}#top",
            server.port
        ),
        path: [("id".to_owned(), "../ñ".to_owned())].into(),
        headers: vec![
            Row::new("X-On", "1"),
            Row {
                enabled: false,
                ..Row::new("X-Off", "2")
            },
            Row::new("X-On", "3"),
        ],
        body: Some(Body::Xml(Content::Text {
            text: "<a/>".into(),
            variables: true,
        })),
        ..Draft::default()
    };
    let outgoing = draft.outgoing().unwrap();
    let mut sending = Client::new().send(outgoing, Terms::default());
    let answer = text(&done(end(&mut sending).await));
    assert!(
        answer.starts_with("PUT /users/..%2F%C3%B1?tag=a%20b&tag=c%26d&{x} HTTP/1.1\n"),
        "{answer}"
    );
    assert!(answer.contains("\nContent-Type: application/xml\nX-On: 1\nX-On: 3\n"));
    assert!(!answer.contains("X-Off"), "{answer}");
}

#[tokio::test]
async fn an_answer_can_be_laid_out_and_named_and_is_still_the_one_that_came() {
    let answered = async |content_type: &'static str, body: &'static str| {
        let server = server(move |mut talk| async move {
            talk.head().await;
            let length = body.len();
            talk.write(format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\n\
                 Content-Disposition: attachment; filename=\"../evil.exe\"\r\n\
                 Content-Length: {length}\r\n\r\n{body}"
            ))
            .await;
        })
        .await;
        let address = format!("http://127.0.0.1:{}/", server.port);
        done(fetch(&Client::new(), address, Terms::default()).await)
    };
    let answer = answered("application/problem+json", "{\"a\":[1]}").await;
    let made = answer.formatted().unwrap();
    assert_eq!(made.bytes(0, 100).unwrap(), b"{\n  \"a\": [\n    1\n  ]\n}");
    assert_eq!((made.rows(), answer.body.rows()), (5, 1));
    assert_eq!(text(&answer), "{\"a\":[1]}");
    assert_eq!(answer.file_name(), "response.json");

    let broken = answered("application/json", "{\"a\":").await;
    assert_eq!(broken.formatted().unwrap_err(), NotFormatted::Malformed);
    assert_eq!(text(&broken), "{\"a\":");

    let page = answered("text/html", "<script>alert(1)</script>").await;
    assert_eq!(page.look(), Look::Text);
    assert_eq!(page.formatted().unwrap_err(), NotFormatted::NotOne);
    assert_eq!(page.file_name(), "response.html");
}

#[tokio::test]
async fn an_answer_that_points_elsewhere_is_not_followed() {
    let other = parrot().await;
    let port = other.port;
    let server = server(move |mut talk| async move {
        talk.head().await;
        let to = format!("Location: http://127.0.0.1:{port}/\r\n");
        talk.write(format!(
            "HTTP/1.1 302 Over There\r\n{to}Content-Length: 0\r\n\r\n"
        ))
        .await;
    })
    .await;
    let address = format!("http://127.0.0.1:{}/", server.port);
    let answer = done(fetch(&Client::new(), address, Terms::default()).await);
    assert_eq!(
        (answer.head.status, &*answer.head.reason),
        (302, "Over There")
    );
    assert_eq!(other.seen.connections(), 0);
}

/// A server that takes 200 ms to answer, and stops as long in the middle of its body.
/// Answers with `body`, saying that it is in `encoding`.
async fn encoded(encoding: &'static str, body: &'static [u8]) -> Server {
    server(move |mut talk| async move {
        talk.head().await;
        let length = body.len();
        talk.write(format!(
            "HTTP/1.1 200 OK\r\nContent-Encoding: {encoding}\r\nContent-Length: {length}\r\n\r\n"
        ))
        .await;
        talk.write(body).await;
    })
    .await
}

#[tokio::test]
async fn a_body_is_taken_out_of_its_encoding_or_the_send_says_that_it_could_not_be() {
    // `hi` in two gzip members, by Python's gzip.
    const HI: &[u8] = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x02\xff\xcb\x00\x00\xe7\x06\x6b\x91\x01\x00\x00\x00\
                        \x1f\x8b\x08\x00\x00\x00\x00\x00\x02\xff\xcb\x04\x00\x71\x36\x6c\xe6\x01\x00\x00\x00";
    let client = Client::new();
    let get = async |server: &Server| {
        let address = format!("http://127.0.0.1:{}/", server.port);
        fetch(&client, address, Terms::default()).await
    };
    let answer = done(get(&encoded("x-gzip", HI).await).await);
    assert_eq!(text(&answer), "hi");
    assert_eq!(answer.received, HI.len() as u64);

    // One that this client did not ask for and does not know is left on.
    let unknown = done(get(&encoded("aes128gcm", b"\x01").await).await);
    assert_eq!(unknown.body.bytes(0, 10).unwrap(), b"\x01");

    let failure = failed(get(&encoded("gzip", b"not gzip at all").await).await);
    assert_eq!(failure.error.phase, Phase::Download);
    assert_eq!(failure.error.arrival, Arrival::Yes);
    match &failure.error.problem {
        SendProblem::NotDecoded { encoding, detail } => {
            assert_eq!(encoding, "gzip");
            assert!(!detail.is_empty());
        }
        other => panic!("{other:?}"),
    }
}

async fn slow(authority: &Authority, alpn: &[&str]) -> Server {
    secure(authority, &["localhost"], VALID, alpn, |_| async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let (send, body) = Pieces::channel();
        tokio::spawn(async move {
            let _ = send.send("half ".into()).await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            let _ = send.send("whole".into()).await;
        });
        Ok(Response::new(body))
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn every_part_has_its_time_and_a_connection_is_used_again() {
    let authority = Authority::new();
    for (alpn, version) in [(BOTH, HttpVersion::Http2), (OLD, HttpVersion::Http1_1)] {
        let server = slow(&authority, alpn).await;
        let client = Client::new();
        let address = format!("https://localhost:{}/", server.port);
        let answer = done(fetch(&client, &address, authority.trusted()).await);
        assert_eq!(answer.head.version, version);
        assert_eq!(text(&answer), "half whole");
        let times = answer.timings;
        for part in [times.dns, times.tcp, times.tls, times.upload] {
            assert!(part.is_some(), "{times:?}");
        }
        assert!(times.tls > Some(Duration::ZERO), "{times:?}");
        let slept = Duration::from_millis(190);
        assert!(times.wait.unwrap() >= slept, "{times:?}");
        assert!(times.download.unwrap() >= slept, "{times:?}");

        let again = done(fetch(&client, &address, authority.trusted()).await).timings;
        assert_eq!((again.dns, again.tcp, again.tls), (None, None, None));
        assert!(again.wait.unwrap() >= slept, "{again:?}");
        assert_eq!(server.seen.connections(), 1);
    }
}

#[tokio::test]
async fn an_upload_has_its_own_time() {
    let server = server(|mut talk| async move {
        talk.head().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        talk.body(20_000_000).await;
        talk.answer("").await;
    })
    .await;
    let address = format!("http://127.0.0.1:{}/", server.port);
    let outgoing = Outgoing::new("POST", &address, &[], vec![b'a'; 20_000_000]).unwrap();
    let times = done(end(&mut Client::new().send(outgoing, Terms::default())).await).timings;
    assert!(
        times.upload.unwrap() >= Duration::from_millis(250),
        "{times:?}"
    );
    assert!(times.wait < times.upload, "{times:?}");
    // An address in numbers has no name to look up.
    assert_eq!((times.dns, times.tls), (None, None));
}

#[tokio::test]
async fn an_answer_that_comes_before_the_whole_request_is_read() {
    let server = server(|mut talk| async move {
        talk.head().await;
        talk.write("HTTP/1.1 413 Too Big\r\nContent-Length: 2\r\n\r\nno")
            .await;
        // The rest is read and thrown away: closing now could lose the answer on its way.
        talk.left().await;
    })
    .await;
    let client = Client::new();
    let address = format!("http://127.0.0.1:{}/", server.port);
    let outgoing = Outgoing::new("POST", &address, &[], vec![b'a'; 50_000_000]).unwrap();
    let answer = done(end(&mut client.send(outgoing, Terms::default())).await);
    assert_eq!((answer.head.status, &*text(&answer)), (413, "no"));
}

#[tokio::test]
async fn states_only_move_forward_and_say_the_part() {
    let authority = Authority::new();
    let server = slow(&authority, BOTH).await;
    let address = format!("https://localhost:{}/", server.port);
    let mut sending = Client::new().send(get(address), authority.trusted());
    let mut states = sending.states();
    let mut names = Vec::new();
    loop {
        let state = states.borrow_and_update().clone();
        names.push(match &state {
            SendState::Preparing => "preparing",
            SendState::Connecting { phase } => match phase {
                ConnectPhase::Route => "route",
                ConnectPhase::Dns => "dns",
                ConnectPhase::Tcp => "tcp",
                ConnectPhase::Tls => "tls",
            },
            SendState::Waiting => "waiting",
            SendState::Downloading { .. } => "downloading",
            SendState::Done(_) => "done",
            other => panic!("{other:?}"),
        });
        if state.is_final() {
            break;
        }
        states.changed().await.unwrap();
    }
    names.dedup();
    let order = [
        "preparing",
        "dns",
        "tcp",
        "tls",
        "waiting",
        "downloading",
        "done",
    ];
    // Whoever is slow misses some, and never sees one out of its order.
    let mut at = order.iter();
    assert!(
        names.iter().all(|name| at.any(|one| one == name)),
        "{names:?}"
    );
    assert!(
        names.ends_with(&["waiting", "downloading", "done"]),
        "{names:?}"
    );
    assert!(end(&mut sending).await.is_final());
}

/// Every send of these tests counts once at the server, or not at all when it says it was not
/// sent. It is the rule everything else gives way to.
mod once {
    use super::*;

    #[tokio::test]
    async fn a_kept_connection_that_closed_is_replaced() {
        let server = server(|mut talk| async move {
            talk.head().await;
            talk.answer("whole").await;
            // It closes, as a server tired of waiting does.
        })
        .await;
        let client = Client::new();
        for name in ["first", "second", "third"] {
            let address = format!("http://127.0.0.1:{}/{name}", server.port);
            done(fetch(&client, address, Terms::default()).await);
            assert_eq!(server.seen.times(name), 1);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(server.seen.connections(), 3);
    }

    /// The request that goes as a server closes its connection is lost, and many servers say when
    /// they do.
    #[tokio::test]
    async fn a_kept_connection_is_left_before_the_server_closes_it() {
        for (said, waits, connections) in [
            ("timeout=30", 0, 1),
            ("timeout=2", 0, 1),
            ("timeout=2", 1_100, 2),
            ("timeout=1", 0, 2),
        ] {
            let server = server(move |mut talk| async move {
                while talk.head().await.is_some() {
                    let head = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nKeep-Alive: ";
                    talk.write(format!("{head}{said}\r\n\r\n")).await;
                }
            })
            .await;
            let client = Client::new();
            let address = format!("http://127.0.0.1:{}/", server.port);
            done(fetch(&client, &address, Terms::default()).await);
            tokio::time::sleep(Duration::from_millis(waits)).await;
            done(fetch(&client, &address, Terms::default()).await);
            assert_eq!(server.seen.connections(), connections, "{said}, {waits} ms");
        }
    }

    #[tokio::test]
    async fn a_kept_connection_that_dies_with_the_request_fails_and_does_not_repeat_it() {
        let server = server(|mut talk| async move {
            while let Some(head) = talk.head().await {
                if head[0].contains("second") {
                    return;
                }
                talk.answer("whole").await;
            }
        })
        .await;
        let client = Client::new();
        let address = |name: &str| format!("http://127.0.0.1:{}/{name}", server.port);
        done(fetch(&client, address("first"), Terms::default()).await);
        let failure = failed(fetch(&client, address("second"), Terms::default()).await);
        assert_eq!(
            server.seen.connections(),
            1,
            "it went by the kept connection"
        );
        assert_eq!(failure.error.phase, Phase::Wait);
        assert_eq!(failure.error.arrival, Arrival::Maybe);
        assert!(matches!(failure.error.problem, SendProblem::Lost { .. }));
        // Long enough for a second one to come, if there were one.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(server.seen.times("second"), 1);
        assert_eq!(server.seen.connections(), 1);
    }

    /// The server closes each connection at about the moment the second request goes.
    #[tokio::test(flavor = "multi_thread")]
    async fn whatever_the_moment_a_kept_connection_closes() {
        let server = server(|mut talk| async move {
            if talk.head().await.is_none() {
                return;
            }
            talk.answer("whole").await;
            let moment = Duration::from_micros(talk.number as u64 / 2 % 40 * 10);
            let closes = Instant::now() + moment;
            while Instant::now() < closes {
                tokio::task::yield_now().await;
            }
            // What had arrived by then is counted, and not answered.
            let _ = tokio::time::timeout(Duration::ZERO, talk.head()).await;
        })
        .await;
        let (mut answered, mut lost) = (0, 0);
        for turn in 0..400 {
            let client = Client::new();
            let address = |name: &str| format!("http://127.0.0.1:{}/{name}-{turn}.", server.port);
            done(fetch(&client, address("first"), Terms::default()).await);
            let state = fetch(&client, address("second"), Terms::default()).await;
            let arrived = server.seen.times(&format!("second-{turn}."));
            match state {
                SendState::Done(_) => {
                    assert_eq!(arrived, 1);
                    answered += 1;
                }
                SendState::Failed(failure) => {
                    assert_eq!(failure.error.arrival, Arrival::Maybe, "{failure:?}");
                    assert!(arrived <= 1);
                    lost += 1;
                }
                other => panic!("{other:?}"),
            }
        }
        println!("{answered} answered by another connection, {lost} lost with their request");
        assert_eq!(answered + lost, 400);
    }

    /// `REFUSED_STREAM` is what other libraries send again by themselves.
    #[tokio::test]
    async fn a_stream_the_server_refuses_is_not_repeated() {
        let authority = Authority::new();
        let server = secure(
            &authority,
            &["localhost"],
            VALID,
            BOTH,
            |request| async move {
                if request.uri().path() == "/refused" {
                    return Err(h2::Reason::REFUSED_STREAM.into());
                }
                Ok(Response::new(Pieces::whole("whole")))
            },
        )
        .await;
        let client = Client::new();
        let address = |name: &str| format!("https://localhost:{}/{name}", server.port);
        done(fetch(&client, address("first"), authority.trusted()).await);
        let failure = failed(fetch(&client, address("refused"), authority.trusted()).await);
        assert_eq!(failure.error.arrival, Arrival::Maybe);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(server.seen.times("/refused"), 1);
        // The connection goes on: only that stream ended.
        done(fetch(&client, address("last"), authority.trusted()).await);
        assert_eq!(server.seen.connections(), 1);
    }

    #[tokio::test]
    async fn a_new_connection_that_closes_is_not_tried_again() {
        let server = server(|_| async {}).await;
        let address = format!("http://127.0.0.1:{}/", server.port);
        let failure = failed(fetch(&Client::new(), address, Terms::default()).await);
        assert!(matches!(failure.error.problem, SendProblem::Lost { .. }));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(server.seen.connections(), 1);
    }
}

/// A connection is used again only for the same environment, server and TLS settings.
#[tokio::test]
async fn a_connection_never_goes_from_one_environment_to_another() {
    let authority = Authority::new();
    let server = secure(&authority, &["localhost"], VALID, BOTH, |_| async {
        Ok(Response::new(Pieces::whole("whole")))
    })
    .await;
    let client = Client::new();
    let address = format!("https://localhost:{}/", server.port);
    let of = |environment: Option<&str>| Terms {
        environment: environment.map(str::to_owned),
        ..authority.trusted()
    };
    let mut connections = Vec::new();
    for environment in [None, Some("dev"), Some("prod"), Some("dev"), None] {
        done(fetch(&client, &address, of(environment)).await);
        connections.push(server.seen.connections());
    }
    assert_eq!(connections, [1, 2, 3, 3, 3]);
    // Trusting one more authority is another way to be sure of who it is.
    let mut more = of(None);
    more.tls.authorities.push(Authority::new().certificate);
    done(fetch(&client, &address, more).await);
    assert_eq!(server.seen.connections(), 4);
    // And with none the server is not trusted, however open a connection to it is.
    failed(fetch(&client, &address, Terms::default()).await);
}

/// Answers `/<how many>/<how long>` with as many headers, each as long.
async fn wordy(authority: &Authority, alpn: &[&str]) -> Server {
    let answer = |request: hyper::Request<hyper::body::Incoming>| async move {
        let mut asked = request.uri().path()[1..].split('/');
        let mut number = || asked.next().unwrap().parse::<usize>().unwrap();
        let (many, long) = (number(), number());
        let mut response = Response::new(Pieces::whole("whole"));
        for n in 0..many {
            let name = hyper::header::HeaderName::try_from(format!("x-{n}")).unwrap();
            let value = "a".repeat(long).parse().unwrap();
            response.headers_mut().insert(name, value);
        }
        Ok(response)
    };
    secure(authority, &["localhost"], VALID, alpn, answer).await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_may_have_many_headers_and_one_with_too_many_says_so() {
    let authority = Authority::new();
    for alpn in [BOTH, OLD] {
        let server = wordy(&authority, alpn).await;
        let client = Client::new();
        let get = async |many: usize, long: usize| {
            let address = format!("https://localhost:{}/{many}/{long}", server.port);
            fetch(&client, address, authority.trusted()).await
        };
        for (many, long) in [(101, 5), (40, 1_000), (4_900, 50), (6, 60_000)] {
            let answer = done(get(many, long).await);
            let ours = answer.head.headers.iter();
            let ours = ours.filter(|(name, _)| name.to_lowercase().starts_with("x-"));
            assert_eq!(ours.count(), many, "{alpn:?}");
            assert_eq!(text(&answer), "whole");
        }
        assert_eq!(server.seen.connections(), 1, "{alpn:?}");
        for (many, long) in [(5_001, 5), (10, 60_000), (4_000, 200), (60, 60_000)] {
            let error = failed(get(many, long).await).error.clone();
            assert_eq!(
                (error.phase, &error.problem, error.arrival),
                (Phase::Wait, &SendProblem::HeadersTooLarge, Arrival::Yes),
                "{alpn:?} {many} {long}: {error}"
            );
        }
        // By HTTP/2 the connection may have other sends: only that one ends.
        if alpn == BOTH {
            done(get(1, 1).await);
            assert_eq!(server.seen.connections(), 1);
        }
    }
}

/// A kept HTTP/2 connection that something between here and the server stopped passing on. By
/// itself nothing says so: every send by it would wait for ever.
mod a_connection_that_went_quiet {
    use super::*;

    struct Place {
        authority: Authority,
        server: Server,
        between: Between,
        client: Client,
    }

    impl Place {
        /// With a connection open that has been used once.
        async fn new() -> Self {
            let authority = Authority::new();
            let server = secure(&authority, &["localhost"], VALID, BOTH, |_| async {
                Ok(Response::new(Pieces::whole("whole")))
            })
            .await;
            let place = Self {
                between: between(&server).await,
                authority,
                server,
                client: Client::new(),
            };
            place.is_answered("first").await;
            place
        }

        fn send(&self, name: &str) -> spelaionapi_core::send::Sending {
            let address = format!("https://localhost:{}/{name}", self.between.port);
            let mut terms = self.authority.trusted();
            // One that does not end here fails instead of hanging the test.
            terms.limits.whole = Some(Duration::from_secs(20));
            self.client.send(get(address), terms)
        }

        async fn is_answered(&self, name: &str) {
            done(end(&mut self.send(name)).await);
            assert_eq!(self.server.seen.times(name), 1);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn is_left_after_the_first_send_it_loses() {
        let place = Place::new().await;
        place.between.hold(1);
        let mut lost = place.send("lost");
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        assert!(matches!(lost.state(), SendState::Waiting));
        // Another one does not wait for that one to end.
        place.is_answered("second").await;
        lost.cancel();
        assert!(matches!(end(&mut lost).await, SendState::Cancelled));
        place.is_answered("third").await;
        assert_eq!(place.between.connections(), 2);
        assert_eq!(place.server.seen.times("lost"), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn is_noticed_while_nobody_uses_it() {
        let place = Place::new().await;
        place.between.hold(1);
        tokio::time::sleep(Duration::from_secs(8)).await;
        place.is_answered("second").await;
        assert_eq!(place.between.connections(), 2);
    }

    /// A server stopped in a debugger answers nothing either, and then goes on.
    #[tokio::test(flavor = "multi_thread")]
    async fn still_brings_its_answer_if_it_comes_back() {
        let place = Place::new().await;
        place.between.hold(1);
        let mut sending = place.send("second");
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert!(matches!(sending.state(), SendState::Waiting));
        place.between.hold(0);
        done(end(&mut sending).await);
        assert_eq!(place.server.seen.times("second"), 1);
        assert_eq!(place.between.connections(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn is_not_mistaken_for_one_that_nobody_uses() {
        let place = Place::new().await;
        for (name, seconds) in [("second", 3), ("third", 9)] {
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            place.is_answered(name).await;
        }
        assert_eq!(place.between.connections(), 1);
    }
}

/// Each failure says the phase it was in, and whether the request may have arrived.
mod failures {
    use super::*;

    #[tokio::test]
    async fn of_a_name_and_of_a_port() {
        let client = Client::new();
        let address = "http://nothing.invalid/";
        let failure = failed(fetch(&client, address, Terms::default()).await);
        assert_eq!(failure.error.phase, Phase::Dns);
        assert_eq!(failure.error.arrival, Arrival::No);
        assert!(matches!(&failure.error.problem,
            SendProblem::NameNotFound { host, .. } if host == "nothing.invalid"));
        assert!(failure.timings.dns.is_some() && failure.timings.tcp.is_none());

        let closed = closed_port();
        let port = closed.number;
        for host in ["127.0.0.1", "localhost"] {
            let address = format!("http://{host}:{port}/");
            let failure = failed(fetch(&client, address, Terms::default()).await);
            assert_eq!(failure.error.phase, Phase::Tcp);
            assert_eq!(failure.error.arrival, Arrival::No);
            assert!(
                matches!(
                    failure.error.problem,
                    SendProblem::NotReached {
                        reason: Unreached::Refused,
                        ..
                    }
                ),
                "{failure:?}"
            );
        }
    }

    #[tokio::test]
    async fn of_tls() {
        let authority = Authority::new();
        let answer = |_| async { Ok(Response::new(Pieces::whole(""))) };
        let good = secure(&authority, &["localhost"], VALID, BOTH, answer).await;
        let other = secure(&authority, &["example.test"], VALID, BOTH, answer).await;
        let old = secure(&authority, &["localhost"], (-60, -30), BOTH, answer).await;
        let clear = server(|mut talk| async move {
            talk.write("HTTP/1.1 400 Bad Request\r\n\r\n").await;
            talk.left().await;
        })
        .await;
        let client = Client::new();
        for (server, terms, expected) in [
            (&good, Terms::default(), TlsProblem::Untrusted),
            (&other, authority.trusted(), TlsProblem::OtherName),
            (&old, authority.trusted(), TlsProblem::Expired),
            (&clear, authority.trusted(), TlsProblem::NotTls),
        ] {
            let address = format!("https://localhost:{}/", server.port);
            let failure = failed(fetch(&client, address, terms).await);
            assert_eq!(failure.error.phase, Phase::Tls, "{failure:?}");
            assert_eq!(failure.error.arrival, Arrival::No);
            match &failure.error.problem {
                SendProblem::Tls { reason, host, .. } => {
                    assert_eq!((*reason, &**host), (expected, "localhost"), "{failure:?}");
                }
                other => panic!("{other:?}"),
            }
            assert!(failure.timings.tls.is_some() && failure.timings.upload.is_none());
            // Not one request arrived where the server was not who it should be.
            assert_eq!(server.seen.times(""), 0);
        }
    }

    #[tokio::test]
    async fn of_what_answers() {
        let server = server(|mut talk| async move {
            let head = talk.head().await.unwrap();
            if head[0].contains("/nonsense") {
                talk.write("220 mail.example.test ESMTP\r\n").await;
            } else if head[0].contains("/half") {
                talk.write("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf")
                    .await;
            }
        })
        .await;
        let client = Client::new();
        let send = |path: &str| {
            let address = format!("http://127.0.0.1:{}{path}", server.port);
            let client = client.clone();
            async move { failed(fetch(&client, address, Terms::default()).await) }
        };
        let nonsense = send("/nonsense").await.error.clone();
        assert!(
            matches!(nonsense.problem, SendProblem::NotHttp { .. }),
            "{nonsense:?}"
        );
        assert_eq!(
            (nonsense.phase, nonsense.arrival),
            (Phase::Wait, Arrival::Maybe)
        );
        let nothing = send("/nothing").await.error.clone();
        assert!(
            matches!(nothing.problem, SendProblem::Lost { .. }),
            "{nothing:?}"
        );
        assert_eq!(
            (nothing.phase, nothing.arrival),
            (Phase::Wait, Arrival::Maybe)
        );
        let half = send("/half").await;
        assert!(
            matches!(half.error.problem, SendProblem::Lost { .. }),
            "{half:?}"
        );
        assert_eq!(
            (half.error.phase, half.error.arrival),
            (Phase::Download, Arrival::Yes)
        );
        assert!(half.timings.download.is_some());
    }

    #[tokio::test]
    async fn of_time_in_each_phase() {
        // It accepts, and says nothing.
        let silent = server(|mut talk| async move { talk.left().await }).await;
        // It accepts, and does not even read.
        let deaf = server(|talk| async move {
            tokio::time::sleep(Duration::from_secs(20)).await;
            drop(talk);
        })
        .await;
        let half = server(|mut talk| async move {
            talk.head().await;
            talk.write("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf")
                .await;
            talk.left().await;
        })
        .await;
        let client = Client::new();
        let big = vec![b'a'; 50_000_000];
        for (scheme, server, body, terms, phase, arrival, limit) in [
            (
                "https",
                &silent,
                None,
                within(200, None),
                Phase::Tls,
                Arrival::No,
                Limit::Connect,
            ),
            (
                "https",
                &silent,
                None,
                within(9000, Some(200)),
                Phase::Tls,
                Arrival::No,
                Limit::Whole,
            ),
            (
                "http",
                &silent,
                None,
                within(200, Some(300)),
                Phase::Wait,
                Arrival::Maybe,
                Limit::Whole,
            ),
            (
                "http",
                &deaf,
                Some(big),
                within(200, Some(300)),
                Phase::Upload,
                Arrival::Maybe,
                Limit::Whole,
            ),
            (
                "http",
                &half,
                None,
                within(200, Some(300)),
                Phase::Download,
                Arrival::Yes,
                Limit::Whole,
            ),
        ] {
            let address = format!("{scheme}://127.0.0.1:{}/", server.port);
            let outgoing = Outgoing::new("POST", &address, &[], body.unwrap_or_default()).unwrap();
            let started = Instant::now();
            let failure = failed(end(&mut client.send(outgoing, terms)).await);
            assert!(started.elapsed() < Duration::from_secs(3), "{failure:?}");
            assert_eq!(
                (failure.error.phase, failure.error.arrival),
                (phase, arrival)
            );
            assert!(
                matches!(failure.error.problem, SendProblem::TimedOut { limit: passed, .. } if passed == limit),
                "{failure:?}"
            );
        }
    }
}

mod cancelling {
    use super::*;

    #[tokio::test]
    async fn ends_the_send_and_its_connection() {
        let gone = Arc::new(tokio::sync::Notify::new());
        let told = gone.clone();
        let server = server(move |mut talk| {
            let gone = told.clone();
            async move {
                talk.head().await;
                talk.left().await;
                gone.notify_one();
            }
        })
        .await;
        let client = Client::new();
        for by_dropping in [false, true] {
            let address = format!("http://127.0.0.1:{}/", server.port);
            let before = server.seen.times("GET");
            let mut sending = client.send(get(address), Terms::default());
            let mut states = sending.states();
            until("the request arrived", || server.seen.times("GET") > before).await;
            if by_dropping {
                drop(sending);
            } else {
                sending.cancel();
            }
            let last = states.wait_for(SendState::is_final).await.unwrap().clone();
            assert!(matches!(last, SendState::Cancelled), "{last:?}");
            tokio::time::timeout(Duration::from_secs(5), gone.notified())
                .await
                .expect("the connection was closed");
        }
    }

    #[tokio::test]
    async fn after_the_end_changes_nothing() {
        let server = parrot().await;
        let address = format!("http://127.0.0.1:{}/", server.port);
        let mut sending = Client::new().send(get(address), Terms::default());
        done(end(&mut sending).await);
        sending.cancel();
        tokio::time::sleep(Duration::from_millis(50)).await;
        done(sending.state());
    }

    #[tokio::test]
    async fn one_of_http2_leaves_the_connection_to_the_others() {
        let authority = Authority::new();
        let server = secure(
            &authority,
            &["localhost"],
            VALID,
            BOTH,
            |request| async move {
                if request.uri().path() == "/slow" {
                    tokio::time::sleep(Duration::from_secs(20)).await;
                }
                Ok(Response::new(Pieces::whole("whole")))
            },
        )
        .await;
        let client = Client::new();
        let address = |name: &str| format!("https://localhost:{}/{name}", server.port);
        done(fetch(&client, address("first"), authority.trusted()).await);
        let mut slow = client.send(get(address("slow")), authority.trusted());
        until("it arrived", || server.seen.times("/slow") == 1).await;
        // Another one shares the connection meanwhile.
        done(fetch(&client, address("beside"), authority.trusted()).await);
        slow.cancel();
        assert!(matches!(end(&mut slow).await, SendState::Cancelled));
        done(fetch(&client, address("after"), authority.trusted()).await);
        assert_eq!(server.seen.connections(), 1);
        assert_eq!(server.seen.times("/slow"), 1);
    }
}
