//! What is shown before a send is what arrives, header by header; and seeing it reads no secret,
//! runs nothing, sends nothing and says nothing that may be a secret.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::sync::LazyLock;
use std::thread::JoinHandle;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use regex::Regex;

use super::*;
use crate::code::{CodeLanguage, OfFolder, OfScript, Runs, Saved, copy_as_code, copy_as_k6};
use crate::collections::{ApiKeyPlace, Auth, GraphQl, GraphQlDocument};
use crate::curl::{Secrets, Shell, copy_as_curl};
use crate::graphql::LOGIN;
use crate::random_texts::random_texts;
use crate::send::{Client, HeaderFrom, SendState};

/// What a server got: the first line and the headers as they came, and the body.
struct Arrived {
    line: String,
    headers: Vec<(String, String)>,
    body: String,
}

/// Attends one request, and sets a cookie.
fn attend(listener: &TcpListener) -> JoinHandle<Arrived> {
    let listener = listener.try_clone().unwrap();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut stream = BufReader::new(stream);
        let mut lines = Vec::new();
        loop {
            let mut line = Vec::new();
            stream.read_until(b'\n', &mut line).unwrap();
            let line = String::from_utf8(line).unwrap().trim_end().to_owned();
            if line.is_empty() {
                break;
            }
            lines.push(line);
        }
        let split = |line: &String| {
            let (name, value) = line
                .split_once(": ")
                .unwrap_or((line.trim_end_matches(':'), ""));
            (name.to_owned(), value.to_owned())
        };
        let headers: Vec<_> = lines[1..].iter().map(split).collect();
        let length = headers.iter().find(|(name, _)| name == "Content-Length");
        let mut body = vec![0; length.map_or(0, |(_, length)| length.parse().unwrap())];
        stream.read_exact(&mut body).unwrap();
        let answer = "HTTP/1.1 200 OK\r\nSet-Cookie: sid=c00kie; Path=/\r\n\
                      Set-Cookie: lang=es; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        stream.get_mut().write_all(answer.as_bytes()).unwrap();
        Arrived {
            line: lines[0].clone(),
            headers,
            body: String::from_utf8(body).unwrap(),
        }
    })
}

/// The pieces as a pattern of what is sent, with what the test knows that its variables are worth.
fn pattern(pieces: &[Piece], worth: &[(&str, &str)]) -> String {
    let one = |piece: &Piece| match piece {
        Piece::Text(text) => regex::escape(text),
        Piece::Variable(name) => {
            let known = worth.iter().find(|(own, _)| own == name);
            regex::escape(known.unwrap_or_else(|| panic!("`{name}` is hidden")).1)
        }
        Piece::Hidden | Piece::WhenSent => "(?s:.+)".to_owned(),
    };
    pieces.iter().map(one).collect()
}

fn is_like(pattern: &str, sent: &str) -> bool {
    Regex::new(&format!("^{pattern}$")).unwrap().is_match(sent)
}

fn text_of(pieces: &[Piece]) -> String {
    let one = |piece: &Piece| match piece {
        Piece::Text(text) => text.clone(),
        Piece::Variable(name) => format!("<{name}>"),
        Piece::Hidden => "<?>".to_owned(),
        Piece::WhenSent => "<when sent>".to_owned(),
    };
    pieces.iter().map(one).collect()
}

fn header_of(shown: &Preview, name: &str) -> (String, HeaderFrom) {
    let found = shown.headers.iter().find(|header| header.name == name);
    let found = found.unwrap_or_else(|| panic!("no {name}: {shown:?}"));
    (text_of(&found.value), found.from.clone())
}

/// Any reading of a secret is a failure.
struct Untouched;

impl Keychain for Untouched {
    fn available(&self) -> bool {
        panic!("the keychain was asked for")
    }
    fn get(&self, _: &str) -> Result<Option<Secret>, KeychainError> {
        panic!("the keychain was read")
    }
    fn set(&self, _: &str, _: &Secret) -> Result<(), KeychainError> {
        panic!("the keychain was written")
    }
    fn delete(&self, _: &str) -> Result<(), KeychainError> {
        panic!("the keychain was written")
    }
}

impl Programs for Untouched {
    fn run(&self, _: &str, _: &[&str]) -> Result<Secret, ProgramFailure> {
        panic!("a program was run")
    }
    fn run_shell(&self, _: &str) -> Result<Secret, ProgramFailure> {
        panic!("a program was run")
    }
}

fn untouched() -> SecretSources {
    SecretSources {
        keychain: Arc::new(Untouched),
        programs: Arc::new(Untouched),
        environment: Arc::new(|name| {
            assert_ne!(name, "SET", "a secret was read");
            None
        }),
    }
}

fn preview(person: &Person, draft: Draft) -> Result<Preview, NotSent> {
    person.unsent(draft).preview(&Client::new(), &untouched())
}

fn body_text(shown: &Preview) -> String {
    let one = |piece: &BodyPiece| match piece {
        BodyPiece::Of(piece) => text_of(std::slice::from_ref(piece)),
        BodyPiece::File { path, len } => {
            format!("<{} {len:?}>", path.file_name().unwrap().display())
        }
    };
    shown.body.iter().map(one).collect()
}

fn post(address: &str, body: Body) -> Draft {
    Draft {
        method: "POST".into(),
        body: Some(body),
        ..get(address)
    }
}

fn typed(text: &str) -> Content {
    Content::Text {
        text: text.into(),
        variables: true,
    }
}

fn aws(access: &str, secret: &str, session: Option<&str>) -> Auth {
    Auth::Aws {
        access_key: access.into(),
        secret_key: secret.into(),
        session_token: session.map(Into::into),
        region: "eu-west-1".into(),
        service: "s3".into(),
    }
}

#[tokio::test]
async fn what_is_shown_is_what_arrives() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let person = Person::with(&format!(
        r#"[variables]
        base = "http://127.0.0.1:{port}/v1/"
        id = "a/ñ b"
        plain = "é \"x\""
        api_key = "k3y"
        password = {{ secret = "keychain:shared" }}
        "#
    ));
    person.keep("shared");
    person.write(
        "personal/apis/c/_folder.toml",
        "base_url = \"{{base}}\"\nheaders = [\n  { name = \"X-Of-The-Folder\", value = \"{{id}}\" },\n  \
         { name = \"X-Secret\", value = \"{{password}}\" },\n  { name = \"X-Off\", value = \"1\" },\n]\n\
         [auth]\ntype = \"basic\"\nusername = \"ada\"\npassword = \"{{password}}\"\n",
    );
    let file = person.dir.path().join("a \"b\".txt");
    let file = if cfg!(windows) {
        person.dir.path().join("a b.txt")
    } else {
        file
    };
    std::fs::write(&file, "in a file\r\n").unwrap();
    let file = file.to_str().unwrap().to_owned();
    let part = |name: &str, value: Option<&str>, file: Option<String>| Part {
        name: name.into(),
        value: value.map(Into::into),
        file,
        content_type: None,
        enabled: true,
        description: None,
    };
    let off = Row {
        enabled: false,
        ..Row::new("x-off", "")
    };
    let with = |draft: Draft, headers: Vec<Row>| Draft { headers, ..draft };
    let graphql = |method: &str| Draft {
        method: method.into(),
        ..post(
            "/g?a=1",
            Body::Graphql(GraphQl {
                document: GraphQlDocument::Query {
                    query: "query A($a: Int) { a(b: \"{{id}}\", password: \"{{password}}\") }"
                        .into(),
                },
                query_variables: Some("{\"a\": 1, \"b\": \"{{id}}\"}".into()),
                operation: Some("A".into()),
                variables: true,
            }),
        )
    };
    let in_folder = [
        get("/orders/{{id}}?q={{plain}}&token={{password}}#x"),
        with(
            get("/x"),
            vec![
                Row::new("accept", "text/plain"),
                Row::new("X-Two", "1"),
                Row::new("Host", format!("127.0.0.1:{port}")),
                Row::new("X-Two", "{{password}}"),
                off,
            ],
        ),
        with(get("/x"), vec![Row::new("Cookie", "a={{password}}; b=2")]),
        Draft {
            auth: Some(Auth::Bearer {
                token: "{{password}}".into(),
            }),
            ..post(
                "/x",
                Body::Json(typed(
                    "{\"a\": \"{{id}}\",\r\n \"password\": \"{{password}}\"}",
                )),
            )
        },
        Draft {
            auth: Some(Auth::ApiKey {
                name: "k".into(),
                value: "{{api_key}}".into(),
                place: ApiKeyPlace::Query,
            }),
            ..post(
                "/x?a=1",
                Body::Json(typed("{\"a\": \"{{plain}} {{api_key}}\"}")),
            )
        },
        Draft {
            auth: Some(Auth::ApiKey {
                name: "x-k".into(),
                value: "literal".into(),
                place: ApiKeyPlace::Header,
            }),
            path: BTreeMap::from([("one".into(), "{{id}}".into())]),
            ..post("/{one}", Body::Xml(typed("")))
        },
        with(
            post("/x", Body::Text(typed("{{id}}\nline"))),
            vec![Row::new("content-type", "text/markdown")],
        ),
        post(
            "/x",
            Body::Form {
                fields: vec![Row::new("a b", "{{id}}&=+"), Row::new("pin", "12 34")],
            },
        ),
        post(
            "/x",
            Body::Multipart {
                parts: vec![
                    part("a", Some("{{plain}}"), None),
                    part("f\"", None, Some(file.clone())),
                    part("password", Some("typed there"), None),
                ],
            },
        ),
        post("/x", Body::File { file }),
        with(
            post(
                "/{{$guid}}/{{id}}?at={{$date}}",
                Body::Json(typed(
                    "{\"n\": {{$randomInt}}, \"id\": \"{{$guid.a}} {{password}}\"}",
                )),
            ),
            vec![Row::new("X-Id", "{{$guid.a}}")],
        ),
        Draft {
            auth: Some(aws("{{api_key}}", "{{password}}", Some("{{password}}"))),
            headers: vec![Row::new("Cookie", "b=2"), Row::new("X-Amz-Acl", "private")],
            ..post("/x?b=2&a=1", Body::Text(typed("{{id}}")))
        },
        Draft {
            auth: Some(aws("literal", "typed-secret", None)),
            ..get("/x")
        },
        graphql("POST"),
        graphql("GET"),
        Draft {
            auth: Some(aws("{{api_key}}", "{{password}}", None)),
            ..graphql("POST")
        },
        Draft {
            auth: Some(aws("{{api_key}}", "{{password}}", None)),
            ..graphql("GET")
        },
    ];
    let worth = [("password", SECRET), ("api_key", "k3y")];
    let files = CollectionsFolder::new(&person.personal(), spelaion_files::FileOf::Person);
    let client = Client::new();
    for (number, draft) in in_folder.into_iter().enumerate() {
        let mut unsent = person.unsent(draft);
        unsent.given = Some(files.given_in("c").unwrap());
        let shown = unsent.clone().preview(&client, &untouched()).unwrap();
        let said = format!("{shown:?}");
        for secret in [
            SECRET,
            "k3y",
            "c00kie",
            "typed there",
            "12+34",
            "literal",
            "typed-secret",
        ] {
            assert!(!said.contains(secret), "{number}: {secret} in {said}");
        }

        let arrived = attend(&listener);
        let ready = ready(unsent.prepare(&person.sources()).unwrap());
        let (mut sending, _) = ready.send(&client);
        let ended = sending.ended().await;
        assert!(matches!(ended, SendState::Done(_)), "{number}: {ended:?}");
        let arrived = arrived.join().unwrap();

        let origin = regex::escape(&format!("http://127.0.0.1:{port}"));
        let address = pattern(&shown.address, &worth);
        let target = address.strip_prefix(&origin).unwrap();
        let line = format!("{} {target} HTTP/1\\.1", shown.method);
        assert!(
            is_like(&line, &arrived.line),
            "{number}: {line}, {}",
            arrived.line
        );

        let names = |all: Vec<&String>| all.into_iter().cloned().collect::<Vec<_>>();
        assert_eq!(
            names(shown.headers.iter().map(|header| &header.name).collect()),
            names(arrived.headers.iter().map(|(name, _)| name).collect()),
            "{number}"
        );
        for (header, (name, value)) in shown.headers.iter().zip(&arrived.headers) {
            let mut value = value.clone();
            let mut says = pattern(&header.value, &worth);
            if let Some(both) = value.strip_prefix("Basic ") {
                value = String::from_utf8(STANDARD.decode(both).unwrap()).unwrap();
                let shown = says.strip_prefix("Basic base64\\(").unwrap();
                says = shown.strip_suffix("\\)").unwrap().to_owned();
            }
            assert!(is_like(&says, &value), "{number}: {name}: {says}, {value}");
        }

        let one = |piece: &BodyPiece| match piece {
            BodyPiece::Of(piece) => pattern(std::slice::from_ref(piece), &worth),
            BodyPiece::File { path, len } => {
                let has = std::fs::read_to_string(path).unwrap();
                assert_eq!(Some(has.len() as u64), *len);
                regex::escape(&has)
            }
        };
        let body: String = shown.body.iter().map(one).collect();
        assert!(
            is_like(&body, &arrived.body),
            "{number}: {body}, {}",
            arrived.body
        );
    }
}

#[test]
fn each_header_says_who_gives_it() {
    let person = Person::with("[variables]\nbase = \"https://a.test\"\nt = \"1\"");
    person.write(
        "personal/apis/c/_folder.toml",
        "base_url = \"{{base}}\"\nheaders = [{ name = \"X-A\", value = \"1\" }, \
         { name = \"User-Agent\", value = \"ours\" }]\n\
         [auth]\ntype = \"bearer\"\ntoken = \"{{t}}\"\n",
    );
    let files = CollectionsFolder::new(&person.personal(), spelaion_files::FileOf::Person);
    let show = |draft: Draft| {
        let mut unsent = person.unsent(draft);
        unsent.given = Some(files.given_in("c").unwrap());
        unsent.preview(&Client::new(), &untouched()).unwrap()
    };
    let folder = person
        .personal()
        .join("apis")
        .join("c")
        .join("_folder.toml");
    let of_the_folder = HeaderFrom::Folder(folder.clone());

    let shown = show(post("/x", Body::Json(typed("{}"))));
    let of = |name| header_of(&shown, name);
    assert_eq!(of("Host"), ("a.test".into(), HeaderFrom::App));
    assert_eq!(
        of("Content-Type"),
        ("application/json".into(), HeaderFrom::Body)
    );
    assert_eq!(of("X-A"), ("1".into(), of_the_folder.clone()));
    assert_eq!(of("User-Agent"), ("ours".into(), of_the_folder.clone()));
    let auth = HeaderFrom::Auth(Some(folder));
    assert_eq!(of("Authorization"), ("Bearer <t>".into(), auth));
    assert_eq!(of("Accept"), ("*/*".into(), HeaderFrom::App));
    assert_eq!(of("Content-Length"), ("2".into(), HeaderFrom::App));

    // The nearest one wins, and one that is turned off here turns the folder's off.
    let off = Row {
        enabled: false,
        ..Row::new("user-agent", "")
    };
    let own = vec![Row::new("x-a", "2"), Row::new("Host", "b.test"), off];
    let shown = show(Draft {
        headers: own,
        auth: Some(Auth::Basic {
            username: "ada".into(),
            password: "typed-password".into(),
        }),
        ..get("/x")
    });
    let of = |name| header_of(&shown, name);
    assert_eq!(of("X-A"), ("2".into(), HeaderFrom::Request));
    assert_eq!(of("Host"), ("b.test".into(), HeaderFrom::Request));
    assert_eq!(of("User-Agent").1, HeaderFrom::App);
    let basic = "Basic base64(ada:<?>)".to_owned();
    assert_eq!(of("Authorization"), (basic, HeaderFrom::Auth(None)));
}

#[test]
fn seeing_it_reads_no_secret_runs_nothing_and_sends_nothing() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let person = Person::with(
        r#"[variables]
        own = { secret = "keychain" }
        set = { secret = "env:SET" }
        command = { secret = "cmd:pass show x" }
        each = { secret = "prompt" }
        "#,
    );
    for name in ["own", "set", "command", "each"] {
        let value = format!("{{{{{name}}}}}");
        let address = format!("http://127.0.0.1:{port}/{value}?a=<{value}>");
        let draft = Draft {
            method: "DELETE".into(),
            body: Some(Body::Text(typed(&value))),
            ..with_header(&address, "X-A", &format!("- {value} -"))
        };
        let shown = preview(&person, draft).unwrap();
        let address = format!("http://127.0.0.1:{port}/<{name}>?a=%3C<{name}>%3E");
        assert_eq!(text_of(&shown.address), address);
        assert_eq!(header_of(&shown, "X-A").0, format!("- <{name}> -"));
        assert_eq!(header_of(&shown, "Content-Length").0, "<when sent>");
        assert_eq!(body_text(&shown), format!("<{name}>"));
    }
    let nobody = listener.accept().unwrap_err();
    assert_eq!(nobody.kind(), std::io::ErrorKind::WouldBlock);
}

/// Each place where a value that may be a secret could be seen, and what is seen there.
#[test]
fn what_may_be_a_secret_is_not_shown() {
    let person = Person::with(
        r#"[variables]
        auth_url = "https://auth.test/t0ps3cret/x"
        api_token = "t0ps3cret"
        plain = "t0ps3cret"
        jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.t0ps3cret"
        host = "ana:t0ps3cret@b.test"
        "#,
    );
    let show = |draft: Draft| {
        let shown = preview(&person, draft).unwrap();
        let said = format!("{shown:?}");
        assert!(!said.contains("t0ps3cret"), "{said}");
        assert!(!said.contains("zz"), "{said}");
        shown
    };
    for (address, told) in [
        ("{{auth_url}}/orders", "https://auth.test/<auth_url>/orders"),
        (
            "https://a.test/{{api_token}}/{{jwt}}",
            "https://a.test/<api_token>/<jwt>",
        ),
        (
            "https://a.test/?token=t0ps3cret&b=1",
            "https://a.test/?token=<?>&b=1",
        ),
        (
            "https://a.test/?token={{plain}}",
            "https://a.test/?token=<?>",
        ),
    ] {
        assert_eq!(text_of(&show(get(address)).address), told, "{address}");
    }
    for (name, value, told) in [
        ("Authorization", "Bearer {{plain}}", "Bearer <plain>"),
        ("Authorization", "Bearer t0ps3cret", "Bearer <?>"),
        (
            "Cookie",
            "sid=t0ps3cret; b={{api_token}}",
            "sid=<?>; b=<api_token>",
        ),
        ("X-A", "{{api_token}}", "<api_token>"),
        ("X-A", "{{host}}", "<host>"),
    ] {
        let shown = show(with_header("https://a.test", name, value));
        assert_eq!(header_of(&shown, name).0, told, "{name}: {value}");
    }
    let auth = |auth: Auth| {
        let shown = show(Draft {
            auth: Some(auth),
            ..get("https://a.test")
        });
        text_of(
            &shown
                .headers
                .iter()
                .find(|h| matches!(h.from, HeaderFrom::Auth(_)))
                .unwrap()
                .value,
        )
    };
    let basic = |username: &str, password: &str| Auth::Basic {
        username: username.into(),
        password: password.into(),
    };
    assert_eq!(auth(basic("ada", "{{plain}}")), "Basic base64(ada:<plain>)");
    assert_eq!(auth(basic("ada", "t0ps3cret")), "Basic base64(ada:<?>)");
    // Some services have their key as the user.
    assert_eq!(auth(basic("{{plain}}", "")), "Basic base64(<plain>:)");
    assert_eq!(auth(basic("t0ps3cret", "")), "Basic base64(<?>:)");
    let key = |value: &str| Auth::ApiKey {
        name: "X-K".into(),
        value: value.into(),
        place: ApiKeyPlace::Header,
    };
    assert_eq!(auth(key("t0ps3cret")), "<?>");
    assert_eq!(auth(key("{{plain}}")), "<plain>");
    for (access, session, told, token) in [
        ("{{plain}}", Some("{{api_token}}"), "<plain>", "<api_token>"),
        ("t0ps3cret", Some("t0ps3cret"), "<?>", "<?>"),
    ] {
        let shown = show(Draft {
            auth: Some(aws(access, "t0ps3cret", session)),
            ..get("https://a.test")
        });
        let value = |name| header_of(&shown, name).0;
        assert_eq!(
            value("Authorization"),
            format!(
                "AWS4-HMAC-SHA256 Credential={told}/<when sent>/eu-west-1/s3/aws4_request, \
                 SignedHeaders=host;x-amz-content-sha256;x-amz-date;x-amz-security-token, \
                 Signature=<when sent>"
            )
        );
        assert_eq!(value("X-Amz-Security-Token"), token);
        assert_eq!(value("X-Amz-Date"), "<when sent>");
        assert_eq!(value("X-Amz-Content-Sha256"), "<when sent>");
    }

    let path = Draft {
        path: BTreeMap::from([
            ("token".into(), "{{plain}}".into()),
            ("pin".into(), "t0ps3cret".into()),
        ]),
        ..get("https://a.test/{token}/{pin}")
    };
    assert_eq!(text_of(&show(path).address), "https://a.test/<plain>/<?>");

    let part = |name: &str, value: &str| Part {
        name: name.into(),
        value: Some(value.into()),
        file: None,
        content_type: None,
        enabled: true,
        description: None,
    };
    for (body, told) in [
        (
            Body::Json(typed("{\"password\": \"{{plain}}\"}")),
            "{\"password\": \"<?>\"}",
        ),
        (
            Body::Json(typed("{\"pin\": \"t0ps3cret\"}")),
            "{\"pin\": \"<?>\"}",
        ),
        (Body::Text(typed("{{jwt}}")), "<jwt>"),
        (
            Body::Form {
                fields: vec![Row::new("token", "t0ps3cret"), Row::new("pin", "{{plain}}")],
            },
            "token=<?>&pin=<plain>",
        ),
    ] {
        assert_eq!(body_text(&show(post("https://a.test", body))), told);
    }
    let parts = vec![part("token", "t0ps3cret"), part("pin", "{{plain}}")];
    let shown = body_text(&show(post("https://a.test", Body::Multipart { parts })));
    assert_eq!(
        shown,
        "--<when sent>\r\nContent-Disposition: form-data; name=\"token\"\r\n\r\n<?>\r\n\
         --<when sent>\r\nContent-Disposition: form-data; name=\"pin\"\r\n\r\n<plain>\r\n\
         --<when sent>--\r\n"
    );
}

/// What a variable is worth says where an address goes: what is after it may read as who sends by
/// itself, and be of the path.
#[test]
fn an_address_is_seen_when_it_is_sent_whatever_its_variables_are() {
    let person = Person::with(
        "[variables]\nusers = \"https://a.test/users/\"\nstart = \"https://\"\n\
         host = \"b.test\"\npath = \"/users/\"\nsign = \"@\"\napi_token = \"t0ps3cret\"\n\
         login = \"hun/ter2\"",
    );
    let shown = |address: &str| text_of(&preview(&person, get(address)).unwrap().address);
    for (address, told) in [
        ("{{users}}ana@b.test", "https://a.test/users/ana@b.test"),
        (
            "{{users}}ana@b.test?token=t0ps3cret",
            "https://a.test/users/ana@b.test?token=<?>",
        ),
        (
            "{{users}}{{api_token}}:x@b.test",
            "https://a.test/users/<api_token>:x@b.test",
        ),
        ("https://a.test/ana@{{host}}", "https://a.test/ana@b.test"),
        (
            "https://a.test{{path}}ana@b.test",
            "https://a.test/users/ana@b.test",
        ),
        (
            "https://a.test{{path}}ana:x@b.test",
            "https://a.test/users/ana:x@b.test",
        ),
        // Another address in its path has its own.
        (
            "{{users}}https://ana:t0ps3cret@b.test/x",
            "https://a.test/users/https://<?>@b.test/x",
        ),
        (
            "{{users}}https://ana:{{login}}@b.test/x",
            "https://a.test/users/https://<?>@b.test/x",
        ),
        (
            "{{users}}https://ana:t0ps3cret{{path}}@b.test",
            "https://a.test/users/https://<?>@b.test",
        ),
        (
            "https://a.test{{path}}https://ana:t0ps3cret{{path}}@b.test",
            "https://a.test/users/https://<?>@b.test",
        ),
    ] {
        assert_eq!(shown(address), told, "{address}");
    }
    // Who sends is not written there, however it is made: neither is it sent, nor seen.
    for address in [
        "{{start}}ana@b.test",
        "{{start}}ana:t0ps3cret@b.test/x",
        "{{start}}ana:t0ps3cret{{sign}}{{host}}",
        "https:ana:t0ps3cret@{{host}}/x",
        "https://a.test{{sign}}b.test",
    ] {
        let told = preview(&person, get(address)).unwrap_err();
        assert_eq!(told, person.refused(get(address)), "{address}");
        assert!(!format!("{told} {told:?}").contains("t0ps3cret"));
    }

    const PIECES: [&str; 19] = [
        "https://ana:typ3d",
        "https://ana:typ3d",
        "{{path}}",
        "{{users}}",
        "{{start}}",
        "{{host}}",
        "{{sign}}",
        "{{api_token}}",
        "https://",
        "//",
        "/",
        "\\",
        ":",
        "@",
        "@",
        "?",
        "#",
        "ana",
        "7hunt x",
    ];
    // Of an address that is inside another one.
    let inside = Regex::new(r"https://ana:typ3d[^/?#\s@]*@").unwrap();
    let (mut seen, mut hidden) = (0, 0);
    for start in ["", "{{users}}", "{{start}}{{host}}", "https://a.test"] {
        for rest in random_texts(&PIECES, 6, 1_000) {
            let address = format!("{start}{rest}");
            let sent = person
                .prepare(get(&address))
                .map(|step| ready(step).outgoing().address());
            let told = preview(&person, get(&address));
            match (sent, told) {
                (Ok(sent), Ok(told)) => {
                    seen += 1;
                    let like = pattern(&told.address, &[("api_token", "t0ps3cret")]);
                    assert!(is_like(&like, &sent), "{address}: {told:?}, {sent}");
                    let all = inside.find_iter(&address).filter(|one| one.start() > 0);
                    let of_them = all.count();
                    let left = text_of(&told.address).matches("typ3d").count();
                    let written = address.matches("typ3d").count();
                    assert!(left + of_them <= written, "{address}: {told:?}");
                    hidden += of_them;
                }
                (sent, told) => {
                    assert_eq!(told.map(|_| ()), sent.map(|_| ()), "{address}");
                }
            }
        }
    }
    assert!(seen > 500 && hidden > 100, "{seen} {hidden}");
}

/// What stops a send is told when it is seen, and says no secret either.
#[test]
fn a_graphql_document_is_seen_as_it_is_sent_without_its_secrets_nor_its_file() {
    let person = Person::with("[variables]\nid = \"7\"\nkey = { secret = \"keychain:shared\" }");
    let asked = |method: &str, document: GraphQlDocument, variables: &str| Draft {
        method: method.into(),
        body: Some(Body::Graphql(GraphQl {
            document,
            query_variables: Some(variables.into()),
            operation: None,
            variables: true,
        })),
        ..get("https://a.test/g")
    };
    let query = "mutation($p: String) { login(password: $p, pin: \"t0ps3cret\") }";
    let query = || GraphQlDocument::Query {
        query: query.into(),
    };
    for method in ["GET", "POST"] {
        for variables in [
            "{\"id\": {{id}}, \"password\": \"t0ps3cret\"}",
            "{\"id\": {{id}}, \"password\": {{key}}}",
        ] {
            let shown = preview(&person, asked(method, query(), variables)).unwrap();
            let said = format!("{shown:?}");
            assert!(!said.contains("t0ps3cret"), "{method} {variables}: {said}");
            assert!(!said.contains("zz"), "{method} {variables}: {said}");
            // In an address, what has a secret is hidden whole.
            let is_seen = said.contains("login");
            assert_eq!(is_seen, method == "POST", "{method} {variables}: {said}");
        }
    }
    // Nor what a variable with a plain name is worth, where a secret goes.
    let person = Person::with("[variables]\nid = \"7\"\nown = \"41ce\"\nn = \"9071\"");
    let query = "mutation($p: Int) { login(id: {{id}}, password: \"{{own}}\", pin: $p) }";
    let document = GraphQlDocument::Query {
        query: query.into(),
    };
    let shown = preview(&person, asked("POST", document, "{\"p\": {{n}}}")).unwrap();
    let said = format!("{shown:?}");
    assert!(!said.contains("41ce") && !said.contains("9071"), "{said}");
    assert!(said.contains("login(id: 7, password: "), "{said}");
    // Nor one that has the name too, or that is all that is said.
    let person = Person::with(
        "[variables]\nargs = 'password: \"41ce\"'\nfield = \"password\"\n\
         whole = '{\"password\": \"41ce\"}'\nkey = { secret = \"keychain:shared\" }",
    );
    let login = || GraphQlDocument::Query {
        query: "mutation { login({{args}}) }".into(),
    };
    for method in ["GET", "POST"] {
        for variables in ["{\"{{field}}\": \"41ce\"}", "{{whole}}", "{{key}}"] {
            let shown = preview(&person, asked(method, login(), variables)).unwrap();
            let said = format!("{shown:?}");
            assert!(!said.contains("41ce"), "{method} {variables}: {said}");
            assert!(!said.contains("zz"), "{method} {variables}: {said}");
        }
    }
    let person = Person::with("");

    // And no more than them: neither here nor in a copy.
    let login = || GraphQlDocument::Query {
        query: LOGIN.into(),
    };
    let asked_login = asked(
        "POST",
        login(),
        "{\"email\": \"ana@b.test\", \"password\": \"t0ps3cret\"}",
    );
    let shown = preview(&person, asked_login.clone()).unwrap();
    let query = LOGIN.replace('\n', "\\n");
    let whole = format!(
        "{{\"query\":\"{query}\",\"variables\":{{\"email\": \"ana@b.test\", \"password\": \"<?>\"}}}}"
    );
    assert_eq!(body_text(&shown), whole);
    for (what, text) in copies(&asked_login) {
        assert!(text.contains(&query), "{what}: {text}");
        assert!(text.contains("ana@b.test"), "{what}: {text}");
        assert!(!text.contains("t0ps3cret"), "{what}: {text}");
    }
    let shown = preview(&person, asked("GET", login(), "{}")).unwrap();
    assert!(!shown.address.contains(&Piece::Hidden), "{shown:?}");

    // What a file has is known when it is sent.
    let file = person.dir.path().join("a.graphql");
    std::fs::write(&file, "{ t0ps3cret }").unwrap();
    let length = |shown: &Preview| {
        let mut all = shown.headers.iter();
        let own = all.find(|one| one.name == "Content-Length");
        own.map(|one| one.value.clone())
    };
    let document = || GraphQlDocument::File {
        file: file.to_str().unwrap().to_owned(),
    };
    for method in ["GET", "POST"] {
        let shown = preview(&person, asked(method, document(), "{}")).unwrap();
        let said = format!("{shown:?}");
        assert!(!said.contains("t0ps3cret"), "{method}: {said}");
        assert!(!said.contains("zz"), "{method}: {said}");
    }
    let shown = preview(&person, asked("GET", document(), "{}")).unwrap();
    assert!(shown.address.contains(&Piece::WhenSent), "{shown:?}");
    let shown = preview(&person, asked("POST", document(), "{}")).unwrap();
    assert_eq!(files_in(&shown), [Some(13)]);
    assert_eq!(length(&shown), Some(vec![Piece::WhenSent]));
}

#[test]
fn what_would_not_be_sent_is_not_shown_as_if_it_were() {
    let person = Person::with(
        "hosts = [\"api.test\"]\n[variables]\nkey = { secret = \"keychain:shared\" }\n\
         line = \"a\\nb\"",
    );
    person.keep("shared");
    for draft in [
        get("https://{{gone}}/"),
        get("https://{{key}}.test/"),
        get("https://a.test/{{ key }}"),
        with_header("https://other.test/", "X-A", "{{key}}"),
        with_header("https://api.test/", "X-A", "{{line}}"),
        with_header("https://api.test/", "Content-Length", "3"),
        post(
            "https://api.test/",
            Body::File {
                file: "{{key}}".into(),
            },
        ),
        get("https://user:t0ps3cret@api.test/"),
    ] {
        let refused = person.refused(draft.clone());
        let told = preview(&person, draft).unwrap_err();
        assert_eq!(told, refused);
        assert!(!format!("{told} {told:?}").contains("t0ps3cret"));
    }
    // In no environment, no variable has a value.
    for draft in [
        get("https://{{key}}.test/"),
        get("https://a.test/{{ key }}"),
        post(
            "https://a.test/",
            Body::File {
                file: "{{key}}".into(),
            },
        ),
    ] {
        let mut unsent = person.unsent(draft);
        unsent.environment = None;
        let refused = unsent.clone().prepare(&person.sources());
        let told = unsent.preview(&Client::new(), &untouched());
        assert_eq!(told.unwrap_err(), refused.map(|_| ()).unwrap_err());
    }
    // Nothing of a team is read before it is trusted.
    person.write(
        "repo/.spelaion/environments/e.toml",
        "[variables]\na = \"1\"",
    );
    let team = EnvironmentsFolder::team(
        &person.dir.path().join("repo/.spelaion"),
        &person.personal(),
    );
    let mut unsent = person.unsent(get("https://api.test/{{a}}"));
    unsent.environment = Some(team.open("e").unwrap());
    let refused = unsent
        .clone()
        .prepare(&person.sources())
        .map(|_| ())
        .unwrap_err();
    let told = unsent.preview(&Client::new(), &untouched()).unwrap_err();
    assert_eq!(told, refused);
}

fn bodies_with(file: &str) -> Vec<Body> {
    let content = || Content::File { file: file.into() };
    let part = Part {
        name: "f".into(),
        value: None,
        file: Some(file.into()),
        content_type: None,
        enabled: true,
        description: None,
    };
    vec![
        Body::File { file: file.into() },
        Body::Json(content()),
        Body::Xml(content()),
        Body::Text(content()),
        Body::Multipart { parts: vec![part] },
    ]
}

fn files_in(shown: &Preview) -> Vec<Option<u64>> {
    let len = |piece: &BodyPiece| match piece {
        BodyPiece::File { len, .. } => Some(*len),
        BodyPiece::Of(_) => None,
    };
    shown.body.iter().filter_map(len).collect()
}

/// A cURL command that was pasted can name one. Windows offers the person's session to any server
/// that it asks for a file, so it is only asked when it is sent. Nothing answers by these names:
/// had it been asked, it would not be there.
#[cfg(windows)]
#[test]
fn seeing_it_asks_no_other_machine_for_the_file_of_its_body() {
    let person = Person::with("[variables]\nserver = \"nothing.invalid\"");
    for file in [
        r"\\nothing.invalid\s\x",
        "//nothing.invalid/s/x",
        r"\\{{server}}\s\x",
        r"\\nothing.invalid@SSL@8443\DavWWWRoot\x",
        r"\\?\UNC\nothing.invalid\s\x",
        r"\\.\UNC\nothing.invalid\s\x",
        r"C:\..\\??\UNC\nothing.invalid\s\x",
        r"\\.\pipe\nothing",
        r"\\?\GLOBALROOT\Device\Mup\nothing.invalid\s\x",
    ] {
        for body in bodies_with(file) {
            let shown = preview(&person, post("https://a.test/", body)).unwrap();
            assert_eq!(files_in(&shown), [None], "{file}");
            assert_eq!(header_of(&shown, "Content-Length").0, "<when sent>");
        }
    }
}

/// Nobody else can open `file`, as long as what this gives is there.
fn held(file: &Path) -> std::fs::File {
    let mut options = std::fs::OpenOptions::new();
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
    let opened = options.read(true).open(file).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    opened
}

/// It is seen each time that the person stops writing, and a file can have gigabytes.
#[test]
fn seeing_it_neither_opens_nor_copies_the_file_of_its_body() {
    let person = Person::with("");
    let file = person.dir.path().join("large.bin");
    std::fs::write(&file, "12345").unwrap();
    let name = file.to_str().unwrap().to_owned();
    let holding = held(&file);
    for body in bodies_with(&name) {
        let draft = post("https://a.test/", body);
        // To be sent it has to be opened.
        person.refused(draft.clone());
        let shown = preview(&person, draft).unwrap();
        assert_eq!(files_in(&shown), [Some(5)]);
    }
    drop(holding);
    for gone in ["gone.bin", "personal"] {
        let gone = person.dir.path().join(gone).to_str().unwrap().to_owned();
        let draft = post("https://a.test/", Body::File { file: gone });
        let refused = person.refused(draft.clone());
        assert_eq!(preview(&person, draft).unwrap_err(), refused);
    }

    // A team's is a copy when it is sent, and is compared with what is trusted.
    let file = person.dir.path().join("one/.spelaion/apis/c/large.bin");
    person.write(
        "one/.spelaion/apis/c/r.toml",
        "method = \"POST\"\nurl = \"https://a.test/\"\n[body]\ntype = \"file\"\nfile = \"large.bin\"\n",
    );
    std::fs::write(&file, "12345").unwrap();
    let folder = in_a_team(&person, "one", "");
    let requests = CollectionsFolder::new(
        &person.dir.path().join("one/.spelaion"),
        spelaion_files::FileOf::Team,
    );
    let unsent = Unsent {
        draft: post(
            "https://a.test/",
            Body::File {
                file: "large.bin".into(),
            },
        ),
        given: Some(requests.given_in("c").unwrap()),
        environment: Some(folder.open("e").unwrap()),
        request: RequestOf::New,
        proxy: PersonsProxy::directly(),
        trusted: Some(TrustedFolders::new(&person.personal())),
    };
    let see = || unsent.clone().preview(&Client::new(), &untouched());
    let send = || unsent.clone().prepare(&person.sources()).map(ready);
    send().unwrap();
    let holding = held(&file);
    send().unwrap_err();
    assert_eq!(files_in(&see().unwrap()), [Some(5)]);
    drop(holding);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    // One that has another size changed for sure, and it is told. With the same, a send tells it.
    std::fs::write(&file, "123456").unwrap();
    let refused = send().map(|_| ()).unwrap_err();
    assert!(matches!(refused, NotSent::NotTrusted(_)), "{refused}");
    let holding = held(&file);
    let seen = see().unwrap_err();
    assert!(matches!(seen, NotSent::NotTrusted(_)), "{seen}");
    drop(holding);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    // Nothing is trusted by a yes to what was seen: nobody read it.
    let NotSent::NotTrusted(review) = seen else {
        unreachable!("it was told apart above");
    };
    let trusted = TrustedFolders::new(&person.personal());
    trusted.trust(&review).unwrap();
    assert_eq!(send().map(|_| ()).unwrap_err(), refused);
    std::fs::write(&file, "54321").unwrap();
    let refused = send().map(|_| ()).unwrap_err();
    assert!(matches!(refused, NotSent::NotTrusted(_)), "{refused}");
    see().unwrap();
}

#[test]
fn a_network_profile_that_is_wrong_is_told_when_it_is_seen() {
    let hop = "[[hops]]\nhost = \"bastion.test\"\nuser = \"ada\"\n";
    for (says, is_wrong) in [
        (None, true),
        (Some("not a profile"), true),
        (Some("unknown = 1"), true),
        (Some("[before]\ncommand = \"vpn\"\n"), true),
        (
            Some("[proxy]\ntype = \"socks5\"\nhost = \"${env:GONE}\"\nport = 1\n"),
            true,
        ),
        (
            Some(
                "[proxy]\ntype = \"socks5\"\nhost = \"p.test\"\nport = 1\nuser = \"a\"\npassword = { secret = \"nowhere:x\" }\n",
            ),
            true,
        ),
        (
            Some(
                "[proxy]\ntype = \"socks5\"\nhost = \"p.test\"\nport = 1\nuser = \"a\"\npassword = { secret = \"cmd:pass x\" }\n",
            ),
            false,
        ),
        (Some(hop), false),
    ] {
        let person = Person::with("tunnel = \"way\"");
        if let Some(says) = says {
            person.write("personal/tunnels/way.toml", says);
        }
        let draft = get("https://a.test/");
        let told = preview(&person, draft.clone()).map(|_| ());
        let sent = person.prepare(draft).map(|_| ());
        assert_eq!(told, sent, "{says:?}");
        let is_told = matches!(told, Err(NotSent::Tunnel { .. }));
        assert_eq!(is_told, is_wrong, "{says:?}: {told:?}");
    }
}

/// What each one will be is not known: another one would be sent.
#[test]
fn what_is_made_up_is_known_when_it_is_sent() {
    let person = Person::with("[variables]\nbase = \"http://a.test\"\n");
    let draft = |address: &str| Draft {
        headers: vec![Row::new("X-Id", "a-{{$guid}}")],
        ..post(address, Body::Text(typed("{{$randomFullName}}.")))
    };
    let mut alone = person.unsent(draft("http://a.test/{{$guid.a}}?n={{$randomInt:1:6}}"));
    alone.environment = None;
    for unsent in [
        person.unsent(draft("{{base}}/{{$guid.a}}?n={{$randomInt:1:6}}")),
        alone,
    ] {
        let shown = unsent.preview(&Client::new(), &untouched()).unwrap();
        let address = "http://a.test/<when sent>?n=<when sent>";
        assert_eq!(text_of(&shown.address), address);
        assert_eq!(header_of(&shown, "X-Id").0, "a-<when sent>");
        assert_eq!(header_of(&shown, "Content-Length").0, "<when sent>");
        assert_eq!(body_text(&shown), "<when sent>.");
    }

    // In a query, whatever the name of what has it: but not beside what may be a secret.
    let query = "{ a(password: \"{{$guid}}\", token: \"hunter2 {{$guid}}\") }";
    let mut asked = draft("{{base}}/");
    asked.body = Some(Body::Graphql(GraphQl {
        document: GraphQlDocument::Query {
            query: query.into(),
        },
        query_variables: Some("{\"n\": {{$randomInt}}}".into()),
        operation: None,
        variables: true,
    }));
    let shown = preview(&person, asked.clone()).unwrap();
    let query = r#"{ a(password: \"<when sent>\", token: \"<?>\") }"#;
    let whole = format!("{{\"query\":\"{query}\",\"variables\":{{\"n\": <when sent>}}}}");
    assert_eq!(body_text(&shown), whole);
    // In an address, all of what has a secret is hidden.
    asked.method = "GET".into();
    let shown = preview(&person, asked).unwrap();
    let address = "http://a.test/?query=<?>&variables=%7B%22n%22%3A%20<when sent>%7D";
    assert_eq!(text_of(&shown.address), address);

    // What a send refuses is refused here, and named.
    for (address, name) in [
        ("{{base}}/{{$nothing}}", "$nothing"),
        ("{{base}}/{{$randomInt:6:1}}", "$randomInt:6:1"),
        ("http://{{$randomDomainName}}/", "$randomDomainName"),
        // It is told before what the environment does not have.
        ("{{base}}/{{none}}/{{$nothing}}", "$nothing"),
    ] {
        let refused = preview(&person, draft(address)).unwrap_err().to_string();
        assert!(refused.contains(name), "{refused}");
        let sent = person.unsent(draft(address)).prepare(&person.sources());
        assert_eq!(sent.map(|_| ()).unwrap_err().to_string(), refused);
    }
}

/// By real sends, with the app closed and opened between them.
#[tokio::test]
async fn a_session_that_is_kept_goes_with_the_next_send_and_is_seen_before() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let person = Person::with("env = \"prod\"\n");
    let folder = person.personal().join("api/cookies");
    let app = || Client::keeping_cookies(&person.personal(), person.keychain.clone());
    let environment = person.folder().open("e").unwrap();
    let key = Some(environment.key());

    // One that asks before a send asks before this.
    let client = app();
    let asked = environment.keep_cookies(&client, false).unwrap();
    assert_eq!(asked, Keeping::Asks);
    assert!(!client.cookies_kept(&key).on && !folder.exists());
    assert!(person.keychain.all().is_empty());
    let yes = environment.keep_cookies(&client, true).unwrap();
    assert_eq!(yes, Keeping::Kept);

    let arrived = attend(&listener);
    let (mut sending, _) = person.sent(get(&address)).send(&client);
    assert!(matches!(sending.ended().await, SendState::Done(_)));
    let has_cookie = |arrived: &Arrived| arrived.headers.iter().any(|(name, _)| name == "Cookie");
    assert!(!has_cookie(&arrived.join().unwrap()));
    // It is written while the answer comes, first beside where it goes.
    let is_written = || {
        let files = std::fs::read_dir(&folder).unwrap().flatten();
        let mut own = files.filter(|file| file.path().extension().is_some_and(|e| e == "cookies"));
        own.any(|file| file.metadata().is_ok_and(|meta| meta.len() > 100))
    };
    for _ in 0..100 {
        if is_written() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(is_written());

    // Closed once what was writing them ends: another that is open would not read them.
    drop(client);
    let lock = std::fs::File::open(person.personal().join("api/cookies.lock")).unwrap();
    for _ in 0..100 {
        if lock.try_lock().is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    drop(lock);

    let shown = person.unsent(get(&address)).preview(&app(), &untouched());
    let cookie = header_of(&shown.unwrap(), "Cookie").0;
    assert_eq!(cookie, "sid=<?>; lang=<?>");
    let arrived = attend(&listener);
    let (mut sending, _) = person.sent(get(&address)).send(&app());
    assert!(matches!(sending.ended().await, SendState::Done(_)));
    let arrived = arrived.join().unwrap();
    let (_, sent) = arrived
        .headers
        .iter()
        .find(|(name, _)| name == "Cookie")
        .unwrap();
    assert_eq!(sent, "sid=c00kie; lang=es");
}

/// Whether `text` has `secret`, as it is or in what it has in base64.
fn tells(text: &str, secret: &str) -> bool {
    static ENCODED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("[A-Za-z0-9+/]{8,}={0,2}").unwrap());
    text.contains(secret)
        || ENCODED.find_iter(text).any(|one| {
            let decoded = STANDARD.decode(one.as_str()).unwrap_or_default();
            String::from_utf8_lossy(&decoded).contains(secret)
        })
}

/// What is copied of `draft` with its secrets hidden, as a command and as code: all the languages
/// write the same request.
fn copies(draft: &Draft) -> Vec<(&'static str, String)> {
    let command = copy_as_curl(draft, None, Shell::Bash, Secrets::Hidden);
    let code = copy_as_code(draft, None, CodeLanguage::Http, Secrets::Hidden);
    let command = command.map(|copied| ("cURL", copied.text));
    let code = code.map(|code| ("HTTP", code.text));
    command.into_iter().chain(code).collect()
}

/// The same, as a script.
fn script(person: &Person, draft: &Draft) -> String {
    let requests = vec![OfScript {
        name: "One".into(),
        unsent: Ok(person.unsent(draft.clone())),
    }];
    let saved = Saved::default();
    let runs = Runs {
        times: 1,
        seconds: 1,
    };
    copy_as_k6(OfFolder { requests, saved }, runs, &untouched()).text
}

/// `text` in each place of a request where somebody writes one, called `name` where it has a name.
fn in_each_place(name: &str, text: &str) -> Vec<Draft> {
    const TO: &str = "https://a.test/x";
    let part = |name: &str, value: &str| Part {
        name: name.into(),
        value: Some(value.into()),
        file: None,
        content_type: None,
        enabled: true,
        description: None,
    };
    let with_auth = |auth: Auth| Draft {
        auth: Some(auth),
        ..get(TO)
    };
    let basic = |username: &str, password: &str| {
        with_auth(Auth::Basic {
            username: username.into(),
            password: password.into(),
        })
    };
    let key = |name: &str, value: &str, place| {
        with_auth(Auth::ApiKey {
            name: name.into(),
            value: value.into(),
            place,
        })
    };
    let form = |name: &str, value: &str| Body::Form {
        fields: vec![Row::new("first", "1"), Row::new(name, value)],
    };
    let in_json = serde_json::json!({ name: text, "a": [text] }).to_string();
    let mut all = vec![
        get(text),
        get(&format!("https://a.test/{text}")),
        get(&format!("https://a.test/{name}/{text}/x")),
        get(&format!("https://a.test/x?{name}={text}&b=1")),
        get(&format!("https://a.test/x?{text}")),
        get(&format!("https://a.test/x#{name}={text}")),
        Draft {
            path: BTreeMap::from([(name.to_owned(), text.to_owned())]),
            ..get(&format!("https://a.test/{{{name}}}/x"))
        },
        with_header(TO, name, text),
        with_header(TO, text, "1"),
        with_header(TO, "Authorization", &format!("Bearer {text}")),
        basic("ana", text),
        basic(text, ""),
        basic(text, "{{plain}}"),
        basic(text, "x"),
        with_auth(Auth::Bearer { token: text.into() }),
        post(TO, form(name, text)),
        post(TO, form(text, "1")),
        post(TO, Body::Text(typed(text))),
        post(TO, Body::Text(typed(&format!("{name}: {text}")))),
        post(TO, Body::Text(typed(&format!("{name}={text}")))),
        post(TO, Body::Json(typed(text))),
        post(TO, Body::Json(typed(&in_json))),
        post(TO, Body::Xml(typed(&format!("<{name}>{text}</{name}>")))),
    ];
    let in_string = serde_json::Value::from(text).to_string();
    for (query, variables) in [
        (text.to_owned(), None),
        (format!("{{ a({name}: {in_string}) }}"), None),
        (format!("{{ a {text} }}"), None),
        ("{ a }".to_owned(), Some(in_json.clone())),
        (
            format!("query($p: A) {{ a({name}: $p) }}"),
            Some(serde_json::json!({ "p": text }).to_string()),
        ),
    ] {
        let asked = Body::Graphql(GraphQl {
            document: GraphQlDocument::Query { query },
            query_variables: variables,
            operation: None,
            variables: true,
        });
        all.extend([
            Draft {
                body: Some(asked.clone()),
                ..get(TO)
            },
            post(TO, asked),
        ]);
    }
    for place in [ApiKeyPlace::Header, ApiKeyPlace::Query] {
        all.extend([key(name, text, place), key(text, "1", place)]);
    }
    for parts in [vec![part(name, text)], vec![part(text, "1")]] {
        all.push(post(TO, Body::Multipart { parts }));
    }
    all
}

/// Who copies a request sees no more of it than who sees what it would send.
#[test]
fn what_is_not_shown_is_not_copied_either() {
    let person = Person::with(
        r#"[variables]
        auth_url = "https://auth.test/s3cr3t91/x"
        api_token = "s3cr3t92"
        plain = "s3cr3t93"
        jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.s3cr3t94"
        host = "ana:s3cr3t95@b.test"
        "#,
    );
    let written = [
        "s3cr3t10",
        "ghp_s3cr3t100123456789abcdefghijklmnopqr",
        "Bearer s3cr3t10",
        // By its shape, which what is before it once it is encoded would change.
        "Bearer ghp_s3cr3t100123456789abcdefghijklmnopqr",
        "password: correct s3cr3t10",
        "ana:s3cr3t10@b.test",
        "https://ana:s3cr3t10@b.test/x",
        "https://s3cr3t10@b.test/x",
        "https://b.test/?token=s3cr3t10",
        "https://b.test/x?u=https://ana:s3cr3t10@c.test/",
        "sqlserver://a.test\\db;pass=p@s3cr3t10",
        "sid=s3cr3t10; token=s3cr3t11",
        r#"{"password": "s3cr3t10"}"#,
        r#"{"a": "{\"token\": \"s3cr3t10\"}"}"#,
        "{{plain}}",
        "{{api_token}}",
        "{{jwt}}",
        "{{host}}",
        "{{auth_url}}/y",
        "{{plain}}s3cr3t10",
        "https://{{host}}/s3cr3t10",
        "https://a.test{{plain}}ana@s3cr3t10",
        "s3cr3t10?s3cr3t11",
        ";={{plain}}\\{{api_token}}%20",
    ];
    let pieces = [
        "s3cr3t10",
        "s3cr3t11",
        "{{plain}}",
        "{{host}}",
        "{{api_token}}",
        "://",
        "/",
        "?",
        "&",
        "=",
        ":",
        "@",
        " ",
        ";",
        ",",
        "\"",
        "{",
        "}",
        "%20",
        "%40",
        "\\",
        "#",
        "token",
        "password",
        "ana",
        "a.test",
        "https",
        "Bearer",
    ];
    let mut cases = Vec::new();
    for name in ["token", "a", "Cookie"] {
        cases.extend(written.map(|text| (name, text.to_owned(), true)));
    }
    // What a cookie is called is told, and here it could be anything. Of a string with a secret
    // inside, a script only takes that out.
    for (at, text) in random_texts(&pieces, 9, 20).enumerate() {
        cases.push((["token", "a"][at % 2], text, false));
    }
    let mut compared = 0;
    for (name, text, in_a_script) in &cases {
        for (at, draft) in in_each_place(name, text).into_iter().enumerate() {
            let Ok(shown) = preview(&person, draft.clone()) else {
                continue;
            };
            // A header is seen with its name in capitals.
            let shown = format!("{shown:?}").to_lowercase();
            let mut copies = copies(&draft);
            if *in_a_script {
                copies.push(("k6", script(&person, &draft)));
            }
            for number in ["10", "11", "91", "92", "93", "94", "95"] {
                let secret = format!("s3cr3t{number}");
                if tells(&shown, &secret) {
                    continue;
                }
                compared += 1;
                for (copy, copied) in &copies {
                    let case = format!("{copy}, place {at}, {name}: {text}");
                    assert!(!tells(copied, &secret), "{case}\n{copied}");
                }
            }
        }
    }
    assert!(compared > 5000, "{compared}");
}

/// It is no secret that is written there, whatever the field is called.
#[test]
fn what_is_made_up_is_not_hidden_by_the_name_of_its_field() {
    let person = Person::with("");
    let fields = vec![
        Row::new("password", "{{$randomPassword}}"),
        Row::new("token", "{{$date:+2d}}"),
    ];
    let mut draft = Draft {
        headers: vec![
            Row::new("Idempotency-Key", "{{$guid}}"),
            Row::new("X-Api-Key", "{{$randomInt:1:6}}"),
            Row::new("Cookie", "session={{$guid.a}}"),
        ],
        auth: Some(Auth::Bearer {
            token: "{{$guid}}".into(),
        }),
        path: [("secret".to_owned(), "{{$guid.a}}".to_owned())].into(),
        ..post(
            "http://a.test/{secret}?api_key={{$isoTimestamp:+2d}}",
            Body::Form { fields },
        )
    };
    let shown = preview(&person, draft.clone()).unwrap();
    let address = "http://a.test/<when sent>?api_key=<when sent>";
    assert_eq!(text_of(&shown.address), address);
    for (name, expected) in [
        ("Idempotency-Key", "<when sent>"),
        ("X-Api-Key", "<when sent>"),
        ("Cookie", "session=<when sent>"),
        ("Authorization", "Bearer <when sent>"),
    ] {
        assert_eq!(header_of(&shown, name).0, expected, "{name}");
    }
    let expected = "password=<when sent>&token=<when sent>";
    assert_eq!(body_text(&shown), expected);

    let text = "{\"password\": \"{{$randomPassword}}\", \"pin\": {{$randomInt:1:6}}}";
    draft.body = Some(Body::Json(typed(text)));
    draft.auth = Some(Auth::Basic {
        username: "{{$guid}}".into(),
        password: "{{$guid}}".into(),
    });
    let shown = preview(&person, draft).unwrap();
    let expected = "{\"password\": \"<when sent>\", \"pin\": <when sent>}";
    assert_eq!(body_text(&shown), expected);
    let expected = "Basic base64(<when sent>:<when sent>)";
    assert_eq!(header_of(&shown, "Authorization").0, expected);
}

/// A key is one with something made up before it, as it is with a variable.
#[test]
fn a_key_next_to_what_is_made_up_is_hidden() {
    const KEY: &str = "ghp_16C7e42F292c6912E7710c838347Ae178B4a";
    let person = Person::with("");
    let written = format!("{{{{$guid}}}}{KEY}");
    let part = Part {
        name: "a".into(),
        value: Some(written.clone()),
        file: None,
        content_type: None,
        enabled: true,
        description: None,
    };
    let address = format!("http://a.test/{written}?a={written}");
    let draft = Draft {
        headers: vec![Row::new("X-A", written.clone())],
        auth: Some(Auth::Basic {
            username: written.clone(),
            password: "{{$guid}}".into(),
        }),
        ..post(&address, Body::Multipart { parts: vec![part] })
    };
    let shown = preview(&person, draft).unwrap();
    assert!(!format!("{shown:?}").contains("16C7e42F"), "{shown:?}");
    for text in [format!("[\"{written}\"]"), written] {
        let shown = preview(&person, post("http://a.test", Body::Text(typed(&text)))).unwrap();
        assert!(!format!("{shown:?}").contains("16C7e42F"), "{shown:?}");
    }
}

/// What stops a send can be in what it makes up: a `:` in who sends.
#[test]
fn what_is_made_up_stops_the_preview_when_it_stops_the_send() {
    let person = Person::with(
        "hosts = [\"a.test\", \"a.test:80\"]\n[variables]\ntoken = { secret = \"env:SET\" }",
    );
    let user = |written: &str| Draft {
        auth: Some(Auth::Basic {
            username: written.into(),
            password: "{{$guid}}".into(),
        }),
        ..get("https://a.test")
    };
    let header = |name: &str, written: &str| {
        let mut draft = with_header("https://a.test", name, written);
        draft.headers.push(Row::new("X-Token", "{{token}}"));
        draft
    };
    for (draft, is_sent) in [
        (user("{{$isoTimestamp}}"), false),
        (user("{{$randomUrl}}"), false),
        (user("{{$randomIPV6}}"), false),
        (user("{{$guid}}"), true),
        (user("{{$randomLoremLines}}"), true),
        (header("Host", "a.test:{{$randomInt:80:80}}"), true),
        (header("Host", "{{$randomDomainName}}"), false),
        (header("X-A", "{{$randomLoremParagraphs}}"), true),
        (header("X-A", "{{$randomLoremLines}}"), true),
        (header("X-A", "{{$randomString:10000}}"), true),
    ] {
        let written = format!(
            "{:?} {:?}",
            draft.headers.first().map(|row| &row.value),
            draft.auth.is_some()
        );
        let told = preview(&person, draft.clone()).map(|_| ());
        let sent = person.unsent(draft).prepare(&person.sources()).map(|_| ());
        assert_eq!(told.is_ok(), is_sent, "{written}: {told:?}");
        assert_eq!(sent.is_ok(), is_sent, "{written}: {sent:?}");
    }
}

/// What a send asks and what the preview says are compared by [`Person::asks`] in all its tests. Here
/// is what only the preview has: a document that it does not open.
#[test]
fn a_document_in_a_file_may_be_asked_about() {
    let person = Person::with(GUARDED);
    let file = person.personal().join("document.graphql");
    std::fs::write(&file, "mutation { pay }").unwrap();
    let draft = |method: &str| Draft {
        method: method.into(),
        body: Some(Body::Graphql(GraphQl {
            document: GraphQlDocument::File {
                file: file.to_str().unwrap().to_owned(),
            },
            query_variables: None,
            operation: None,
            variables: true,
        })),
        ..get("https://a.test/graphql")
    };
    let asks = |draft: Draft| preview(&person, draft).unwrap().asks;
    assert_eq!(asks(draft("GET")), Some(AsksFirst::IfMutation));
    // It asks whatever the file has.
    let changes = AsksFirst::Always {
        why: Why::Changes,
        to: "https://a.test".to_owned(),
    };
    assert_eq!(asks(draft("POST")), Some(changes));
    person.environment("e", "env = \"dev\"");
    assert_eq!(asks(draft("GET")), None);
    let nowhere = Unsent {
        environment: None,
        ..person.unsent(draft("POST"))
    };
    let seen = nowhere.preview(&Client::new(), &untouched()).unwrap();
    assert_eq!(seen.asks, None);
}
