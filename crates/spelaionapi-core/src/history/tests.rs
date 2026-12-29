//! What the store lets go of, and what it does not touch.

use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use spelaion_files::secret_reading::SecretSources;

use super::redacted::{MOST_BODY, MOST_GIVEN};
use super::store::FIND;
use super::*;
use crate::collections::{self, Content, Row};
use crate::environments::{RequestOf, Step, Unsent};
use crate::send::{
    Arrival, Draft, Head, HttpVersion, Phase, SendError, SendProblem, SentCookies, Timings,
};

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
    kept_with(&trace("http://a"), state)
}

fn kept_with(trace: &Trace, state: &SendState) -> (String, BodyKept) {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    history.keep(trace, state, true).unwrap();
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

/// The last one that is looked for, and one byte more.
#[test]
fn with_more_cookies_than_are_looked_for_nothing_that_came_is_told() {
    const LAST: &str = "hunter2-the-last";
    for (len, is_kept) in [(MOST_GIVEN, true), (MOST_GIVEN + 1, false)] {
        let cookies = SentCookies::default();
        let filled = len - "s=:".len() - LAST.len();
        let sent = format!(
            "s={}:{LAST}",
            "a1".repeat(filled.div_ceil(2)).split_at(filled).0
        );
        assert_eq!(sent.len(), len);
        // It went twice, and is the same one.
        cookies.note(&sent);
        cookies.note(&sent);
        let trace = trace("http://a").sent_now(false, cookies);

        let came = answered(format!("it said {LAST}").as_bytes());
        let (text, body) = kept_with(&trace, &came);
        let dir = tempfile::tempdir().unwrap();
        let history = History::open(dir.path()).unwrap();
        let detail = format!("it said {LAST}");
        let state = SendState::Failed(Arc::new(Failure {
            error: SendError {
                phase: Phase::Wait,
                problem: SendProblem::NotHttp { detail },
                arrival: Arrival::Maybe,
            },
            timings: timings(),
            hops: Vec::new(),
        }));
        history.keep(&trace, &state, true).unwrap();
        let SendState::Failed(failure) = history.past(1).unwrap().unwrap().state else {
            panic!("it ended in another way");
        };
        let detail = if is_kept { "it said ***" } else { "" }.to_owned();
        assert_eq!(text, detail);
        let kept = if is_kept {
            BodyKept::Whole
        } else {
            BodyKept::MayHaveSecret
        };
        assert_eq!(body, kept);
        assert_eq!(failure.error.problem, SendProblem::NotHttp { detail });
    }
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

/// Writes `rows`, of `at_ms, request_id, environment, method, address, status` and its request,
/// as the store does.
fn written_in(folder: &Path, rows: &str) {
    let database = Connection::open(folder.join("api/history.db")).unwrap();
    database.pragma_update(None, "secure_delete", true).unwrap();
    database
        .execute_batch(&format!(
            "insert into sends (at_ms, request_id, environment, method, address, status, request,
                 outcome, total_us, ending, body, body_kept, unverified)
             select column1, column2, column3, column4, column5, column6, column7,
                 iif(column6 is null, 'failed', 'answered'), 1500, '\"Cancelled\"', null,
                 '\"whole\"', 0
             from ({rows})"
        ))
        .unwrap();
}

fn found(history: &History, text: &str, request: Option<&str>) -> Vec<i64> {
    let sought = Sought {
        text: text.into(),
        request: request.map(str::to_owned),
    };
    let found = history.find(&sought, None, 100).unwrap();
    found.iter().map(|one| one.id).collect()
}

#[test]
fn each_word_is_looked_for_in_all_that_the_list_shows() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    written_in(
        dir.path(),
        "values (1, 'c/a', 'Producción', 'GET', 'https://a.test/Users?id=404', 200, '{}'),
             (2, 'c/b', 'Producción', 'POST', 'https://a.test/users', 404, '{}'),
             (3, 'c/a', null, 'GET', 'https://a.test/100%_done', null, '{}'),
             (4, null, 'Local', 'DELETE', 'https://b.test/É', 204, '{}')",
    );
    let of = |text: &str, request: &str| found(&history, text, Some(request));
    let found = |text: &str| found(&history, text, None);
    assert_eq!(found(""), [4, 3, 2, 1]);
    assert_eq!(found("  \t "), [4, 3, 2, 1]);
    assert_eq!(found("USERS"), [2, 1]);
    // In any order, and each in any place: the second has it as its status.
    assert_eq!(found("404 users"), [2, 1]);
    assert_eq!(found("post 404"), [2]);
    assert_eq!(found("PRODUCCIÓN get"), [1]);
    assert_eq!(found("/é"), [4]);
    // They are looked for as they are, and mean nothing else.
    assert_eq!(found("100%_"), [3]);
    for nothing in [
        "%",
        "_done users",
        "a%test",
        "*",
        "'",
        "\"",
        "failed",
        "c/a",
    ] {
        let ids = if nothing == "%" { vec![3] } else { Vec::new() };
        assert_eq!(found(nothing), ids, "{nothing}");
    }

    assert_eq!(of("", "c/a"), [3, 1]);
    assert_eq!(of("users", "c/a"), [1]);
    assert_eq!(of("", "c"), [0i64; 0]);
    // A page goes on from the last one that was found.
    let sought = Sought {
        text: "users".into(),
        request: None,
    };
    let page = |before| history.find(&sought, before, 1).unwrap();
    assert_eq!(page(None)[0].id, 2);
    assert_eq!(page(Some(2))[0].id, 1);
    assert!(page(Some(1)).is_empty());
}

#[test]
fn from_one_of_a_request_to_the_one_before_and_after() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    written_in(
        dir.path(),
        "values (1, 'a', null, 'GET', '/', 200, '{}'), (2, 'b', null, 'GET', '/', 200, '{}'),
             (3, 'a', null, 'GET', '/', 200, '{}'), (4, 'a', null, 'GET', '/', 200, '{}'),
             (5, null, null, 'GET', '/', 200, '{}')",
    );
    let beside = |request: &str, id| {
        let Beside { older, newer } = history.beside(request, id).unwrap();
        (older, newer)
    };
    assert_eq!(beside("a", None), (Some(4), None));
    assert_eq!(beside("a", Some(4)), (Some(3), None));
    assert_eq!(beside("a", Some(3)), (Some(1), Some(4)));
    assert_eq!(beside("a", Some(1)), (None, Some(3)));
    assert_eq!(beside("b", Some(2)), (None, None));
    assert_eq!(beside("nobody's", None), (None, None));
    // One that was deleted still says where it was.
    history.delete(3).unwrap();
    assert_eq!(beside("a", Some(3)), (Some(1), Some(4)));
}

#[test]
fn what_is_too_old_is_deleted_and_nothing_of_it_is_left() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    let rows: Vec<String> = (0..500)
        .map(|at| {
            let when = if at % 3 == 0 { "ancient" } else { "recent" };
            let at = if at % 3 == 0 { at } else { 10_000 + at };
            format!("({at}, 'a', null, 'GET', 'https://a.test/{when}/{at}', 200, '{{}}')")
        })
        .collect();
    written_in(dir.path(), &format!("values {}", rows.join(", ")));
    history.delete_before(0).unwrap();
    assert_eq!(found(&history, "ancient", None).len(), 100);
    history.delete_before(10_000).unwrap();
    assert!(found(&history, "ancient", None).is_empty());
    assert_eq!(history.list(None, 999).unwrap().len(), 333);
    let bytes = std::fs::read(dir.path().join("api/history.db")).unwrap();
    assert!(bytes.windows(6).any(|window| window == b"recent"));
    assert!(!bytes.windows(7).any(|window| window == b"ancient"));
}

/// Time is what a person waits, with room for a slow machine and a build that is not a release.
#[test]
fn a_full_history_answers_at_once() {
    const AT_ONCE: Duration = Duration::from_millis(1500);
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    // Each one with a body, and all of them together with less than makes room.
    written_in(
        dir.path(),
        &format!(
            "with recursive n(i) as (select 1 union all select i + 1 from n where i < {MOST_ENTRIES})
             select i as column1, 'c/' || (i % 300) as column2, 'Staging' as column3,
                 'GET' as column4, 'https://api.example.test/v1/users/' || i as column5,
                 iif(i % 50 = 0, 500, 200) as column6,
                 '{{\"method\":\"GET\",\"body\":{{\"text\":\"' || printf('%.*c', 300, 'x') || '\"}}}}' as column7
             from n"
        ),
    );
    let timed = |what: &str, work: &dyn Fn()| {
        let before = Instant::now();
        work();
        let took = before.elapsed();
        println!("{what}: {took:?}");
        assert!(took < AT_ONCE, "{what} took {took:?}");
    };
    timed("the last ones", &|| {
        assert_eq!(found(&history, "", None).len(), 100);
    });
    timed("the only one that has it", &|| {
        assert_eq!(found(&history, "users/77 get 200 c", None).len(), 0);
        assert_eq!(found(&history, "users/1 staging 500", None).len(), 100);
    });
    timed("what is not there", &|| {
        assert!(found(&history, "nowhere", None).is_empty());
    });
    timed("those of a request", &|| {
        assert_eq!(found(&history, "", Some("c/7")).len(), 100);
        assert!(found(&history, "nowhere", Some("c/7")).is_empty());
    });
    timed("the one before of a request that has none", &|| {
        assert_eq!(history.beside("nobody's", None).unwrap(), Beside::default());
    });
    timed("one more", &|| {
        history
            .keep(&trace("http://a"), &answered(b"ok"), true)
            .unwrap();
    });
    assert_eq!(history.list(None, usize::MAX).unwrap().len(), MOST_ENTRIES);

    // Nothing of what was sent or answered is read to look for something.
    let database = Connection::open(dir.path().join("api/history.db")).unwrap();
    let plan: String = database
        .query_row(
            &format!("explain query plan {FIND}"),
            rusqlite::params![i64::MAX, None::<String>],
            |row| row.get(3),
        )
        .unwrap();
    assert!(plan.contains("USING COVERING INDEX sends_listed"), "{plan}");
}

/// One that was written before there was anything to look for in it.
#[test]
fn a_history_of_before_can_be_looked_in() {
    let dir = tempfile::tempdir().unwrap();
    drop(History::open(dir.path()).unwrap());
    let file = dir.path().join("api/history.db");
    let database = Connection::open(&file).unwrap();
    database
        .execute_batch("drop index sends_listed; drop index sends_bodies")
        .unwrap();
    drop(database);
    written_in(
        dir.path(),
        "values (1, null, null, 'GET', 'https://a.test/old', 200, '{}')",
    );
    let history = History::open(dir.path()).unwrap();
    assert_eq!(found(&history, "old", None), [1]);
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
