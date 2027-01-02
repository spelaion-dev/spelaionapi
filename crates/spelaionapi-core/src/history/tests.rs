//! What the store lets go of, and what it does not touch.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use rusqlite::Connection;
use spelaion_files::secret_reading::SecretSources;

use super::redacted::MOST_BODY;
use super::store::{FIND, PART, PART_BODIES, TAKEN};
use super::*;
use crate::collections::{self, Content, GraphQl, GraphQlDocument, Row, Times};
use crate::environments::{RequestOf, Step, Unsent};
use crate::graphql::LOGIN;
use crate::proxy::PersonsProxy;
use crate::send::{Arrival, Draft, Head, HttpVersion, Phase, SendError, SendProblem, Timings};

fn trace(address: &str) -> Trace {
    trace_with(address, None)
}

fn trace_with(address: &str, body: Option<collections::Body>) -> Trace {
    prepared(unsent(address, body))
}

fn unsent(address: &str, body: Option<collections::Body>) -> Unsent {
    Unsent {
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
        proxy: PersonsProxy::directly(),
        trusted: None,
    }
}

fn prepared(unsent: Unsent) -> Trace {
    match unsent.prepare(&SecretSources::system()).unwrap() {
        Step::Ready(ready) => ready.into_trace(),
        other => panic!("{other:?}"),
    }
}

/// A request that is opened from it says the same again (ADR-008).
#[test]
fn what_was_made_up_is_kept_as_it_was_sent() {
    let text = "{\"id\": \"{{$guid.a}}\", \"on\": \"{{$date}}\"}".to_owned();
    let body = collections::Body::Json(Content::Text {
        text,
        variables: true,
    });
    let trace = trace_with("http://a/{{$guid.a}}?n={{$randomInt:7:7}}", Some(body));
    let kept = &trace.request;
    let id = kept.address.strip_prefix("http://a/").unwrap();
    let id = id.strip_suffix("?n=7").unwrap();
    assert_eq!(id.len(), 36);
    assert_eq!(trace.address, kept.address);
    let Some(collections::Body::Json(Content::Text { text, .. })) = &kept.body else {
        panic!("it had one");
    };
    assert!(text.contains(id) && !text.contains("{{"), "{text}");

    // As when it is typed, what may be secret by its name is not kept: any `key` may.
    let mut hidden = Vec::new();
    for (name, is_kept) in [
        ("Idempotency-Key", false),
        ("X-Request-Id", true),
        ("X-Api-Key", false),
    ] {
        let mut unsent = unsent("http://a", None);
        unsent.draft.headers = vec![Row::new(name, "{{$guid}}")];
        let kept = prepared(unsent).request.headers.remove(0).value.unwrap();
        if (kept.len() == 36) != is_kept {
            hidden.push((name, kept));
        }
    }
    assert_eq!(hidden, []);
}

/// The ones of the request itself: what it leaves out is still its folder's when it is opened again.
#[test]
fn how_long_it_said_that_it_may_take_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    let all = [
        (None, None),
        (Some(3), None),
        (None, Some(45)),
        (Some(3), Some(45)),
    ];
    for (connect_timeout, timeout) in all {
        let mut unsent = unsent("http://a", None);
        unsent.draft.options.connect_timeout = connect_timeout;
        unsent.draft.options.timeout = timeout;
        history
            .keep(&prepared(unsent), &answered(b"ok"), true)
            .unwrap();
    }
    let times = |id| history.past(id).unwrap().unwrap().request.times;
    for (id, (connect_timeout, timeout)) in (1..).zip(all) {
        let said = Times {
            connect_timeout,
            timeout,
        };
        assert_eq!(times(id), said);
    }

    // What an earlier version kept says nothing of them, and opens.
    let database = Connection::open(dir.path().join("api/history.db")).unwrap();
    let changed = database
        .execute(
            "UPDATE sends SET request = json_remove(request, '$.times') WHERE id = 4",
            [],
        )
        .unwrap();
    assert_eq!(changed, 1);
    assert_eq!(times(4), Times::default());
    assert_eq!(times(3).timeout, Some(45));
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
fn what_a_graphql_server_was_asked_is_kept_without_its_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    let asked = |query: &str, variables: &str| {
        collections::Body::Graphql(GraphQl {
            document: GraphQlDocument::Query {
                query: query.into(),
            },
            query_variables: Some(variables.into()),
            operation: Some("A".into()),
            variables: true,
        })
    };
    // In the address and in the body: the secret is the one of a header too.
    let query = "query A($p: String) { a(password: $p, b: \"hunter2\", c: 1) }";
    let body = asked(query, "{\"p\": \"another-one\", \"d\": 2}");
    let trace = trace_with("http://a/g", Some(body));
    history.keep(&trace, &answered(b"ok"), true).unwrap();
    let past = history.past(1).unwrap().unwrap();
    let Some(collections::Body::Graphql(kept)) = past.request.body else {
        panic!("{:?}", past.request.body);
    };
    let said = format!("{kept:?}");
    for secret in ["hunter2", "another-one"] {
        assert!(!said.contains(secret), "{said}");
    }
    let GraphQlDocument::Query { query } = kept.document else {
        panic!("{said}");
    };
    assert!(query.starts_with("query A($p: String) { a(password: $p, b: "));
    assert!(kept.query_variables.unwrap().ends_with("\"d\": 2}"));
    assert_eq!(kept.operation.as_deref(), Some("A"));
    let file = std::fs::read(dir.path().join("api/history.db")).unwrap_or_default();
    let has = |text: &str| file.windows(text.len()).any(|one| one == text.as_bytes());
    assert!(!has("another-one") && !has("hunter2"));
}

/// What goes after a secret in it is none: nor is it hidden in what was answered.
#[test]
fn a_query_with_no_commas_is_kept_as_it_was_written() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    let body = collections::Body::Graphql(GraphQl {
        document: GraphQlDocument::Query {
            query: LOGIN.into(),
        },
        query_variables: Some("{\"email\": \"ana@b.test\", \"password\": \"another-one\"}".into()),
        operation: None,
        variables: true,
    });
    let answer = "{\"email\": \"ana@b.test\", \"by\": \"email\"}";
    let trace = trace_with("http://a/g", Some(body));
    let answered = answered(answer.as_bytes());
    history.keep(&trace, &answered, true).unwrap();
    let past = history.past(1).unwrap().unwrap();
    let Some(collections::Body::Graphql(kept)) = past.request.body else {
        panic!("{:?}", past.request.body);
    };
    let query = LOGIN.to_owned();
    assert_eq!(kept.document, GraphQlDocument::Query { query });
    let variables = kept.query_variables.unwrap();
    assert!(variables.starts_with("{\"email\": \"ana@b.test\", \"password\": "));
    assert!(!variables.contains("another-one"), "{variables}");
    let SendState::Done(done) = past.state else {
        panic!("it ended in another way");
    };
    let bytes = done.body.bytes(0, usize::MAX / 2).unwrap();
    assert_eq!(String::from_utf8(bytes).unwrap(), answer);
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
        way: None,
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
    assert_eq!(history.delete_old(|| Some(0)).unwrap(), OldSends::None);
    assert_eq!(found(&history, "ancient", None).len(), 100);
    assert_eq!(
        history.delete_old(|| Some(10_000)).unwrap(),
        OldSends::Deleted
    );
    assert!(found(&history, "ancient", None).is_empty());
    assert_eq!(history.list(None, 999).unwrap().len(), 333);
    let bytes = std::fs::read(dir.path().join("api/history.db")).unwrap();
    assert!(bytes.windows(6).any(|window| window == b"recent"));
    assert!(!bytes.windows(7).any(|window| window == b"ancient"));
}

/// Whoever else reads the file waits for each write whole, so none may be of all of them.
#[test]
fn many_are_deleted_in_parts() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    // One of each five is not old.
    many_in(dir.path(), 3 * PART);
    /// How many rows each write of `work` had.
    fn writes(history: &History, work: impl FnOnce()) -> Vec<usize> {
        let rows = Arc::new(AtomicUsize::new(0));
        let writes = Arc::new(Mutex::new(Vec::new()));
        {
            let mut database = history.database();
            let count = rows.clone();
            let hook = move |_, _: &str, _: &str, _| {
                count.fetch_add(1, Ordering::Relaxed);
            };
            database.update_hook(Some(hook)).unwrap();
            let writes = writes.clone();
            let hook = move || {
                let rows = rows.swap(0, Ordering::Relaxed);
                writes.lock().unwrap().push(rows);
                false
            };
            database.commit_hook(Some(hook)).unwrap();
        }
        work();
        let mut database = history.database();
        database.commit_hook(None::<fn() -> bool>).unwrap();
        let found = writes.lock().unwrap().clone();
        found.into_iter().filter(|rows| *rows > 0).collect()
    }
    let old = writes(&history, || {
        history.delete_old(|| Some(10_000)).unwrap();
    });
    assert_eq!(old, [PART, PART, 2 * PART / 5]);
    assert_eq!(history.list(None, usize::MAX).unwrap().len(), 3 * PART / 5);
    let rest = writes(&history, || history.clear().unwrap());
    assert_eq!(rest, [3 * PART / 5]);
    assert!(history.list(None, 1).unwrap().is_empty());
    // With large bodies there are fewer in each.
    many_in(dir.path(), 10);
    let database = Connection::open(dir.path().join("api/history.db")).unwrap();
    let body = "x".repeat(PART_BODIES / 4);
    let large = "update sends set body = ?1";
    database.execute(large, [body]).unwrap();
    drop(database);
    let old = writes(&history, || {
        history.delete_old(|| Some(10_000)).unwrap();
    });
    // The fifth and the tenth are not old.
    assert_eq!(old, [4, 3, 1]);
    history.clear().unwrap();
    many_in(dir.path(), 2 * PART + 1);
    let all = writes(&history, || history.clear().unwrap());
    assert_eq!(all, [PART, PART, 1]);
    assert!(history.list(None, 1).unwrap().is_empty());
}

/// `many` sends that end in `/1`, `/2`…: one of each five is of 10,000, and the others of 1.
fn many_in(folder: &Path, many: usize) {
    written_in(
        folder,
        &format!(
            "with recursive n(i) as (select 1 union all select i + 1 from n where i < {many})
             select iif(i % 5 = 0, 10_000, 1) as column1, null as column2, null as column3,
                 'GET' as column4, 'https://a.test/' || i as column5, 200 as column6,
                 '{{}}' as column7
             from n"
        ),
    );
}

/// Between two parts the history is as any other: it is listed, and one that ends is kept.
#[test]
fn while_the_old_ones_are_deleted_others_are_kept_and_listed() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    many_in(dir.path(), 2 * PART);
    let kept = Mutex::new(Vec::new());
    let since = || {
        let id = history.keep(&trace("http://a"), &SendState::Cancelled, true);
        let id = id.unwrap().unwrap();
        assert_eq!(history.list(None, 1).unwrap()[0].id, id);
        kept.lock().unwrap().push(id);
        Some(10_000)
    };
    assert_eq!(history.delete_old(since).unwrap(), OldSends::Deleted);
    let kept = kept.into_inner().unwrap();
    // When it is asked for, and before each of the two parts.
    assert_eq!(kept.len(), 3);
    let left = history.list(None, usize::MAX).unwrap();
    assert_eq!(left.len(), 2 * PART / 5 + kept.len());
    assert!(kept.iter().all(|id| left.iter().any(|one| one.id == *id)));
}

#[test]
fn to_choose_another_time_changes_what_is_being_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    many_in(dir.path(), 3 * PART);
    let asked = AtomicUsize::new(0);
    // After the first part, for ever.
    let since = || (asked.fetch_add(1, Ordering::Relaxed) < 2).then_some(10_000);
    let old = history.delete_old(since).unwrap();
    assert_eq!(old, OldSends::Stopped { any: true });
    let left = || history.list(None, usize::MAX).unwrap().len();
    assert_eq!(left(), 2 * PART);
    let old = history.delete_old(|| None).unwrap();
    assert_eq!(old, OldSends::Stopped { any: false });
    assert_eq!(left(), 2 * PART);
}

/// A send can end once another time is chosen, and before the deletion of before has seen it.
#[test]
fn who_asks_while_the_old_ones_are_deleted_goes_on_with_them_by_its_own_time() {
    let dir = tempfile::tempdir().unwrap();
    let history = &History::open(dir.path()).unwrap();
    many_in(dir.path(), 3 * PART);
    let asked = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let (start, others) = mpsc::channel();
        let others = scope.spawn(move || {
            others.recv().unwrap();
            let ask = || history.delete_old(|| Some(10_001)).unwrap();
            [scope.spawn(ask), scope.spawn(ask)].map(|one| one.join().unwrap())
        });
        let since = || {
            // After the first part.
            if asked.fetch_add(1, Ordering::Relaxed) == 2 {
                start.send(()).unwrap();
                let limit = Instant::now() + Duration::from_secs(30);
                while *history.asked_old.lock().unwrap() < 3 {
                    assert!(Instant::now() < limit, "the others did not ask for it");
                    std::thread::yield_now();
                }
            }
            Some(10_000)
        };
        let first = history.delete_old(since).unwrap();
        assert_eq!(first, OldSends::Stopped { any: true });
        let others = others.join().unwrap();
        // Only the last one.
        assert!(others.contains(&OldSends::Stopped { any: false }));
        assert!(others.contains(&OldSends::Deleted));
    });
    assert_eq!(asked.into_inner(), 3);
    assert!(history.list(None, 1).unwrap().is_empty());
}

/// Two sends that end just when another time is chosen can cross: the one that looked at the time
/// before asks for it after the other.
#[test]
fn who_asks_by_a_time_that_is_not_chosen_any_more_takes_it_over_from_nobody() {
    let dir = tempfile::tempdir().unwrap();
    let history = &History::open(dir.path()).unwrap();
    many_in(dir.path(), 3 * PART);
    let asked = AtomicUsize::new(0);
    let (tell, told) = mpsc::channel();
    std::thread::scope(|scope| {
        let since = || {
            // Between two parts.
            if asked.fetch_add(1, Ordering::Relaxed) == 2 {
                let tell = tell.clone();
                scope.spawn(move || {
                    let late = history.delete_old(|| None).unwrap();
                    assert_eq!(late, OldSends::Stopped { any: false });
                    tell.send(()).unwrap();
                });
                // It has asked by then, whether it waits for this one or not.
                let _ = told.recv_timeout(Duration::from_secs(5));
            }
            Some(10_001)
        };
        assert_eq!(history.delete_old(since).unwrap(), OldSends::Deleted);
    });
    assert!(history.list(None, 1).unwrap().is_empty());
}

/// Otherwise another could be chosen between the two, and one with the time before would stop the
/// one who has it.
#[test]
fn nobody_asks_between_looking_at_the_time_and_having_a_turn() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    many_in(dir.path(), 5);
    let looked = AtomicUsize::new(0);
    let since = || {
        if looked.fetch_add(1, Ordering::Relaxed) == 0 {
            assert!(history.asked_old.try_lock().is_err());
        }
        Some(10_001)
    };
    assert_eq!(history.delete_old(since).unwrap(), OldSends::Deleted);
}

/// Another SpelaionAPI that waits for the file only looks now and then.
#[test]
fn between_two_parts_the_file_is_let_go_for_as_long_as_it_was_held() {
    const HELD: Duration = Duration::from_millis(300);
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    many_in(dir.path(), 2 * PART);
    // The first part takes that long at least, however quick the disk is.
    let held = Arc::new(Mutex::new(None));
    let hook = {
        let held = held.clone();
        move |_, _: &str, _: &str, _| {
            held.lock().unwrap().get_or_insert_with(|| {
                std::thread::sleep(HELD);
                Instant::now()
            });
        }
    };
    history.database().update_hook(Some(hook)).unwrap();
    let let_go = Mutex::new(None);
    let since = || {
        if let Some(held) = *held.lock().unwrap() {
            let_go.lock().unwrap().get_or_insert(held.elapsed());
        }
        Some(10_001)
    };
    assert_eq!(history.delete_old(since).unwrap(), OldSends::Deleted);
    let let_go = let_go.into_inner().unwrap().unwrap();
    assert!(let_go >= HELD, "it was let go for {let_go:?}");
}

/// Sends that end one after another take it over from each other, each after a part.
#[test]
fn who_takes_the_deletion_over_goes_on_from_where_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    // One that is old, after recent ones whose bodies are four parts.
    many_in(dir.path(), 9);
    let database = Connection::open(dir.path().join("api/history.db")).unwrap();
    let body = "x".repeat(PART_BODIES / 2);
    let recent = "update sends set at_ms = 10_000, body = ?1 where id < 9";
    assert_eq!(database.execute(recent, [body]).unwrap(), 8);
    for _ in 0..5 {
        let asked = AtomicUsize::new(0);
        let since = || (asked.fetch_add(1, Ordering::Relaxed) < 2).then_some(10_000);
        history.delete_old(since).unwrap();
    }
    let left = history.list(None, usize::MAX).unwrap();
    assert_eq!(
        left.iter().map(|one| one.id).collect::<Vec<_>>(),
        [8, 7, 6, 5, 4, 3, 2, 1]
    );
}

#[test]
fn whether_one_is_too_old_is_known_for_any_time() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    assert!(!history.has_before(i64::MAX).unwrap());
    // Four of 1, and one of 10,000.
    many_in(dir.path(), 5);
    let has = |at| history.has_before(at).unwrap();
    assert_eq!([1, 2, 10_000].map(has), [false, true, true]);
    for id in 1..5 {
        history.delete(id).unwrap();
    }
    assert_eq!([2, 10_000, 10_001].map(has), [false, false, true]);
}

/// The list is what is left, and the rest goes when it can.
#[test]
fn a_deletion_that_fails_half_way_leaves_the_rest_and_can_be_asked_for_again() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    many_in(dir.path(), 3 * PART);
    let database = Connection::open(dir.path().join("api/history.db")).unwrap();
    let refuse = format!(
        "create trigger refuse before delete on sends when old.id = {}
         begin select raise(abort, 'no'); end",
        PART + 1
    );
    database.execute_batch(&refuse).unwrap();
    assert!(history.clear().is_err());
    let left = history.list(None, usize::MAX).unwrap();
    assert_eq!(left.len(), 2 * PART);
    // Nor are the old ones, and it is not taken for being done still.
    assert!(history.delete_old(|| Some(10_000)).is_err());
    assert_eq!(history.list(None, usize::MAX).unwrap().len(), 2 * PART);
    database.execute_batch("drop trigger refuse").unwrap();
    let old = history.delete_old(|| Some(10_000));
    assert_eq!(old.unwrap(), OldSends::Deleted);
    history.clear().unwrap();
    assert!(history.list(None, 1).unwrap().is_empty());
}

/// One that cannot be deleted does not keep the ones before it, when they are too old too.
#[test]
fn after_a_failure_the_deletion_begins_from_the_first_one_again() {
    let dir = tempfile::tempdir().unwrap();
    let history = History::open(dir.path()).unwrap();
    many_in(dir.path(), 3 * PART);
    let database = Connection::open(dir.path().join("api/history.db")).unwrap();
    // In the part after the one where it stops, and not in the first one of all that are left.
    let refuse = format!(
        "create trigger refuse before delete on sends when old.id = {}
         begin select raise(abort, 'no'); end",
        PART * 11 / 5
    );
    database.execute_batch(&refuse).unwrap();
    let asked = AtomicUsize::new(0);
    // It stops after a part. One of each five is not old yet.
    let since = || (asked.fetch_add(1, Ordering::Relaxed) < 2).then_some(10_000);
    let old = history.delete_old(since).unwrap();
    assert_eq!(old, OldSends::Stopped { any: true });
    let first = || history.list(None, usize::MAX).unwrap().last().unwrap().id;
    assert!(history.delete_old(|| Some(10_001)).is_err());
    assert_eq!(first(), 5);
    assert!(history.delete_old(|| Some(10_001)).is_err());
    assert_eq!(first(), i64::try_from(2 * PART + 1).unwrap());
}

/// What `work` asks of the database: the steps that it goes through, in thousands, and the rows
/// that it writes. They are the same on any machine, however busy its disk is.
fn asked(history: &History, work: impl FnOnce()) -> (usize, u64) {
    let steps = Arc::new(AtomicUsize::new(0));
    let count = {
        let steps = steps.clone();
        move || {
            steps.fetch_add(1, Ordering::Relaxed);
            false
        }
    };
    let before = {
        let mut database = history.database();
        database.progress_handler(1000, Some(count)).unwrap();
        database.total_changes()
    };
    work();
    let mut database = history.database();
    database.progress_handler(0, None::<fn() -> bool>).unwrap();
    (
        steps.load(Ordering::Relaxed),
        database.total_changes() - before,
    )
}

/// By what each thing asks of the database, and not by how long it takes: that is of the machine.
/// The smoke test looks at the clock, in the app.
#[test]
fn a_full_history_answers_at_once() {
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
    // Up to so many thousands of steps, and so many rows written.
    let asks = |what: &str, most: usize, rows: u64, work: &dyn Fn()| {
        let (steps, written) = asked(&history, work);
        println!("{what}: {steps} thousand steps, {written} rows");
        assert!(steps <= most, "{what}: {steps} thousand steps");
        assert_eq!(written, rows, "{what}");
    };
    asks("the last ones", 2, 0, &|| {
        assert_eq!(found(&history, "", None).len(), 100);
    });
    asks("what is not there", 2000, 0, &|| {
        assert!(found(&history, "nowhere", None).is_empty());
    });
    asks("those of a request", 800, 0, &|| {
        assert!(found(&history, "nowhere", Some("c/7")).is_empty());
    });
    asks("whether one is too old, with none", 500, 0, &|| {
        assert!(!history.has_before(1).unwrap());
    });
    asks("the one before of a request that has none", 800, 0, &|| {
        assert_eq!(history.beside("nobody's", None).unwrap(), Beside::default());
    });
    let one_more = |bodies| {
        let kept = history.keep_within(
            &trace("http://a"),
            &answered(b"ok"),
            true,
            MOST_ENTRIES,
            bodies,
        );
        kept.unwrap();
    };
    // It is written, and the oldest one deleted. What all the bodies take is four steps for each:
    // reading the request, or anything else of it, would be more.
    asks("one more", 500, 2, &|| one_more(usize::MAX));
    let taken = || -> i64 {
        history
            .database()
            .query_row(TAKEN, [], |row| row.get(0))
            .unwrap()
    };
    let all = usize::try_from(taken()).unwrap();
    // The oldest one that is left lets go of its body too.
    asks("one more, making room", 500, 3, &|| one_more(all - 300));
    assert!(taken() <= i64::try_from(all).unwrap() - 300);
    assert_eq!(history.list(None, usize::MAX).unwrap().len(), MOST_ENTRIES);
    assert_eq!(found(&history, "users/77777", None).len(), 1);

    // Nothing of what was sent or answered is read to look for something.
    let find: String = history
        .database()
        .query_row(
            &format!("explain query plan {FIND}"),
            rusqlite::params![i64::MAX, None::<String>],
            |row| row.get(3),
        )
        .unwrap();
    assert!(find.contains("USING COVERING INDEX sends_listed"), "{find}");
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
