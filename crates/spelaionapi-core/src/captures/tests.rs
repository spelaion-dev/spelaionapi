use super::*;
use crate::send::HttpVersion;

const LOGIN: &str = r#"{
  "token": "abc\"d\u00e9",
  "user": {"id": 12345678901234567890, "tags": ["a", "b"], "boss": null, "note": ""},
  "ok": true
}"#;

const ORDER: &str = r#"<order id="7"><total>12.50</total><line n="1"/><line n="2"/></order>"#;

fn head() -> Head {
    let headers = [
        ("content-type", "application/json"),
        ("location", "https://a.example/orders/77?new=1"),
        ("x-trace", "one"),
        ("x-trace", "two"),
        ("x-empty", ""),
        ("set-cookie", "sid=; Max-Age=0; Path=/"),
        ("set-cookie", "theme=dark"),
        ("set-cookie", " sid = s1=x; Path=/; HttpOnly"),
        ("set-cookie", "no cookie"),
    ];
    Head {
        status: 201,
        reason: "Created".into(),
        version: HttpVersion::Http1_1,
        headers: headers.map(|(n, v)| (n.into(), v.into())).into(),
    }
}

fn json(at: &str) -> Capture {
    Capture::new(CaptureFrom::Json { at: at.into() })
}

fn xml(at: &str) -> Capture {
    Capture::new(CaptureFrom::Xml { at: at.into() })
}

fn header(at: &str) -> Capture {
    Capture::new(CaptureFrom::Header { at: at.into() })
}

fn cookie(at: &str) -> Capture {
    Capture::new(CaptureFrom::Cookie { at: at.into() })
}

fn matching(capture: Capture, pattern: &str) -> Capture {
    let matches = Some(pattern.to_owned());
    Capture { matches, ..capture }
}

fn take(capture: &Capture, body: &str) -> Result<Taken, NotTaken> {
    let ready = ToTake::read(capture).unwrap_or_else(|problem| panic!("{capture:?}: {problem:?}"));
    let body = Body::of(body.as_bytes()).unwrap();
    ready.take(&head(), &body, &Stop::default())
}

/// The value, and how many there were to take.
fn taken(capture: &Capture, body: &str) -> (String, usize) {
    let taken = take(capture, body).unwrap_or_else(|why| panic!("{capture:?}: {why}"));
    (taken.value().to_owned(), taken.found)
}

fn not_taken(capture: &Capture, body: &str) -> NotTaken {
    match take(capture, body) {
        Ok(taken) => panic!("{capture:?} took {:?}", taken.value()),
        Err(why) => why,
    }
}

#[test]
fn each_place_of_an_answer_gives_its_value() {
    let whole = |from| Capture::new(from);
    for (capture, body, value, found) in [
        // A text without its quotes, and anything else as it came.
        (json("$.token"), LOGIN, "abc\"dé", 1),
        (json("$.user.id"), LOGIN, "12345678901234567890", 1),
        (json("$.ok"), LOGIN, "true", 1),
        (json("$.user.tags"), LOGIN, r#"["a", "b"]"#, 1),
        (json("$.user.note"), LOGIN, "", 1),
        (json("$"), "\"only\"", "only", 1),
        // The first of several, and it says how many.
        (json("$.user.tags[*]"), LOGIN, "a", 2),
        (xml("/order/@id"), ORDER, "7", 1),
        (xml("/order/total"), ORDER, "12.50", 1),
        (xml("//line/@n"), ORDER, "1", 2),
        (xml("count(//line)"), ORDER, "2", 1),
        (
            header("Location"),
            "",
            "https://a.example/orders/77?new=1",
            1,
        ),
        (header("X-TRACE"), "", "one", 2),
        (header("x-empty"), "", "", 1),
        // Of a cookie that is set twice, what a client is left with.
        (cookie("sid"), "", "s1=x", 1),
        (cookie("theme"), "", "dark", 1),
        (whole(CaptureFrom::Status), "", "201", 1),
        (whole(CaptureFrom::Body), "a\nb", "a\nb", 1),
        (whole(CaptureFrom::Body), "", "", 1),
    ] {
        assert_eq!(
            taken(&capture, body),
            (value.to_owned(), found),
            "{capture:?}"
        );
    }
}

#[test]
fn a_regular_expression_takes_a_part() {
    let body = || Capture::new(CaptureFrom::Body);
    let page = "<input name=\"csrf\" value=\"t0k\">\n<input value=\"other\">";
    for (capture, value) in [
        (matching(header("location"), "/orders/([0-9]+)"), "77"),
        // With no group, all that it finds.
        (matching(header("location"), "[0-9]+"), "77"),
        // The first group that found something.
        (
            matching(header("location"), "/users/(.+)|/orders/(..)"),
            "77",
        ),
        (matching(header("location"), "orders()"), ""),
        (matching(body(), "name=\"csrf\" value=\"([^\"]*)\""), "t0k"),
        (matching(json("$.token"), "^..."), "abc"),
        (matching(Capture::new(CaptureFrom::Status), "^."), "2"),
    ] {
        let body = if capture.from == CaptureFrom::Body {
            page
        } else {
            LOGIN
        };
        assert_eq!(taken(&capture, body), (value.to_owned(), 1), "{capture:?}");
    }
    let nothing = matching(header("location"), "/users/([0-9]+)");
    assert_eq!(not_taken(&nothing, ""), NotTaken::NoMatch);
    // It is looked for in the first value, not in the one that would do.
    assert_eq!(
        not_taken(&matching(header("x-trace"), "two"), ""),
        NotTaken::NoMatch
    );
}

#[test]
fn what_is_not_there_says_so() {
    for (capture, body, why) in [
        (json("$.toke"), LOGIN, NotTaken::NotThere),
        (json("$.user.tags[2]"), LOGIN, NotTaken::NotThere),
        (xml("/order/@total"), ORDER, NotTaken::NotThere),
        (header("X-Token"), "", NotTaken::NotThere),
        (cookie("SID"), "", NotTaken::NotThere),
        // An answer that says that there is none.
        (json("$.user.boss"), LOGIN, NotTaken::Null),
        (matching(json("$.user.boss"), "null"), LOGIN, NotTaken::Null),
        // Another kind of body.
        (json("$.token"), "", NotTaken::NotJson),
        (json("$.token"), ORDER, NotTaken::NotJson),
        (json("$.token"), "{\"token\": \"abc", NotTaken::NotJson),
        (xml("/order"), LOGIN, NotTaken::NotXml),
        (
            xml("/a:order"),
            ORDER,
            NotTaken::NoPrefix { name: "a".into() },
        ),
    ] {
        assert_eq!(not_taken(&capture, body), why, "{capture:?}");
    }
    // The text `null` is a text.
    assert_eq!(taken(&json("$"), "\"null\"").0, "null");
}

#[test]
fn a_value_has_a_limit_and_is_never_cut() {
    let whole = Capture::new(CaptureFrom::Body);
    let most = "é".repeat(LONGEST_VALUE / 2);
    assert_eq!(taken(&whole, &most).0, most);
    let more = format!("{most}.");
    assert_eq!(not_taken(&whole, &more), NotTaken::ValueTooLong);
    let in_json = format!("{{\"a\": \"{more}\"}}");
    assert_eq!(not_taken(&json("$.a"), &in_json), NotTaken::ValueTooLong);
    // A part of something longer is taken.
    assert_eq!(taken(&matching(whole.clone(), "[.]$"), &more).0, ".");
    let long = "a".repeat(LONGEST_SEARCHED + 1);
    assert_eq!(
        not_taken(&matching(whole.clone(), "^a"), &long),
        NotTaken::BodyTooLong
    );
    assert_eq!(not_taken(&whole, &long), NotTaken::ValueTooLong);
}

#[test]
fn it_can_be_stopped() {
    let stop = Stop::default();
    stop.stop();
    let ready = ToTake::read(&json("$.token")).unwrap();
    let body = Body::of(LOGIN.as_bytes()).unwrap();
    assert_eq!(
        ready.take(&head(), &body, &stop).unwrap_err(),
        NotTaken::Stopped
    );
}

/// A team writes the expression and a server the text. One that went back on what it read would
/// not end with any of these.
#[test]
fn no_regular_expression_hangs() {
    let text = "aabab".repeat(4000) + "cc";
    for pattern in [
        "([ab]*)*c[ab]",
        "(a|b|ab)*c[ab]",
        "([ab]+)+a[ab]{50}c[ab]",
        "(.*)(.*)(.*)(.*)c[ab]",
    ] {
        let capture = matching(Capture::new(CaptureFrom::Body), pattern);
        assert_eq!(not_taken(&capture, &text), NotTaken::NoMatch, "{pattern}");
    }
}

/// What people write fits, and what would take all the memory does not.
#[test]
fn a_regular_expression_has_a_size() {
    let read = |pattern: &str| ToTake::read(&matching(Capture::new(CaptureFrom::Body), pattern));
    for pattern in ["[\\w-]{36}", "\\d{6}", "(?i)csrf[^>]*value=\"([^\"]+)"] {
        assert!(read(pattern).is_ok(), "{pattern}");
    }
    let long = "a".repeat(2001);
    for pattern in ["\\w{100}", "(((a{100}){100}){100}){100}", long.as_str()] {
        let problem = Some(("matches", RequestProblem::NotPattern));
        assert_eq!(read(pattern).err(), problem, "{pattern}");
    }
}

#[test]
fn nothing_shows_a_value_unless_it_is_asked_for() {
    let taken = take(&json("$.token"), LOGIN).unwrap();
    assert!(!format!("{taken:?}").contains("abc"), "{taken:?}");
    for capture in [json("$.user.boss"), json("$.toke"), xml("/order")] {
        let why = not_taken(&capture, LOGIN);
        assert!(!format!("{why} {why:?}").contains("abc"), "{why:?}");
    }
}
