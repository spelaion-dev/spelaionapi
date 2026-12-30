//! That nothing which may be secret gets to be written, however it is asked for, and that what is
//! written goes on being a JSON.

use std::collections::BTreeSet;
use std::sync::Arc;

use spelaion_files::secret_reading::SecretSources;

use super::*;
use crate::collections::{ExampleBody, ExampleContent, MOST_EXAMPLE, Row};
use crate::environments::{RequestOf, Step, Unsent};
use crate::history::Trace;
use crate::proxy::PersonsProxy;
use crate::random_texts::random_texts;
use crate::send::Draft;

/// A send that had `secret` in a header.
fn sent_with(secret: &str) -> Trace {
    let unsent = Unsent {
        draft: Draft {
            method: "GET".into(),
            address: "https://api.test/orders".into(),
            headers: vec![Row::new("X-Api-Key", secret)],
            ..Draft::default()
        },
        given: None,
        environment: None,
        request: RequestOf::New,
        proxy: PersonsProxy::directly(),
        trusted: None,
    };
    match unsent.prepare(&SecretSources::system()).unwrap() {
        Step::Ready(ready) => ready.into_trace(),
        other => panic!("{other:?}"),
    }
}

fn answered(status: u16, headers: &[(&str, &str)], body: &[u8]) -> SendState {
    let headers = headers.iter();
    let head = Head {
        status,
        reason: "it was hunter2".into(),
        version: HttpVersion::Http1_1,
        headers: headers
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
    };
    let length = body.len() as u64;
    let body = Body::of(body).unwrap();
    let answer = Answer::new(Arc::new(head), body, length, Timings::default());
    SendState::Done(Arc::new(answer))
}

const JSON: (&str, &str) = ("content-type", "application/json");
const XML: (&str, &str) = ("content-type", "application/xml");
const TEXT: (&str, &str) = ("content-type", "text/plain");

fn proposed(state: &SendState, choice: &Choice) -> Proposed {
    match propose(&sent_with("hunter2"), state, choice) {
        Ok(proposed) => proposed,
        Err(problem) => panic!("{problem}"),
    }
}

fn refused(state: &SendState) -> Option<NotProposed> {
    propose(&sent_with("hunter2"), state, &everything()).err()
}

fn text_in(proposed: &Proposed) -> &str {
    match &proposed.example().body {
        Some(
            ExampleBody::Json(ExampleContent::Text { text })
            | ExampleBody::Xml(ExampleContent::Text { text })
            | ExampleBody::Text(ExampleContent::Text { text }),
        ) => text,
        other => panic!("{other:?}"),
    }
}

fn written(kind: (&str, &str), body: &str, choice: &Choice) -> String {
    let state = answered(200, &[kind], body.as_bytes());
    text_in(&proposed(&state, choice)).to_owned()
}

fn also(texts: &[&str]) -> Choice {
    Choice {
        also: texts.iter().map(|text| (*text).to_owned()).collect(),
        ..Choice::default()
    }
}

/// All that there is to choose, chosen.
fn everything() -> Choice {
    Choice {
        headers: Some((0..100).collect()),
        shown: (0..100).collect(),
        also: Vec::new(),
    }
}

#[test]
fn only_what_the_body_is_goes_with_it_unless_the_person_says_so() {
    let state = answered(
        200,
        &[JSON, ("x-total-count", "2"), ("date", "Mon")],
        b"[1,2]",
    );
    let rows = |choice: &Choice| proposed(&state, choice).example().headers.clone();
    assert_eq!(
        rows(&Choice::default()),
        [Row::new("Content-Type", "application/json")]
    );
    let chosen = Choice {
        headers: Some(BTreeSet::from([1, 7])),
        ..Choice::default()
    };
    assert_eq!(rows(&chosen), [Row::new("X-Total-Count", "2")]);
}

#[test]
fn a_header_that_may_be_secret_never_goes_however_it_is_asked_for() {
    let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJlLXg";
    let link = format!("https://a.test/next?page={jwt}");
    let all = [
        JSON,
        ("set-cookie", "session=abcdefgh; Path=/"),
        ("Set-Cookie", "a=b"),
        ("authorization", "Bearer abcdefgh"),
        ("x-auth-token", "abcdefgh"),
        ("x-echo", "it was hunter2"),
        ("x-echo-64", "aHVudGVyMg=="),
        ("x-hunter2", "1"),
        // The same session, under a name that says nothing.
        ("x-from", "abcdefgh"),
        ("x-page", jwt),
        ("link", &link),
        ("location", "https://a.test/back?state=xyz"),
        ("x-plain", "ok"),
    ];
    let state = answered(200, &all, b"[]");
    let proposed = proposed(&state, &everything());
    let gone: Vec<&str> = proposed
        .headers
        .iter()
        .filter(|header| header.goes)
        .map(|header| header.name.as_str())
        .collect();
    assert_eq!(gone, ["Content-Type", "X-Plain"]);
    assert_eq!(proposed.example().headers.len(), 2);
    let told = format!("{:?}", proposed.headers);
    for secret in ["abcdefgh", "hunter2", "aHVudGVyMg", jwt, "xyz"] {
        assert!(!told.contains(secret), "{secret}: {told}");
    }
}

#[test]
fn what_was_sent_is_hidden_however_it_comes_back_and_never_shown() {
    let echoed = r#"{"key":"hunter2","in":"a hunter2 b","of64":"aHVudGVyMg==","list":["hunter2",1],
        "hunter2":true,"escaped":"\u0068unter2","twice":"{\"k\":\"hunter2\"}","url":"/?k=%68unter2"}"#;
    for choice in [Choice::default(), everything()] {
        let text = written(JSON, echoed, &choice);
        for form in ["unter2", "aHVudGVyMg"] {
            assert!(!text.contains(form), "{form}: {text}");
        }
        let read: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(read["key"], MARK);
        assert_eq!(read["in"], format!("a {MARK} b"));
        assert_eq!(read["list"], serde_json::json!([MARK, 1]));
        assert_eq!(read[MARK], true);
        assert_eq!(read["twice"], format!("{{\"k\":\"{MARK}\"}}"));
    }
}

#[test]
fn what_may_be_secret_is_hidden_until_the_person_says_that_it_is_none() {
    let body = r#"{"id":7,"token":"for-the-next-page","password":1234,"name":"Ana"}"#;
    let state = answered(200, &[JSON], body.as_bytes());
    let first = proposed(&state, &Choice::default());
    assert_eq!(
        text_in(&first),
        "{\n  \"id\": 7,\n  \"token\": \"•••\",\n  \"password\": \"•••\",\n  \"name\": \"Ana\"\n}\n"
    );
    let told: Vec<_> = first
        .hidden
        .iter()
        .map(|place| (place.name.as_str(), place.line, place.is_shown))
        .collect();
    assert_eq!(told, [("token", 3, false), ("password", 4, false)]);

    let one = Choice {
        shown: BTreeSet::from([0]),
        ..Choice::default()
    };
    let second = proposed(&state, &one);
    let text = text_in(&second);
    assert!(text.contains("\"token\": \"for-the-next-page\""), "{text}");
    assert!(text.contains("\"password\": \"•••\""), "{text}");
    // It keeps its number, to be hidden again.
    assert_eq!(second.hidden.len(), 2);
    assert!(second.hidden[0].is_shown && !second.hidden[1].is_shown);
}

#[test]
fn a_cookie_that_the_answer_gives_is_hidden_in_its_body() {
    let headers = [
        TEXT,
        ("set-cookie", "sid=\"abcdefgh\"; HttpOnly"),
        ("set-cookie", "lang=es"),
    ];
    let state = answered(200, &headers, b"welcome abcdefgh, es");
    let proposed = proposed(&state, &Choice::default());
    assert_eq!(text_in(&proposed), "welcome •••, es");
    assert_eq!(proposed.hidden[0].name, "sid");
}

#[test]
fn the_code_of_a_redirect_is_hidden_in_what_it_says() {
    let headers = [
        ("content-type", "text/html"),
        ("location", "https://app.test/back?anything=c0de4you"),
    ];
    let body = b"<a href=\"https://app.test/back?anything=c0de4you\">here</a>";
    let state = answered(302, &headers, body);
    let text = text_in(&proposed(&state, &everything())).to_owned();
    assert!(!text.contains("c0de4you"), "{text}");
}

#[test]
fn what_the_person_hides_is_hidden_everywhere() {
    let body = r#"{"name":"Ana Ruiz","ids":[12345678,1],"note":"for Ana, 12345678"}"#;
    let headers = [JSON, ("x-user", "Ana Ruiz")];
    let state = answered(200, &headers, body.as_bytes());
    let choice = Choice {
        headers: Some(BTreeSet::from([0, 1])),
        // An empty one is not everywhere.
        ..also(&["Ana", "12345678", ""])
    };
    let proposed = proposed(&state, &choice);
    let read: serde_json::Value = serde_json::from_str(text_in(&proposed)).unwrap();
    assert_eq!(
        read,
        serde_json::json!({ "name": "••• Ruiz", "ids": [MARK, 1], "note": "for •••, •••" })
    );
    assert_eq!(
        proposed.example().headers[1],
        Row::new("X-User", "••• Ruiz")
    );
}

/// A secret is a word that anything can be around, and is not there in another way.
#[test]
fn a_json_goes_on_being_one_whatever_is_hidden() {
    let values = [
        "\"hunter2\"",
        "\"a\\\"hunter2\\\\\"",
        "\"\\u00e9hunter2é\"",
        "12345",
        "-1.5e3",
        "true",
        "null",
        "{}",
        "[]",
        "\"\"",
        "\"token=abcd&x=1\"",
        "{\"password\": {\"a\": [1, \"b\"]}}",
        "{\"token\": 1, \"hunter2\": 2}",
    ];
    let commas = random_texts(&values, 1, 400).collect::<Vec<_>>();
    for some in commas.chunks(4) {
        let body = format!(
            "{{\"list\": [{}], \"secret\": {}}}",
            some.join(","),
            some[0]
        );
        let hides = [
            "a", "234", "\\", "\"", "é", "{", "1", ",", "\": ", "ull", "ist", "\n",
        ];
        for hidden in hides {
            let text = written(JSON, &body, &also(&[hidden]));
            let read = serde_json::from_str::<serde_json::Value>(&text);
            assert!(read.is_ok(), "{hidden:?} of {body}: {text}");
            assert!(!text.contains("hunter2"), "{text}");
        }
    }
}

#[test]
fn what_is_no_json_loses_its_secrets_too() {
    let none = Choice::default();
    assert_eq!(
        written(XML, "<a><password>abcd1234</password><b>1</b></a>", &none),
        "<a>\n  <password>•••</password>\n  <b>1</b>\n</a>\n"
    );
    // It says that it is a JSON, and is none: nobody knows where the secret ends in its line.
    let state = answered(200, &[JSON], b"{\"a\": 1,\n\"token\": \"abcd1234\", oops\n");
    let proposed = proposed(&state, &none);
    assert_eq!(text_in(&proposed), "{\"a\": 1,\n\"token\": •••\n");
    assert!(matches!(
        proposed.example().body,
        Some(ExampleBody::Text(_))
    ));
}

/// Hiding a key takes its lines with it: what comes after it is where it is read.
#[test]
fn a_place_is_told_by_the_line_that_is_written() {
    let body =
        "a\n-----BEGIN PRIVATE KEY-----\nMIIabcd\n-----END PRIVATE KEY-----\npassword=abcd1234\n";
    let state = answered(200, &[TEXT], body.as_bytes());
    let proposed = proposed(&state, &Choice::default());
    let text = text_in(&proposed);
    for place in &proposed.hidden {
        let line = usize::try_from(place.line).unwrap() - 1;
        assert!(text.lines().nth(line).unwrap().contains(MARK), "{text}");
    }
    assert_eq!(proposed.hidden.len(), 2, "{text}");
    assert!(!text.contains("MIIabcd") && !text.contains("abcd1234"));
}

#[test]
fn what_nobody_can_look_at_is_no_example() {
    let huge = vec![b'x'; usize::try_from(MOST_EXAMPLE).unwrap() + 1];
    // It fits as it came, and not once each number has its line.
    let grows = format!("[{}1]", "1,".repeat(100_000));
    let stream = {
        let SendState::Done(answer) = answered(200, &[TEXT], b"data: a\n\n") else {
            unreachable!();
        };
        let mut answer = (*answer).clone();
        answer.events = Some(crate::body::Events::new(crate::body::Kind::ServerSent));
        SendState::Done(Arc::new(answer))
    };
    for (state, problem) in [
        (answered(200, &[TEXT], &huge), NotProposed::TooLarge),
        (
            answered(200, &[JSON], grows.as_bytes()),
            NotProposed::TooLarge,
        ),
        (answered(200, &[TEXT], b"\xff\xfe"), NotProposed::NotText),
        (
            answered(200, &[TEXT], b"h\0u\0n\0t\0e\0r\x002\0"),
            NotProposed::NotText,
        ),
        (
            answered(200, &[TEXT, ("content-encoding", "zstd-x")], b"abc"),
            NotProposed::NotText,
        ),
        (stream, NotProposed::Stream),
        (SendState::Cancelled, NotProposed::NoAnswer),
        (SendState::Waiting, NotProposed::NoAnswer),
    ] {
        assert_eq!(refused(&state), Some(problem));
    }
    // With a key of three letters nobody knows which ones are it.
    let mut trace = sent_with("hunter2");
    trace.also_hides("key", "abc");
    let state = answered(200, &[TEXT], b"abc");
    let refused = propose(&trace, &state, &everything()).err();
    assert_eq!(refused, Some(NotProposed::MayHaveSecret));
}

#[test]
fn an_answer_with_no_body_is_an_example_too() {
    // Nobody knows what 299 is, and what the server says of it is not repeated.
    let unknown = proposed(&answered(299, &[], b""), &Choice::default());
    assert_eq!(unknown.name(), "299");
    let proposed = proposed(&answered(204, &[], b""), &Choice::default());
    assert_eq!(proposed.example().body, None);
    assert_eq!(proposed.example().status, 204);
    assert_eq!(proposed.name(), "204 No Content");
    let Ok(SendState::Done(seen)) = proposed.state() else {
        panic!("it is no answer");
    };
    assert_eq!((seen.head.status, &*seen.head.reason), (204, "No Content"));
}
