//! An answer that comes one event at a time, against servers of the test's own: each event is here
//! while the next one has not been sent, and what ends it leaves what had come.

mod servers;

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use hyper::Response;
use servers::*;
use spelaionapi_core::body::{Events, Sizes};
use spelaionapi_core::send::{
    Answer, Client, Cut, HttpVersion, Limit, Limits, Phase, SendProblem, SendState, Sending, Terms,
};

const HEAD: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n";

fn chunk(bytes: impl AsRef<[u8]>) -> Vec<u8> {
    let bytes = bytes.as_ref();
    let mut chunk = format!("{:x}\r\n", bytes.len()).into_bytes();
    chunk.extend_from_slice(bytes);
    chunk.extend_from_slice(b"\r\n");
    chunk
}

fn done(state: SendState) -> Arc<Answer> {
    match state {
        SendState::Done(answer) => answer,
        other => panic!("{other:?}"),
    }
}

/// Waits until what has come of the stream is `enough`, and gives it. A test that waits for what
/// never comes fails, and does not hang.
async fn until(sending: &Sending, enough: impl Fn(&Sizes) -> bool) -> Events {
    let mut states = sending.states();
    let come = async {
        loop {
            let state = states.borrow_and_update().clone();
            match state {
                SendState::Downloading {
                    events: Some(events),
                    ..
                } if enough(&events.sizes()) => return events,
                state if state.is_final() => panic!("it ended: {state:?}"),
                _ => states.changed().await.unwrap(),
            }
        }
    };
    let come = tokio::time::timeout(Duration::from_secs(10), come).await;
    come.expect("it is told")
}

/// The data of each event, one after another.
fn data(events: &Events) -> String {
    let rows = events.window(0, 1000).unwrap();
    let data = rows.iter().map(|row| {
        let units: Vec<u16> = row.text.encode_utf16().collect();
        String::from_utf16(&units[row.heading..]).unwrap()
    });
    data.collect::<Vec<_>>().join("|")
}

fn address(server: &Server) -> String {
    format!("https://localhost:{}/events", server.port)
}

fn clear(server: &Server) -> String {
    format!("http://127.0.0.1:{}/events", server.port)
}

/// The server sends each event only once the one before was seen here: no clock says it.
#[tokio::test(flavor = "multi_thread")]
async fn each_event_is_seen_before_the_next_one_is_sent() {
    let authority = Authority::new();
    for (alpn, version) in [
        (&["h2"][..], HttpVersion::Http2),
        (&["http/1.1"][..], HttpVersion::Http1_1),
    ] {
        let (go, wait) = tokio::sync::mpsc::channel::<()>(1);
        let wait = Arc::new(tokio::sync::Mutex::new(wait));
        let server = secure(&authority, &["localhost"], VALID, alpn, move |_| {
            let wait = wait.clone();
            async move {
                let (send, body) = Pieces::channel();
                tokio::spawn(async move {
                    let mut wait = wait.lock().await;
                    let mut number = 0;
                    while wait.recv().await.is_some() && number < 4 {
                        number += 1;
                        let event = format!("event: tick\nid: {number}\ndata: n{number}\n\n");
                        let _ = send.send(event.into()).await;
                    }
                });
                let mut response = Response::new(body);
                let kind = "text/event-stream; charset=utf-8".parse().unwrap();
                response.headers_mut().insert("content-type", kind);
                Ok(response)
            }
        })
        .await;
        let client = Client::new();
        let mut sending = client.send(get(address(&server)), authority.trusted());
        for number in 1..=4_u64 {
            go.send(()).await.unwrap();
            let events = until(&sending, |sizes| sizes.count == number).await;
            let row = events.window(number - 1, 1).unwrap().remove(0);
            assert_eq!(row.number, Some(number));
            let text = row.text.split_once("  ").unwrap().1;
            assert_eq!(text, format!("tick  id {number}  n{number}"));
            assert!(!sending.state().is_final());
        }
        go.send(()).await.unwrap();
        let answer = done(end(&mut sending).await);
        assert_eq!(answer.head.version, version);
        assert_eq!(answer.cut, None);
        let events = answer.events.as_ref().unwrap();
        assert_eq!(data(events), "n1|n2|n3|n4");
        assert_eq!(answer.received, answer.body.len());
        assert_eq!(events.sizes().raw.length, answer.body.len());
        assert_eq!(server.seen.times("/events"), 1);
        // It ended well, so its connection serves for the next one.
        let again = client.send(get(address(&server)), authority.trusted());
        until(&again, |_| true).await;
        assert_eq!(server.seen.connections(), 1);
    }
}

#[tokio::test]
async fn when_each_one_came_is_said() {
    let server = server(|mut talk| async move {
        talk.head().await;
        talk.write(format!("{HEAD}\r\n")).await;
        for number in 0..3 {
            tokio::time::sleep(Duration::from_millis(300)).await;
            talk.write(format!("data: {number}\n\n")).await;
        }
    })
    .await;
    let answer = done(fetch(&Client::new(), clear(&server), Terms::default()).await);
    let rows = answer.events.as_ref().unwrap().window(0, 10).unwrap();
    let came: Vec<f64> = rows
        .iter()
        .map(|row| {
            let (time, _) = row.text.split_once("  ").unwrap();
            time.strip_prefix("0:").unwrap().parse().unwrap()
        })
        .collect();
    for (at, came) in came.iter().enumerate() {
        let sent = 0.3 * (at + 1) as f64;
        assert!((sent - 0.05..sent + 2.0).contains(came), "{at}: {came}");
    }
    assert!(came[1] - came[0] > 0.15 && came[2] - came[1] > 0.15);
}

/// What comes with the one before, too soon to be told, does not wait for another to be told.
#[tokio::test]
async fn the_last_one_of_many_is_told_though_nothing_follows() {
    let server = server(|mut talk| async move {
        talk.head().await;
        talk.write(format!("{HEAD}\r\n")).await;
        for number in 0..50 {
            talk.write(format!("data: {number}\n\n")).await;
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        talk.left().await;
    })
    .await;
    let mut sending = Client::new().send(get(clear(&server)), Terms::default());
    until(&sending, |sizes| sizes.count == 50).await;
    sending.cancel();
    end(&mut sending).await;
}

#[tokio::test]
async fn what_had_come_is_kept_when_the_person_stops_it() {
    let server = server(|mut talk| async move {
        talk.head().await;
        talk.write(format!("{HEAD}Transfer-Encoding: chunked\r\n\r\n"))
            .await;
        talk.write(chunk("id: 7\nretry: 1\ndata: one\n\ndata: two\n\ndata: ha"))
            .await;
        talk.left().await;
    })
    .await;
    let mut sending = Client::new().send(get(clear(&server)), Terms::default());
    until(&sending, |sizes| sizes.count == 2).await;
    sending.cancel();
    let answer = done(end(&mut sending).await);
    assert_eq!(answer.cut, Some(Cut::Stopped));
    assert_eq!(answer.head.status, 200);
    assert_eq!(data(answer.events.as_ref().unwrap()), "one|two");
    let body = answer.body.bytes(0, 1000).unwrap();
    assert!(body.ends_with(b"data: ha"), "all that came is in the body");
    assert_eq!(answer.received, body.len() as u64);
    assert!(answer.timings.download.is_some());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(server.seen.connections(), 1);
    assert_eq!(server.seen.times("/events"), 1);
}

/// A browser would ask for the rest after `retry`, with the last id. Here nothing does.
#[tokio::test]
async fn one_that_is_cut_is_not_asked_for_again() {
    let server = server(|mut talk| async move {
        talk.head().await;
        talk.write(format!("{HEAD}Transfer-Encoding: chunked\r\n\r\n"))
            .await;
        talk.write(chunk("id: 7\nretry: 1\ndata: one\n\n{\"half\""))
            .await;
        // It goes away without saying that it had ended.
    })
    .await;
    let client = Client::new();
    let answer = done(fetch(&client, clear(&server), Terms::default()).await);
    let Some(Cut::Failed(error)) = &answer.cut else {
        panic!("{:?}", answer.cut);
    };
    assert_eq!(error.phase, Phase::Download);
    assert!(matches!(error.problem, SendProblem::Lost { .. }));
    assert_eq!(data(answer.events.as_ref().unwrap()), "one");
    // Long enough for another one to come, if there were one.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(server.seen.connections(), 1);
    assert_eq!(server.seen.times("/events"), 1);
}

#[tokio::test]
async fn a_line_that_was_cut_is_not_an_event() {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\n";
    let server = server(move |mut talk| async move {
        let first = talk.head().await.unwrap().remove(0);
        if first.contains("whole") {
            talk.write(format!("{head}\r\n{{\"a\":1}}\n{{\"a\":2}}"))
                .await;
        } else {
            talk.write(format!(
                "{head}Content-Length: 90\r\n\r\n{{\"a\":1}}\n{{\"a\":2"
            ))
            .await;
        }
    })
    .await;
    let client = Client::new();
    let whole = format!("http://127.0.0.1:{}/whole", server.port);
    let whole = done(fetch(&client, whole, Terms::default()).await);
    assert_eq!(data(whole.events.as_ref().unwrap()), "{\"a\":1}|{\"a\":2}");
    let cut = done(fetch(&client, clear(&server), Terms::default()).await);
    assert!(cut.cut.is_some());
    assert_eq!(data(cut.events.as_ref().unwrap()), "{\"a\":1}");
}

#[tokio::test]
async fn the_limit_of_the_whole_send_does_not_cut_a_stream_that_has_started() {
    let server = server(|mut talk| async move {
        let first = talk.head().await.unwrap().remove(0);
        if first.contains("never") {
            talk.left().await;
            return;
        }
        let head = if first.contains("plain") {
            "HTTP/1.1 200 OK\r\n"
        } else {
            HEAD
        };
        talk.write(format!("{head}\r\n")).await;
        for number in 0..4 {
            talk.write(format!("data: {number}\n\n")).await;
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    })
    .await;
    let terms = || Terms {
        limits: Limits {
            whole: Some(Duration::from_millis(400)),
            ..Limits::default()
        },
        ..Terms::default()
    };
    let client = Client::new();
    let answer = done(fetch(&client, clear(&server), terms()).await);
    assert_eq!(answer.cut, None);
    assert_eq!(data(answer.events.as_ref().unwrap()), "0|1|2|3");
    // Anything else is cut as it was: also a stream that does not start.
    for path in ["plain", "never"] {
        let address = format!("http://127.0.0.1:{}/{path}", server.port);
        let SendState::Failed(failure) = fetch(&client, address, terms()).await else {
            panic!("{path}");
        };
        let is_limit = matches!(
            failure.error.problem,
            SendProblem::TimedOut {
                limit: Limit::Whole,
                ..
            }
        );
        assert!(is_limit, "{path}: {:?}", failure.error);
    }
}

fn gzipped() -> Vec<Vec<u8>> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let flushed = |number| {
        write!(encoder, "data: {number}\n\n").unwrap();
        encoder.flush().unwrap();
        std::mem::take(encoder.get_mut())
    };
    (0..3).map(flushed).collect()
}

/// The same by Node's Brotli: there is no encoder here.
fn brotli() -> Vec<Vec<u8>> {
    vec![
        b"\x0b\x04\x80data: 0\n\n".to_vec(),
        b"\x40\x00\x80\x5f\x4a\x21\xa6\x08\xd1\x24\x18\x30".to_vec(),
        b"\x40\x00\x80\x5f\x4a\x41\xa6\x08\xd0\x24\x00\x30".to_vec(),
    ]
}

/// A server that compresses a stream flushes it after each event: it is not left waiting for more.
#[tokio::test]
async fn a_compressed_one_is_seen_as_it_comes_too() {
    for (coding, pieces) in [("gzip", gzipped()), ("br", brotli())] {
        let server = server(move |mut talk| {
            let pieces = pieces.clone();
            async move {
                talk.head().await;
                let encoded = format!("Content-Encoding: {coding}\r\nTransfer-Encoding: chunked");
                talk.write(format!("{HEAD}{encoded}\r\n\r\n")).await;
                for piece in pieces {
                    talk.write(chunk(piece)).await;
                }
                // Nothing more is sent, not even its end: nothing pushes these.
                talk.left().await;
            }
        })
        .await;
        let mut sending = Client::new().send(get(clear(&server)), Terms::default());
        let events = until(&sending, |sizes| sizes.count == 3).await;
        assert_eq!(data(&events), "0|1|2", "{coding}");
        sending.cancel();
        let answer = done(end(&mut sending).await);
        assert_eq!(answer.body.len(), 27, "{coding}");
        assert!(answer.received > 0);
    }
}

#[tokio::test]
async fn one_with_nothing_in_it_is_whole() {
    let server = server(|mut talk| async move {
        talk.head().await;
        talk.write(format!("{HEAD}Content-Length: 0\r\n\r\n")).await;
    })
    .await;
    let answer = done(fetch(&Client::new(), clear(&server), Terms::default()).await);
    assert_eq!(answer.cut, None);
    assert_eq!(answer.events.as_ref().unwrap().sizes().count, 0);
}

/// Letting go of the send stops it too, and the server sees that nobody listens any more.
#[tokio::test]
async fn one_that_nobody_wants_any_more_ends() {
    let (gone, mut has_gone) = tokio::sync::mpsc::channel::<()>(1);
    let server = server(move |mut talk| {
        let gone = gone.clone();
        async move {
            talk.head().await;
            talk.write(format!("{HEAD}\r\ndata: 1\n\n")).await;
            talk.left().await;
            let _ = gone.send(()).await;
        }
    })
    .await;
    let sending = Client::new().send(get(clear(&server)), Terms::default());
    let events = until(&sending, |sizes| sizes.count == 1).await;
    drop(sending);
    let gone = tokio::time::timeout(Duration::from_secs(10), has_gone.recv()).await;
    assert_eq!(gone, Ok(Some(())));
    // Whoever was reading it still can.
    assert_eq!(data(&events), "1");
}
