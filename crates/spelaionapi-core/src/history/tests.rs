//! What the store lets go of, and what it does not touch.

use std::time::Duration;

use rusqlite::Connection;
use spelaion_files::secret_reading::SecretSources;

use super::redacted::MOST_BODY;
use super::*;
use crate::collections::{self, Content, Row};
use crate::environments::{RequestOf, Step, Unsent};
use crate::send::{Arrival, Draft, Head, HttpVersion, Phase, SendError, SendProblem, Timings};

fn trace(address: &str) -> Trace {
    trace_with(address, None)
}

fn trace_with(address: &str, body: Option<collections::Body>) -> Trace {
    let unsent = Unsent {
        draft: Draft {
            method: "GET".into(),
            address: address.into(),
            headers: vec![Row::new("X-Api-Key", "hunter2")],
            body,
            ..Draft::default()
        },
        given: None,
        environment: None,
        request: RequestOf::New,
        trusted: None,
    };
    match unsent.prepare(&SecretSources::system()).unwrap() {
        Step::Ready(ready) => ready.into_trace(),
        other => panic!("{other:?}"),
    }
}

fn timings() -> Timings {
    Timings {
        wait: Some(Duration::from_micros(1500)),
        ..Timings::default()
    }
}

fn answered(body: &[u8]) -> SendState {
    let head = Head {
        status: 200,
        reason: "OK".into(),
        version: HttpVersion::Http1_1,
        headers: Vec::new(),
    };
    let body = Body::of(body).unwrap();
    SendState::Done(Arc::new(Answer::new(Arc::new(head), body, 9, timings())))
}

fn kept_of(state: &SendState) -> (String, BodyKept) {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    history.keep(&trace("http://a"), state, true).unwrap();
    let past = history.past(1).unwrap().unwrap();
    let SendState::Done(answer) = past.state else {
        panic!("it ended in another way");
    };
    let bytes = answer.body.bytes(0, usize::MAX / 2).unwrap();
    (String::from_utf8(bytes).unwrap(), past.body)
}

#[test]
fn only_the_last_ones_are_kept_and_the_bodies_of_fewer() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    for at in 1..=5 {
        let trace = trace(&format!("http://a/{at}"));
        history
            .keep_within(&trace, &answered(&[b'x'; 1000]), true, 3, 3000)
            .unwrap();
    }
    let all = history.list(None, 10).unwrap();
    let ids: Vec<_> = all.iter().map(|one| one.id).collect();
    assert_eq!(ids, [5, 4, 3]);
    assert_eq!(all[0].address, "http://a/5");
    assert_eq!(all[0].took, Duration::from_micros(1500));
    let page = history.list(Some(5), 1).unwrap();
    assert_eq!(page.iter().map(|one| one.id).collect::<Vec<_>>(), [4]);
    let kept = |id| history.past(id).unwrap().unwrap().body;
    assert_eq!(
        [kept(5), kept(4), kept(3)],
        [BodyKept::Whole, BodyKept::Whole, BodyKept::MadeRoom]
    );
    assert!(history.past(2).unwrap().is_none());

    history.delete(4).unwrap();
    assert_eq!(history.list(None, 10).unwrap().len(), 2);
    history.clear().unwrap();
    assert!(history.list(None, 10).unwrap().is_empty());
    let bytes = std::fs::read(dir.path().join("api/history.db")).unwrap();
    assert!(!bytes.windows(8).any(|window| window == b"http://a"));
}

/// The bodies that are sent take their place too.
#[test]
fn the_bodies_of_the_requests_make_room_for_newer_ones() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    let body = |size: usize| {
        let (text, variables) = ("x".repeat(size), false);
        collections::Body::Text(Content::Text { text, variables })
    };
    for _ in 0..20 {
        let trace = trace_with("http://a/1", Some(body(1000)));
        history
            .keep_within(&trace, &answered(b"ok"), true, 100, 3000)
            .unwrap();
    }
    for id in 1..=20 {
        let past = history.past(id).unwrap().unwrap();
        let is_there = id > 18;
        assert_eq!(past.request.body, is_there.then(|| body(1000)), "{id}");
        assert_eq!(past.request.without_body, !is_there);
        assert_eq!(past.body == BodyKept::Whole, is_there);
        assert_eq!(past.request.address, "http://a/1");
    }
    // One that had none does not say that it had.
    history
        .keep_within(&trace("http://a"), &answered(b"ok"), true, 100, 1)
        .unwrap();
    assert!(!history.past(21).unwrap().unwrap().request.without_body);
}

#[test]
fn a_long_body_is_cut_where_no_secret_is_left_in_half() {
    assert_eq!(
        kept_of(&answered(b"a hunter2 b")),
        ("a *** b".into(), BodyKept::Whole)
    );
    // The secret is where what is read of it ends.
    for before in 0..8 {
        let end = MOST_BODY + 32 * 1024;
        let long = format!(
            "{}hunter2{}",
            "ñ".repeat((end - before) / 2),
            "b".repeat(99)
        );
        let (text, kept) = kept_of(&answered(long.as_bytes()));
        assert_eq!(kept, BodyKept::Start);
        assert!(text.len() <= MOST_BODY && text.chars().all(|c| c == 'ñ'));
    }
    let long = "x".repeat(MOST_BODY + 1);
    assert_eq!(kept_of(&answered(long.as_bytes())).1, BodyKept::Start);
}

#[test]
fn what_is_not_text_is_not_kept() {
    let utf_16: Vec<u8> = "hunter2"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    for body in [&b"\x89PNG\xff"[..], &utf_16] {
        assert_eq!(kept_of(&answered(body)), (String::new(), BodyKept::NotText));
    }
}

#[test]
fn what_the_system_says_of_a_failure_has_no_secret() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    let detail = "it said hunter2".to_owned();
    let state = SendState::Failed(Arc::new(Failure {
        error: SendError {
            phase: Phase::Wait,
            problem: SendProblem::NotHttp { detail },
            arrival: Arrival::Maybe,
        },
        timings: timings(),
        hops: Vec::new(),
    }));
    history.keep(&trace("http://a"), &state, true).unwrap();
    let SendState::Failed(failure) = history.past(1).unwrap().unwrap().state else {
        panic!("it ended in another way");
    };
    let detail = "it said ***".to_owned();
    assert_eq!(failure.error.problem, SendProblem::NotHttp { detail });
}

#[test]
fn one_that_has_not_ended_is_not_kept_and_one_that_was_stopped_is() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    let trace = trace("http://a");
    history.keep(&trace, &SendState::Waiting, true).unwrap();
    assert!(history.list(None, 9).unwrap().is_empty());
    history.keep(&trace, &SendState::Cancelled, true).unwrap();
    assert_eq!(
        history.list(None, 9).unwrap()[0].outcome,
        Outcome::Cancelled
    );
}

#[test]
fn a_history_of_a_newer_version_is_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    drop(History::open(dir.path()).unwrap());
    let file = dir.path().join("api/history.db");
    let database = Connection::open(&file).unwrap();
    database.pragma_update(None, "user_version", 2).unwrap();
    drop(database);
    let before = std::fs::read(&file).unwrap();
    let told = History::open(dir.path()).map(drop).unwrap_err();
    assert!(matches!(told, HistoryError::Newer), "{told}");
    assert_eq!(std::fs::read(&file).unwrap(), before);
}
