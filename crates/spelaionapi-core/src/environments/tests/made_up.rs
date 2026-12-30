//! What is made up when a request is sent: that what goes is what was looked at, and what tries
//! to get around what it cannot be in (ADR-008).

use super::*;
use crate::collections::Auth;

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
