use std::collections::BTreeSet;

use super::*;
use crate::collections::{Auth, Content, Request};
use crate::importing::tests::sent::{Disk, read as of_a_file, requests, whats};
use crate::postman::SecretsGo;

fn import(name: &str) -> Import {
    of_a_file(name).import(&BTreeSet::new())
}

fn named<'a>(found: &'a [(String, Request)], name: &str) -> &'a Request {
    let one = found.iter().find(|(own, _)| own == name);
    &one.unwrap_or_else(|| panic!("{name} is not in {:?}", names(found)))
        .1
}

fn names(found: &[(String, Request)]) -> Vec<&str> {
    found.iter().map(|(name, _)| name.as_str()).collect()
}

fn text(says: &Request) -> &str {
    match &says.body {
        Some(Body::Json(Content::Text { text, .. }) | Body::Text(Content::Text { text, .. })) => {
            text
        }
        other => panic!("{other:?}"),
    }
}

fn asserts_no_secret(import: &Import, secrets: &[&str]) {
    let files = Disk::with(
        import,
        SecretsGo::Nowhere,
        &crate::importing::tests::sent::NoKeychain,
    )
    .files();
    for (path, says) in files {
        for secret in secrets {
            assert!(!says.contains(secret), "{secret} is in {path}:\n{says}");
        }
    }
}

/// What an editor makes up, that is a variable with no value here.
fn dynamic(import: &Import) -> Vec<&str> {
    let one = |what: &&What| match what {
        What::Dynamic { from, .. } => Some(from.clone()),
        _ => None,
    };
    let told = whats(import).iter().filter_map(one).count();
    let names = import.no_value.iter().map(String::as_str);
    let names: Vec<&str> = names.filter(|name| name.starts_with("dynamic.")).collect();
    assert_eq!(told, names.len(), "{names:?}");
    names
}

#[test]
fn a_file_of_vs_code_arrives() {
    let import = import("vscode.http");
    let found = requests(&import);
    assert_eq!(
        names(&found),
        [
            "orders",
            "A new one",
            "/health",
            "Log in",
            "A document",
            "A receipt",
            "From a file",
            "From a shell"
        ]
    );
    let orders = named(&found, "orders");
    assert_eq!(
        (orders.method.as_str(), orders.url.as_str()),
        ("GET", "/orders")
    );
    let query: Vec<_> = orders
        .query
        .iter()
        .map(|row| (row.name.as_str(), row.value.as_deref()))
        .collect();
    assert_eq!(query, [("status", Some("open")), ("page", Some("2"))]);
    assert_eq!(
        import.collections[0].says.base_url.as_deref(),
        Some("{{base}}")
    );

    let new = named(&found, "A new one");
    assert_eq!(new.options.follow_redirects, Some(false));
    assert!(
        text(new).contains("\"customer\": \"{{customer}}\""),
        "{}",
        text(new)
    );
    let login = named(&found, "Log in");
    let Some(Auth::Basic { username, password }) = &login.auth else {
        panic!("{:?}", login.auth);
    };
    assert_eq!(
        (username.as_str(), password.as_str()),
        ("ana", "{{password}}")
    );
    let Some(Body::Form { fields }) = &login.body else {
        panic!("{:?}", login.body);
    };
    assert_eq!(fields.len(), 2);
    let document = text(named(&found, "A document"));
    let says: Value = serde_json::from_str(document).unwrap();
    assert_eq!(says["variables"]["id"], 42);
    let receipt = named(&found, "A receipt");
    let Some(Body::Multipart { parts }) = &receipt.body else {
        panic!("{:?}", receipt.body);
    };
    assert_eq!(parts[1].file.as_deref(), Some("scan.png"));
    // By its name alone: it would be a key of the person's.
    let from_a_file = named(&found, "From a file");
    assert_eq!(
        from_a_file.body,
        Some(Body::File {
            file: "id_rsa".into()
        })
    );
    let from_a_shell = named(&found, "From a shell");
    assert_eq!(
        (from_a_shell.method.as_str(), from_a_shell.url.as_str()),
        ("DELETE", "/orders/42")
    );

    let whats = whats(&import);
    assert!(
        whats.contains(&&What::Setting("@prompt".into())),
        "{whats:?}"
    );
    assert!(import.no_value.contains(&"customer".to_owned()));
    // It is made up when it is sent, and has no value to ask for.
    let of_each = &named(&found, "A new one").headers;
    let of_each = of_each.iter().find(|row| row.name == "X-Request-Id");
    assert_eq!(
        of_each.and_then(|row| row.value.as_deref()),
        Some("{{$guid}}")
    );
    assert_eq!(dynamic(&import), Vec::<&str>::new());
    let secrets = [
        "vscode-token-81",
        "vscode-pass-82",
        "vscode-form-83",
        "vscode-key-84",
    ];
    asserts_no_secret(&import, &secrets);
    assert!(import.has_secrets_to_keep());
}

#[test]
fn a_file_of_jetbrains_arrives() {
    let import = import("jetbrains.http");
    let found = requests(&import);
    assert_eq!(names(&found), ["Search", "Create", "/graphql", "Digest"]);
    let search = named(&found, "Search");
    assert_eq!(search.url, "/api/orders");
    assert_eq!(search.query.len(), 2);
    assert_eq!(search.headers.len(), 2);
    assert_eq!(search.body, None);
    assert_eq!(
        import.collections[0].says.base_url.as_deref(),
        Some("http://localhost:8080")
    );
    let create = named(&found, "Create");
    assert_eq!(
        (create.method.as_str(), create.url.as_str()),
        ("POST", "/api/orders")
    );
    assert!(create.headers.iter().all(|row| row.name != "Host"));
    let says: Value = serde_json::from_str(text(create)).unwrap();
    assert_eq!(says["n"], 1);
    assert_eq!(says["id"], "{{$guid}}");
    assert_eq!(dynamic(&import), Vec::<&str>::new());
    assert_eq!(named(&found, "/graphql").method, "POST");
    assert_eq!(named(&found, "Digest").auth, Some(Auth::None));

    let whats = whats(&import);
    for what in [
        What::Setting("@timeout".into()),
        What::Setting("@no-cookie-jar".into()),
        What::Setting(">>".into()),
        What::RequestKind("WEBSOCKET".into()),
        What::RequestKind("import".into()),
        What::RequestKind("run".into()),
        What::Auth("digest".into()),
    ] {
        assert!(whats.contains(&&what), "{what:?} is not in {whats:?}");
    }
    let scripts = whats.iter().filter(|what| ***what == What::Script).count();
    assert_eq!(scripts, 3);
    asserts_no_secret(&import, &["jetbrains-key-91", "jetbrains-digest-92"]);
}

fn read_one(text: &str) -> (Request, Import) {
    let import = read("one", text).unwrap_or_else(|error| panic!("{error}: {text}"));
    let mut found = requests(&import);
    assert_eq!(found.len(), 1, "{text}");
    (found.remove(0).1, import)
}

/// Each editor has its own way to say what is made up. What is the same here goes on being made
/// up, wherever it is.
#[test]
fn what_an_editor_makes_up_is_made_up_here_too() {
    for (theirs, ours) in [
        ("$guid", "$guid"),
        ("$uuid", "$guid"),
        ("$random.uuid", "$guid"),
        ("$timestamp", "$timestamp"),
        ("$timestamp -3 h", "$timestamp:-3h"),
        ("$timestamp 2 d", "$timestamp:+2d"),
        ("$isoTimestamp", "$isoTimestamp"),
        ("$datetime iso8601", "$isoTimestamp"),
        ("$datetime iso8601 1 w", "$isoTimestamp:+1w"),
        ("$datetime 'YYYY-MM-DD'", "$date"),
        ("$datetime \"YYYY-MM-DD\" -1 d", "$date:-1d"),
        ("$randomInt", "$randomInt"),
        // The last one is out for them, and in here.
        ("$randomInt 5 200", "$randomInt:5:199"),
        ("$random.integer(-10, 1)", "$randomInt:-10:0"),
        ("$random.integer()", "$randomInt"),
        ("$random.alphanumeric(8)", "$randomString:8"),
        ("$random.email", "$randomEmail"),
    ] {
        let theirs = format!("{{{{{theirs}}}}}");
        let ours = format!("{{{{{ours}}}}}");
        let (says, import) = read_one(&format!(
            "POST https://a.example/{theirs}/x?q={theirs}\nX-A: {theirs}\nContent-Type: application/json\n\n{{\"a\": \"{theirs}\"}}"
        ));
        assert_eq!(says.url, format!("/{ours}/x"), "{theirs}");
        assert_eq!(says.query[0].value.as_ref(), Some(&ours), "{theirs}");
        assert_eq!(says.headers[0].value.as_ref(), Some(&ours), "{theirs}");
        assert_eq!(text(&says), format!("{{\"a\": \"{ours}\"}}"));
        assert!(import.no_value.is_empty() && whats(&import).is_empty());

        let (says, import) = read_one(&format!(
            "POST https://a.example/x\nContent-Type: application/x-www-form-urlencoded\n\na={theirs}&b=1"
        ));
        let Some(Body::Form { fields }) = &says.body else {
            panic!("{:?}", says.body);
        };
        assert_eq!(fields[0].value.as_ref(), Some(&ours), "{theirs}");
        assert!(import.no_value.is_empty() && whats(&import).is_empty());
    }
}

/// What has nothing like it here, and what is wrong, is a variable that the person is told of. So
/// is what a variable is worth, which is never made up.
#[test]
fn what_an_editor_makes_up_and_nobody_does_here_is_told() {
    for theirs in [
        "$timestamp 1 M",
        "$timestamp 1 y",
        "$timestamp 5 ms",
        "$datetime rfc1123",
        "$datetime \"DD-MM-YYYY\"",
        "$localDatetime iso8601",
        "$randomInt 5 5",
        "$randomInt 1",
        "$random.float(1, 2)",
        "$random.hexadecimal(8)",
        "$random.alphabetic(8)",
        "$processEnv USER",
        "$dotenv USER",
        "$env.USER",
    ] {
        let (says, import) = read_one(&format!("GET https://a.example/x\nX-A: {{{{{theirs}}}}}\n"));
        let value = says.headers[0].value.as_deref().unwrap_or_default();
        assert!(value.starts_with("{{dynamic."), "{theirs}: {value}");
        assert_eq!(dynamic(&import).len(), 1, "{theirs}");
    }
    for theirs in ["$guid", "$uuid", "$datetime \"DD-MM-YYYY\""] {
        let (_, import) = read_one(&format!(
            "@id = {{{{{theirs}}}}}\nGET https://a.example/{{{{id}}}}\n"
        ));
        assert!(!import.no_value.is_empty(), "{theirs}");
    }
}

#[test]
fn it_ends_whatever_the_file_has() {
    for text in [
        "",
        "###",
        "### a\n###\n",
        "> {%",
        "@a",
        "@a=",
        "GET",
        "GET \n\n<",
        "curl ",
        "curl",
        "< {%\nGET a",
        "GET a?b={{$}}",
        "GET a?b={{$ ( , }}{{$randomInt 1 -9223372036854775808}}",
    ] {
        let _ = read("odd", text);
    }
}
