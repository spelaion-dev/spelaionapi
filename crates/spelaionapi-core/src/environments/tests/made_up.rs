//! What is made up when a request is sent: that what goes is what was looked at, and what tries
//! to get around what it cannot be in (ADR-008).

use super::*;
use crate::collections::{Auth, GraphQl, GraphQlDocument};

fn not_made_up(name: &str) -> NotSent {
    NotSent::Draft(DraftProblem::NotMadeUp { name: name.into() })
}

fn not_here(name: &str) -> NotSent {
    NotSent::Draft(DraftProblem::MadeUpHere { name: name.into() })
}

fn json(text: &str) -> Draft {
    Draft {
        method: "POST".into(),
        body: Some(Body::Json(Content::Text {
            text: text.into(),
            variables: true,
        })),
        ..get("https://a.test")
    }
}

fn graphql(query: &str, given: &str) -> Draft {
    Draft {
        method: "POST".into(),
        body: Some(Body::Graphql(GraphQl {
            document: GraphQlDocument::Query {
                query: query.into(),
            },
            query_variables: Some(given.into()),
            operation: None,
            variables: true,
        })),
        ..get("https://a.test")
    }
}

#[test]
fn one_with_a_label_is_the_same_in_all_that_is_sent() {
    let person = Person::with("[variables]\nenv = \"{{$guid}}\"");
    let mut draft = json("{\"id\": \"{{$guid.order}}\", \"other\": \"{{$guid}}\"}");
    draft.address = "https://a.test/{{$guid.order}}/{id}?of={{$guid.order}}".into();
    draft.path = [("id".to_owned(), "{{$guid.order}}".to_owned())].into();
    draft.headers = vec![
        Row::new("Idempotency-Key", "{{$guid.order}}"),
        // What a variable is worth is not read again.
        Row::new("X-Env", "{{env}}"),
    ];
    draft.auth = Some(Auth::Basic {
        username: "{{$guid.order}}".into(),
        password: "{{$guid.order}}".into(),
    });
    let folder = "base_url = \"https://a.test\"\n\
        headers = [{ name = \"X-Folder\", value = \"{{$guid.order}}\" }]";
    person.write("personal/apis/c/_folder.toml", folder);
    let files = CollectionsFolder::new(&person.personal(), spelaion_files::FileOf::Person);
    let mut unsent = person.unsent(draft);
    unsent.given = Some(files.given_in("c").unwrap());
    let send = || ready(unsent.clone().prepare(&person.sources()).unwrap());
    let sent = send();
    let id = header(&sent, "idempotency-key").unwrap();
    assert_eq!(id.len(), 36);
    assert_eq!(header(&sent, "x-folder").as_deref(), Some(&*id));
    assert_eq!(target(&sent), format!("https://a.test/{id}/{id}?of={id}"));
    assert_eq!(header(&sent, "x-env").as_deref(), Some("{{$guid}}"));
    let body = sent.outgoing().body_text();
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["id"], *id);
    let other = body["other"].as_str().unwrap();
    assert!(other.len() == 36 && other != id);
    // Another send makes up another.
    assert_ne!(header(&send(), "idempotency-key"), Some(id));
}

#[test]
fn it_is_written_as_its_place_asks() {
    let person = Person::with("");
    // A space, in an address; and a line, in a string of a JSON.
    let sent = person.sent(get(
        "https://a.test/{{$randomFullName}}?q={{$randomFullName}}",
    ));
    assert_eq!(target(&sent).matches("%20").count(), 2);
    let text = "{\"text\": \"{{$randomLoremParagraphs}}\", \"n\": {{$randomInt:1:5}}}";
    let body = person.sent(json(text)).outgoing().body_text();
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["text"].as_str().unwrap().lines().count(), 3);
    assert!((1..=5).contains(&body["n"].as_i64().unwrap()));
    // What is not read for variables is sent as it is written.
    let mut draft = json("");
    let text = "{{$guid}} {{$nothing}}".to_owned();
    draft.body = Some(Body::Text(Content::Text {
        text: text.clone(),
        variables: false,
    }));
    assert_eq!(person.sent(draft).outgoing().body_text(), text);
}

#[test]
fn what_cannot_be_made_up_stops_the_send_and_is_named() {
    let person = Person::with("[variables]\ntoken = { secret = \"cmd:pass\" }");
    for name in ["$nothing", "$guid:3", "$date:+2y", "$randomInt:6:1"] {
        let written = format!("{{{{{name}}}}}");
        for draft in [
            get(&format!("https://a.test/{written}")),
            get(&format!("https://a.test/?a={written}")),
            with_header("https://a.test", "X-A", &format!("{{{{token}}}}{written}")),
            json(&format!("[\"{written}\"]")),
        ] {
            assert_eq!(person.refused(draft.clone()), not_made_up(name));
            // Nor in no environment.
            let mut unsent = person.unsent(draft);
            unsent.environment = None;
            let told = unsent.prepare(&person.sources()).map(|_| ());
            let is_named = [Err(not_made_up(name)), Err(variable("token"))].contains(&told);
            assert!(is_named, "{told:?}");
        }
    }
    assert!(
        person.programs.0.lock().unwrap().is_empty(),
        "no secret was read"
    );
    // A row that is turned off is not sent, whatever it has.
    let mut draft = with_header("https://a.test", "X-A", "{{$nothing}}");
    draft.headers[0].enabled = false;
    person.sent(draft);
}

#[test]
fn where_a_request_goes_is_never_made_up() {
    let person = Person::with("[variables]\nhttps = \"https:\"\nbase = \"https://a.test\"");
    for (address, name) in [
        ("https://{{$randomDomainName}}/", "$randomDomainName"),
        ("https://{{$guid}}.a.test/", "$guid"),
        ("https://a.test:{{$randomInt}}/", "$randomInt"),
        ("https://a.test{{$guid}}", "$guid"),
        ("{{$randomUrl}}/a", "$randomUrl"),
        ("{{$randomProtocol}}://a.test/", "$randomProtocol"),
        ("{{base}}{{$guid}}/a", "$guid"),
        ("{{https}}{{$guid}}/a", "$guid"),
        ("https://{{$guid}}@a.test/", "$guid"),
        (r"https://{{$randomDomainName}}\a", "$randomDomainName"),
    ] {
        assert_eq!(person.refused(get(address)), not_here(name), "{address}");
    }
    // What is written as a path, and whoever reads the address takes for the server.
    for address in [
        "https:/{{$randomDomainName}}/a",
        r"https:\\{{$randomDomainName}}\a",
        "{{https}}//{{$randomDomainName}}/a",
        r"{{https}}/\{{$randomDomainName}}/a",
    ] {
        let told = person.refused(get(address));
        assert!(matches!(told, NotSent::Draft(_)), "{address}: {told}");
    }
    // The same, from a folder.
    let try_with = |base: &str, address: &str| {
        let text = format!(
            "base_url = \"{base}\"\nauth = {{ type = \"bearer\", token = \"{{{{base}}}}\" }}"
        );
        person.write("personal/apis/c/_folder.toml", &text);
        let files = CollectionsFolder::new(&person.personal(), spelaion_files::FileOf::Person);
        let mut unsent = person.unsent(get(address));
        unsent.given = Some(files.given_in("c").ok()?);
        Some(unsent.prepare(&person.sources()).map(ready))
    };
    for base in [
        "https://{{$randomDomainName}}",
        "https://a.test{{$guid}}/v1",
    ] {
        assert!(!matches!(try_with(base, "/x"), Some(Ok(_))), "{base}");
    }
    // In the path of a `base_url` it can be, and what the folder gives is for its server still.
    let base = "https://a.test/{{$randomInt:7:7}}";
    let sent = try_with(base, "/{{$randomInt:8:8}}").unwrap().unwrap();
    assert_eq!(target(&sent), "https://a.test/7/8");
    assert!(try_with(base, "https://a.test/x").unwrap().is_ok());
    let told = try_with(base, "https://b.test/x").unwrap().unwrap_err();
    let is_elsewhere = matches!(
        told,
        NotSent::Draft(DraftProblem::CredentialElsewhere { .. })
    );
    assert!(is_elsewhere, "{told}");
}

#[test]
fn neither_a_file_nor_a_name_nor_a_method_is_made_up() {
    let person = Person::with("");
    let file = "{{$randomFileName}}".to_owned();
    let mut draft = json("");
    draft.body = Some(Body::File { file: file.clone() });
    assert_eq!(person.refused(draft.clone()), not_here("$randomFileName"));
    draft.body = Some(Body::Multipart {
        parts: vec![Part {
            name: "a".into(),
            value: None,
            file: Some(file),
            content_type: None,
            enabled: true,
            description: None,
        }],
    });
    assert_eq!(person.refused(draft), not_here("$randomFileName"));
    person.refused(with_header("https://a.test", "{{$guid}}", "a"));
    let mut draft = get("https://a.test");
    draft.method = "{{$randomVerb}}".into();
    person.refused(draft);
}

#[test]
fn a_graphql_query_and_its_variables_have_what_is_made_up() {
    let person = Person::with("");
    let query = "query($id: ID!, $n: Int) { a(id: $id, n: $n, of: \"{{$guid.a}}\") }";
    let given = "{\"id\": \"{{$guid.a}}\", \"n\": {{$randomInt:7:7}}, \
        \"text\": \"{{$randomLoremParagraphs}}\"}";
    let body = person.sent(graphql(query, given)).outgoing().body_text();
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    let id = body["variables"]["id"].as_str().unwrap();
    assert_eq!(id.len(), 36);
    assert_eq!(body["query"], query.replace("{{$guid.a}}", id));
    assert_eq!(body["variables"]["n"], 7);
    let text = body["variables"]["text"].as_str().unwrap();
    assert_eq!(text.lines().count(), 3);

    for (query, given) in [
        ("{ a(b: {{$nothing}}) }", "{}"),
        ("{ a }", "{\"b\": {{$nothing}}}"),
    ] {
        assert_eq!(
            person.refused(graphql(query, given)),
            not_made_up("$nothing")
        );
    }
}

#[test]
fn a_mutation_with_something_made_up_is_asked_about() {
    let person = Person::with(GUARDED);
    for query in [
        "mutation { a(id: \"{{$guid}}\") }",
        "query A { a(id: {{$randomInt}}) } mutation B { b }",
        "{ a(id: {{$randomInt}}) } # {{$randomFullName}}\nmutation B { b }",
    ] {
        for method in ["GET", "POST"] {
            let mut draft = graphql(query, "{}");
            draft.method = method.into();
            if let Some(Body::Graphql(says)) = &mut draft.body {
                says.operation = query.contains(" B ").then(|| "B".to_owned());
            }
            assert_eq!(person.asks(draft), Some(Why::Mutation), "{method} {query}");
        }
    }
}

#[test]
fn a_guarded_environment_looks_at_what_is_made_up() {
    let person = Person::with(GUARDED);
    // `X-HTTP-Method-Override` with something at random says another method.
    let draft = with_header(
        "https://a.test",
        "X-HTTP-Method-Override",
        "{{$randomAbbreviation}}",
    );
    assert_eq!(person.asks(draft), Some(Why::AnotherMethod));
    // What it asks about is what goes: the question has it already.
    let mut draft = json("{\"id\": \"{{$guid}}\"}");
    draft.address = "https://a.test/{{$guid.a}}".into();
    let Step::Ask(question) = person.prepare(draft).unwrap() else {
        panic!("it did not ask");
    };
    assert!(!format!("{question:?}").contains("{{"));
}

/// Some of them have a `#`, a `/` or a space.
#[test]
fn what_is_made_up_adds_nothing_to_an_address() {
    let person = Person::with("");
    person.write(
        "personal/apis/c/_folder.toml",
        "base_url = \"https://a.test/{{$randomHexColor}}\"",
    );
    let files = CollectionsFolder::new(&person.personal(), spelaion_files::FileOf::Person);
    let made = "{{$randomHexColor}}/{{$randomFilePath}}/{one}";
    let query = "?a={{$randomHexColor}}&b={{$randomFilePath}}&c={{$randomImageUrl}}&d=1";
    for (address, in_a_folder) in [("https://a.test/x/", false), ("/", true)] {
        let mut draft = get(&format!("{address}{made}{query}"));
        draft.path = [("one".to_owned(), "{{$randomFilePath}}".to_owned())].into();
        let mut unsent = person.unsent(draft);
        unsent.given = in_a_folder.then(|| files.given_in("c").unwrap());
        let sent = target(&ready(unsent.prepare(&person.sources()).unwrap()));
        let sent = url::Url::parse(&sent).unwrap();
        assert_eq!(sent.path_segments().unwrap().count(), 4, "{sent}");
        assert_eq!(sent.fragment(), None, "{sent}");
        let names: Vec<String> = sent.query_pairs().map(|(name, _)| name.into()).collect();
        assert_eq!(names, ["a", "b", "c", "d"], "{sent}");
        assert!(
            sent.query_pairs().any(|(_, value)| value.starts_with('#')),
            "{sent}"
        );
    }
}

/// `$randomInt:7:7` is always the same, so that what is sent can be told.
#[test]
fn it_is_made_up_wherever_a_variable_can_be() {
    const SEVEN: &str = "{{$randomInt:7:7}}";
    let person = Person::with("");
    let sent = |body: Body| {
        let mut draft = json("");
        draft.body = Some(body);
        person.sent(draft).outgoing().body_text()
    };
    let typed = |text: &str| Content::Text {
        text: text.into(),
        variables: true,
    };
    assert_eq!(
        sent(Body::Xml(typed(&format!("<a>{SEVEN}</a>")))),
        "<a>7</a>"
    );
    assert_eq!(sent(Body::Text(typed(SEVEN))), "7");
    let off = |mut row: Row| {
        row.enabled = false;
        row
    };
    let fields = vec![Row::new("a", SEVEN), off(Row::new("b", "{{$nothing}}"))];
    assert_eq!(sent(Body::Form { fields }), "a=7");
    let part = |enabled: bool, value: &str| Part {
        name: "a".into(),
        value: Some(value.into()),
        file: None,
        content_type: Some(format!("text/plain; v={value}")),
        enabled,
        description: None,
    };
    let parts = vec![part(true, SEVEN), part(false, "{{$nothing}}")];
    let body = sent(Body::Multipart { parts });
    assert!(body.contains("text/plain; v=7\r\n\r\n7\r\n"), "{body}");
    assert!(!body.contains("nothing"), "{body}");

    // Who sends, of the request and of its folder.
    let files = CollectionsFolder::new(&person.personal(), spelaion_files::FileOf::Person);
    let of_seven = |given: &str| given.replace("SEVEN", &format!("a{SEVEN}"));
    for (name, auth, folder, expected) in [
        (
            "authorization",
            Auth::Bearer {
                token: of_seven("SEVEN"),
            },
            "type = \"bearer\"\ntoken = \"SEVEN\"",
            "Bearer a7",
        ),
        (
            "x-key",
            Auth::ApiKey {
                name: "X-Key".into(),
                value: of_seven("SEVEN"),
                place: crate::collections::ApiKeyPlace::Header,
            },
            "type = \"api_key\"\nname = \"X-Key\"\nvalue = \"SEVEN\"\nin = \"header\"",
            "a7",
        ),
    ] {
        let mut own = get("https://a.test");
        own.auth = Some(auth);
        assert_eq!(header(&person.sent(own), name).as_deref(), Some(expected));
        let text = format!(
            "base_url = \"https://a.test\"\n[auth]\n{}",
            of_seven(folder)
        );
        person.write("personal/apis/c/_folder.toml", &text);
        let Ok(given) = files.given_in("c") else {
            // A file has no credential but in a variable (ADR-002).
            continue;
        };
        let mut unsent = person.unsent(get("/x"));
        unsent.given = Some(given);
        let sent = ready(unsent.prepare(&person.sources()).unwrap());
        assert_eq!(header(&sent, name).as_deref(), Some(expected));
    }
}

#[test]
fn what_is_too_much_for_a_send_is_not_made_up() {
    let person = Person::with("");
    let many = |times: usize| {
        json(&format!(
            "[\"{}\"]",
            "{{$randomString:10000}}".repeat(times)
        ))
    };
    person.sent(many(20));
    let told = person.refused(many(201));
    assert_eq!(told, NotSent::Draft(DraftProblem::TooMuchMadeUp));
    let told = person
        .unsent(many(201))
        .preview(&crate::send::Client::new(), &person.sources());
    assert_eq!(
        told.unwrap_err(),
        NotSent::Draft(DraftProblem::TooMuchMadeUp)
    );
    // Nor in one that is signed, in what is sent and in what it is signed with.
    let signed = |region: &str| Auth::Aws {
        access_key: "AKID".into(),
        secret_key: "secret".into(),
        session_token: None,
        region: region.into(),
        service: "s3".into(),
    };
    let long = "{{$randomString:10000}}".repeat(201);
    for (mut draft, region) in [(many(201), "eu-west-1"), (many(1), &*long)] {
        draft.auth = Some(signed(region));
        let too_much = NotSent::Draft(DraftProblem::TooMuchMadeUp);
        assert_eq!(person.refused(draft.clone()), too_much);
        let seen = person.unsent(draft);
        let seen = seen.preview(&crate::send::Client::new(), &person.sources());
        assert_eq!(seen.unwrap_err(), too_much);
    }
    // The same one, written many times, is as much.
    let one = json(&"{{$randomString.a:10000}}".repeat(201));
    assert_eq!(
        person.refused(one),
        NotSent::Draft(DraftProblem::TooMuchMadeUp)
    );
}

/// A request that is opened from the history says again what was sent.
#[test]
fn the_history_keeps_what_was_sent_and_not_another() {
    let person = Person::with("[variables]\nbase = \"https://a.test\"");
    let mut draft = json("[\"{{$guid}}\", \"{{$randomString:40}}\"]");
    draft.address = "{{base}}/{{$guid}}".into();
    draft.headers = vec![
        Row::new("X-Id", "{{$guid}}"),
        Row::new("X-Off", "{{$guid}}"),
    ];
    draft.headers[1].enabled = false;
    let sent = person.sent(draft);
    let address = target(&sent);
    let id = header(&sent, "x-id");
    let body = sent.outgoing().body_text();
    let kept = sent.into_trace();
    assert_eq!(
        kept.address().replace("{{base}}", "https://a.test"),
        address
    );
    assert_eq!(kept.request.headers[0].value, id);
    // It was not sent, and stays as it is written.
    assert_eq!(kept.request.headers[1].value.as_deref(), Some("{{$guid}}"));
    let Some(Body::Json(Content::Text { text, .. })) = &kept.request.body else {
        panic!("it had one");
    };
    assert_eq!(*text, body);
}
