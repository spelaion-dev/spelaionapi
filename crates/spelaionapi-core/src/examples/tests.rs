//! That nothing which may be secret gets to be written, however it is asked for, and that what is
//! written goes on being a JSON.

use std::collections::BTreeSet;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use spelaion_files::secret_reading::SecretSources;
use url::form_urlencoded;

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

/// The value of a cookie has its signs written as in an address, and a body has them as they are.
#[test]
fn a_cookie_that_the_answer_gives_is_hidden_however_its_body_writes_it() {
    for (cookie, body, hidden) in [
        (
            "connect.sid=s%3AAbCdEfGh.c2lnbmVk; Path=/; HttpOnly",
            r#"{"id":"s:AbCdEfGh.c2lnbmVk","n":1}"#,
            r#"{"id":"•••","n":1}"#,
        ),
        // What is signed, alone.
        (
            "connect.sid=s%3AAbCdEfGh.c2lnbmVk",
            r#"{"id":"AbCdEfGh"}"#,
            r#"{"id":"•••"}"#,
        ),
        (
            "sid=q1w2%2Fr4%3D%3D",
            r#"{"ticket":"q1w2/r4=="}"#,
            r#"{"ticket":"•••=="}"#,
        ),
        (
            "sid=q1w2/r4==",
            r#"{"ticket":"q1w2%2Fr4%3D%3D"}"#,
            r#"{"ticket":"•••%3D%3D"}"#,
        ),
    ] {
        let state = answered(200, &[JSON, ("set-cookie", cookie)], body.as_bytes());
        let read = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
        let proposed = proposed(&state, &Choice::default());
        assert_eq!(read(text_in(&proposed)), read(hidden), "{cookie}");
    }
}

/// The cookie of a balancer ends in `.0000`, and one can have a JSON with what somebody likes: what
/// is in any other body by chance stays there, and nothing is called `•••`.
#[test]
fn a_word_or_a_number_of_a_cookie_hides_nothing_else() {
    let likes = "%7B%22name%22%3A%22Ana%20Ruiz%22%2C%22created_at%22%3A%222026-12-30T10%3A00%3A00.000Z\
                 %22%2C%22page%22%3A10000%2C%22key%22%3A%22q1W2e3R4t5%22%7D";
    let likes = format!("likes={likes}; Path=/");
    let plain = r#"{"to":"dark","id":10000,"at":"2026-12-30T10:00:00.000Z"}"#;
    for (cookie, kind, body, hidden) in [
        (
            "BIGipServerpool=1677787402.36895.0000; path=/",
            JSON,
            r#"{"id":10000,"at":"2026-12-30T10:00:00.0000Z","pool":36895,"to":"1677787402.36895.0000"}"#,
            r#"{"id":10000,"at":"2026-12-30T10:00:00.0000Z","pool":36895,"to":"•••"}"#,
        ),
        (
            &likes,
            JSON,
            r#"{"name":"Eva Ruiz","created_at":"2026-12-30T10:20:00.000Z","page":10000,"n":"q1W2e3R4t5"}"#,
            r#"{"name":"Eva Ruiz","created_at":"2026-12-30T10:20:00.000Z","page":10000,"n":"•••"}"#,
        ),
        // What is called as no secret is none, also in a cookie that is; and a time is no list.
        (
            r#"session={"theme":"dark","page":10000}"#,
            JSON,
            plain,
            plain,
        ),
        (
            "session=%7B%22theme%22%3A%22dark%22%2C%22page%22%3A10000%7D",
            JSON,
            plain,
            plain,
        ),
        (
            "session_ends=2026-11-20T10%3A00%3A00.000Z",
            JSON,
            plain,
            plain,
        ),
        // The whole of it is hidden, whatever it is, but not what a field is called.
        (
            "sort=name",
            JSON,
            r#"{"name":"name","full_name":["by name"]}"#,
            r#"{"name":"•••","full_name":["by •••"]}"#,
        ),
        (
            "sort=name",
            XML,
            "<name name=\"name\"><!-- name --><a>name</a></name>",
            "<name name=\"•••\"><!-- ••• --><a>•••</a></name>",
        ),
        // A session is one there too.
        (
            "sid=s%3AAbCdEfGh.c2lnbmVk",
            JSON,
            r#"{"s:AbCdEfGh.c2lnbmVk":1,"AbCdEfGh":{"n":2}}"#,
            r#"{"•••":{"n":2}}"#,
        ),
        // What is no text once undone is looked for as it is.
        (
            "sid=%FF|x8Kq2pLm9Z",
            JSON,
            r#"{"a":"x8Kq2pLm9Z"}"#,
            r#"{"a":"•••"}"#,
        ),
        // A real one beside a word and a number.
        (
            "user=ana|x8Kq2pLm9Z|1767088800|4929123412341234",
            JSON,
            r#"{"by":"ana","at":1767088800,"a":"x8Kq2pLm9Z","b":"4929123412341234"}"#,
            r#"{"by":"ana","at":1767088800,"a":"•••","b":"•••"}"#,
        ),
    ] {
        let state = answered(200, &[kind, ("set-cookie", cookie)], body.as_bytes());
        let proposed = proposed(&state, &Choice::default());
        let text = text_in(&proposed);
        if kind == JSON {
            let read = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
            assert_eq!(read(text), read(hidden), "{cookie}");
        } else {
            let lines: String = text.lines().map(str::trim).collect();
            assert_eq!(lines, hidden, "{cookie}");
        }
    }
}

/// What the cookie itself calls a secret is one, also when it is a word or a number as any other;
/// and so are three words together, which is how a password can be.
#[test]
fn a_word_or_a_number_that_a_cookie_calls_a_secret_is_hidden() {
    let as_json = r#"{"user":"ana","token":"482913","password":"sunshine"}"#;
    let in_address: String = form_urlencoded::byte_serialize(as_json.as_bytes()).collect();
    let in_base64 = STANDARD.encode(as_json);
    let both = r#"{"code":"482913","n":482913,"by":"sunshine","says":"ana: sunshine"}"#;
    let hidden = r#"{"code":"•••","n":"•••","by":"•••","says":"ana: •••"}"#;
    let code = r#"{"code":"482913","n":482913,"to":"ana"}"#;
    let no_code = r#"{"code":"•••","n":"•••","to":"ana"}"#;
    for (cookie, body, hidden) in [
        (format!("likes={in_address}; Path=/"), both, hidden),
        (format!("likes={in_base64}"), both, hidden),
        (
            "likes=user=ana&token=482913&password=sunshine".to_owned(),
            both,
            hidden,
        ),
        (
            r#"likes={"password":"sun\"shine"}"#.to_owned(),
            r#"{"by":"sun\"shine"}"#,
            r#"{"by":"•••"}"#,
        ),
        (
            "auth=ana|correct-horse-battery".to_owned(),
            r#"{"by":"correct-horse-battery","to":"ana"}"#,
            r#"{"by":"•••","to":"ana"}"#,
        ),
        // They have no name of their own, and the cookie has one of a secret.
        (
            "auth=ana|correctHorseBattery".to_owned(),
            r#"{"by":"correctHorseBattery","to":"ana"}"#,
            r#"{"by":"•••","to":"ana"}"#,
        ),
        ("token=ana|482913".to_owned(), code, no_code),
        ("token=ana%7C482913".to_owned(), code, no_code),
        ("token=ana:482913".to_owned(), code, no_code),
        ("token=12:482913".to_owned(), code, no_code),
        ("token=ana,482913".to_owned(), code, no_code),
        (r#"token=["ana","482913"]"#.to_owned(), code, no_code),
        (r#"likes={"token":"ana|482913"}"#.to_owned(), code, no_code),
        // They say nothing, whatever they are called.
        (
            r#"likes={"token":true,"password":null,"secret":"false"}"#.to_owned(),
            r#"{"a":true,"b":null,"c":false,"d":"true or null"}"#,
            r#"{"a":true,"b":null,"c":false,"d":"true or null"}"#,
        ),
    ] {
        let state = answered(200, &[JSON, ("set-cookie", &cookie)], body.as_bytes());
        let read = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
        let proposed = proposed(&state, &Choice::default());
        assert_eq!(read(text_in(&proposed)), read(hidden), "{cookie}");
    }
}

/// A server decides how many there are: each one is a step of a loop, and not a call inside
/// another one, which ends the app when they are too many.
#[test]
fn thousands_of_secrets_in_one_text_are_hidden() {
    let many = "token=x8Kq2pLm&".repeat(9_000);
    let cookie = format!("a={many}");
    let in_json = serde_json::json!({ "said": format!("it was {many}") }).to_string();
    for (kind, body) in [(TEXT, format!("it was {many} ok")), (JSON, in_json)] {
        for headers in [vec![kind], vec![kind, ("set-cookie", &cookie)]] {
            let state = answered(200, &headers, body.as_bytes());
            let first = proposed(&state, &Choice::default());
            assert!(!text_in(&first).contains("x8Kq2pLm"));
            // Also with each place shown, but for what is inside.
            let shown = first.hidden.iter().map(|place| place.number).collect();
            let choice = Choice {
                shown,
                ..Choice::default()
            };
            drop(proposed(&state, &choice));
        }
    }
}

/// A key that was written on Windows, in an answer that has it as it was sent.
#[test]
fn a_secret_of_many_lines_is_hidden_whatever_its_lines_end_with() {
    let secret = "first-line\r\nsecond-line\r\nlast-line";
    let mut trace = sent_with("hunter2");
    trace.also_hides("key", secret);
    let as_json = serde_json::json!({ "echo": secret }).to_string();
    for (kind, body) in [
        (TEXT, format!("it was\r\n{secret}\r\nok")),
        (TEXT, format!("it was\n{}\nok", secret.replace('\r', ""))),
        (JSON, as_json),
        (XML, format!("<a>\r\n<b>{secret}</b>\r\n</a>")),
    ] {
        let state = answered(200, &[kind], body.as_bytes());
        let proposed = propose(&trace, &state, &everything()).unwrap_or_else(|e| panic!("{e}"));
        let text = text_in(&proposed);
        assert!(!text.contains("-line"), "{body}: {text}");
        assert!(text.contains(MARK));
    }
}

/// The names and the values of what is secret in the texts below.
const SECRETS: [(&str, &str); 2] = [("token", "aaa1zz"), ("password", "bbb2yy")];

/// Whoever shows a place says that what its row names is no secret, and nothing of anything else.
/// Each row is shown, one after another, and gives `None` when the rules of the history already
/// leave something of it in sight.
fn shown_one_by_one(kind: (&str, &str), body: &str) -> Option<usize> {
    let state = answered(200, &[kind], body.as_bytes());
    let mut choice = Choice::default();
    let mut times = 0;
    loop {
        let now = proposed(&state, &choice);
        let text = text_in(&now);
        for (name, value) in SECRETS {
            if !text.contains(value) {
                continue;
            }
            if times == 0 {
                return None;
            }
            let mut shown = now.hidden.iter().filter(|place| place.is_shown);
            // In a line of a log it has what is before it too: `[CDATA[token`.
            let is_named = shown.any(|place| place.name.split(", ").any(|one| one.ends_with(name)));
            assert!(is_named, "{name} is in sight\n{body}\n{text}");
        }
        let numbers: BTreeSet<usize> = now.hidden.iter().map(|place| place.number).collect();
        assert_eq!(numbers.len(), now.hidden.len(), "{body}");
        let Some(next) = now.hidden.iter().find(|place| !place.is_shown) else {
            for (_, value) in SECRETS {
                assert!(text.contains(value), "nothing shows it\n{body}\n{text}");
            }
            return Some(times);
        };
        choice.shown.insert(next.number);
        times += 1;
    }
}

#[test]
fn to_show_a_place_shows_nothing_that_its_row_does_not_name() {
    let body = r#"{"payload":"{\"token\":\"aaa1zz\",\"password\":\"bbb2yy\"}"}"#;
    let state = answered(200, &[JSON], body.as_bytes());
    let rows = |choice: &Choice| -> Vec<(usize, String, bool)> {
        let hidden = proposed(&state, choice).hidden.into_iter();
        hidden
            .map(|place| (place.number, place.name, place.is_shown))
            .collect()
    };
    let row = |number, name: &str, is_shown| (number, name.to_owned(), is_shown);
    let first = Choice::default();
    assert_eq!(rows(&first), [row(0, "token, password", false)]);
    let shown = |numbers: &[usize]| Choice {
        shown: numbers.iter().copied().collect(),
        ..Choice::default()
    };
    let text = |choice: &Choice| {
        let text = text_in(&proposed(&state, choice)).to_owned();
        let read: serde_json::Value = serde_json::from_str(&text).unwrap();
        read["payload"].as_str().unwrap().to_owned()
    };
    assert_eq!(text(&first), MARK);
    let around = shown(&[0]);
    assert_eq!(text(&around), r#"{"token":"•••","password":"•••"}"#);
    let all = [
        row(0, "token, password", true),
        row(1, "token", false),
        row(2, "password", false),
    ];
    assert_eq!(rows(&around), all);
    let one = shown(&[0, 1]);
    assert_eq!(text(&one), r#"{"token":"aaa1zz","password":"•••"}"#);
    // What is around it is hidden again, and it is with it.
    let inside = shown(&[1, 2]);
    assert_eq!(text(&inside), MARK);
    assert_eq!(rows(&inside).len(), 1);
}

/// The same, whatever a text is inside of.
#[test]
fn a_secret_beside_another_one_is_never_shown_with_it() {
    let texts = [
        r#"{"token":"aaa1zz","password":"bbb2yy","n":1}"#,
        "https://a.test/x?token=aaa1zz&password=bbb2yy",
        "GET /x?n=1&token=aaa1zz&password=bbb2yy 200",
        "token: aaa1zz, password: bbb2yy",
        "<a><token>aaa1zz</token><password>bbb2yy</password></a>",
        "<a token='aaa1zz' password='bbb2yy'/>",
    ];
    let in_json = |text: &str| serde_json::json!({ "payload": text }).to_string();
    let in_list = |text: &str| serde_json::json!([1, text]).to_string();
    let in_address = |text: &str| {
        let written: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
        format!("https://b.test/?next={written}&n=1")
    };
    let in_marks = |text: &str| format!("<note><![CDATA[{text}]]></note>");
    let in_xml = |text: &str| {
        let text = text.replace('&', "&amp;").replace('<', "&lt;");
        format!("<note>{text}</note>")
    };
    let in_log = |text: &str| format!("12:00 it said {text}");
    let in_credential =
        |text: &str| serde_json::json!({ "x": format!("Bearer {text}") }).to_string();
    // The answer of a server that stopped before its end.
    let is_cut = |text: &str| in_json(text).trim_end_matches(['"', '}']).to_owned();
    let around: [&dyn Fn(&str) -> String; 8] = [
        &in_json,
        &in_list,
        &in_address,
        &in_marks,
        &in_xml,
        &in_log,
        &in_credential,
        &is_cut,
    ];
    let mut all: Vec<String> = texts.iter().map(|text| (*text).to_owned()).collect();
    let mut last = all.clone();
    let mut looked = 0;
    for _ in 0..2 {
        last = last
            .iter()
            .flat_map(|text| around.iter().map(move |around| around(text)))
            .collect();
        all.extend(last.iter().cloned());
    }
    for text in &all {
        let kind = match text.as_bytes()[0] {
            b'{' | b'[' => JSON,
            b'<' => XML,
            _ => TEXT,
        };
        looked += usize::from(shown_one_by_one(kind, text).is_some());
    }
    // The rest has one in sight from the start, as in the history: its rules do not look in a
    // parameter of an address with `%`, nor for the tags of an XML in a line of a log.
    assert!(looked * 2 > all.len(), "{looked} of {}", all.len());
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

/// How many places each text that the person hid was in.
fn places(proposed: &Proposed) -> Vec<usize> {
    proposed.also.iter().map(|one| one.places).collect()
}

/// A server writes a letter in many ways, and the person reads another one in the app.
#[test]
fn what_the_person_hides_is_found_however_the_server_writes_it() {
    let body = r#"{"name":"Jos\u00e9 Garc\u00eda","of":"Jos\u00e9 Garc\u00eda, S. A.",
        "link":"https:\/\/a.test\/jose","mail":"/?to=jose%40b.test","says":"\"hi\" twice"}"#;
    let headers = [JSON, ("x-of", "for jose%40b.test"), ("x-by", "jose@b.test")];
    let state = answered(200, &headers, body.as_bytes());
    let texts = [
        "José García",
        "https://a.test/jose",
        "jose@b.test",
        "\"hi\"",
        "Nobody",
    ];
    let choice = Choice {
        // The third one does not go: nothing of it is written.
        headers: Some(BTreeSet::from([0, 1])),
        ..also(&texts)
    };
    let hidden = proposed(&state, &choice);
    let read: serde_json::Value = serde_json::from_str(text_in(&hidden)).unwrap();
    assert_eq!(
        read,
        serde_json::json!({
            "name": MARK, "of": "•••, S. A.", "link": MARK, "mail": "/?to=•••", "says": "••• twice",
        })
    );
    assert_eq!(hidden.example().headers[1], Row::new("X-Of", "for •••"));
    // The last one is nowhere, and the person is told so.
    assert_eq!(places(&hidden), [2, 1, 2, 1, 0]);

    let body = "<a><b>P\u{e9}rez &amp; Sons</b><c>P&#233;rez &#x26; Sons</c></a>";
    let state = answered(200, &[XML], body.as_bytes());
    let hidden = proposed(&state, &also(&["Pérez & Sons", "é"]));
    assert_eq!(text_in(&hidden), "<a>\n  <b>•••</b>\n  <c>•••</c>\n</a>\n");
    assert_eq!(places(&hidden), [2, 2]);
}

/// An accent that is written apart is seen as the same letter.
#[test]
fn what_the_person_hides_is_found_with_its_accent_apart() {
    let body = "{\"apart\":\"Jose\u{301} G.\",\"whole\":\"Jos\u{e9} G.\",\"none\":\"Jose G.\"}";
    let state = answered(200, &[JSON], body.as_bytes());
    for asked in ["Jos\u{e9}", "Jose\u{301}"] {
        let hidden = proposed(&state, &also(&[asked]));
        let read: serde_json::Value = serde_json::from_str(text_in(&hidden)).unwrap();
        let left = serde_json::json!({ "apart": "••• G.", "whole": "••• G.", "none": "Jose G." });
        assert_eq!(read, left, "{asked:?}");
        assert_eq!(places(&hidden), [2], "{asked:?}");
    }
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
