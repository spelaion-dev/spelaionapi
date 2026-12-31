//! What is kept of what was sent, against a server that answers with all that it is sent: no
//! secret is in the folder, however the server writes it.

mod servers;

use std::path::Path;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use servers::*;
use spelaion_files::FileOf;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::collections::{
    ApiKeyPlace, Auth, Body, CollectionsFolder, Content, Part, Request, Row,
};
use spelaionapi_core::environments::{EnvironmentsFolder, RequestOf, SavedRequest, Step, Unsent};
use spelaionapi_core::history::{BodyKept, History, Outcome, Past, Sought};
use spelaionapi_core::proxy::PersonsProxy;
use spelaionapi_core::send::{Client, Draft, SendProblem, SendState};

/// From the environment. With all that is written another way in an address, a JSON and an HTML.
const KEPT: &str = "kept&s3cr+t/\"<'=é";
/// The same, in what an environment has as text.
const PLAIN: &str = "plain-in-the-file";
/// What a person types in a tab, once for each place.
const TYPED: [&str; 9] = [
    "typed-password",
    "typed-bearer",
    "typed-api-key",
    "typed-header",
    "typed-cookie",
    "typed-query",
    "typed-json",
    "typed-field",
    "typed-part",
];
/// What the server makes.
const MINTED: [&str; 3] = ["minted-token", "minted-cookie", "minted-in-location"];

/// Longer than what is kept of an answer.
fn long() -> String {
    (0..40_000).map(|at| format!("k{at:05}&é\"")).collect()
}

struct Person {
    history: History,
    /// The last one: Windows does not delete a folder while the history in it is open.
    dir: tempfile::TempDir,
}

impl Person {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| {
            let file = dir.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, format!("schema_version = 1\n{text}")).unwrap();
        };
        write(
            "environments/e.toml",
            &format!(
                "name = \"Testing\"\n[variables]\nkept = {{ secret = \"env:KEPT\" }}\n\
                 pin = {{ secret = \"env:PIN\" }}\npassword = \"{PLAIN}\"\nteam = \"{PLAIN}\"\n\
                 word = {{ secret = \"env:WORD\" }}\nlines = {{ secret = \"env:LINES\" }}\n\
                 long = {{ secret = \"env:LONG\" }}\nused = \"us3d&as-a-s3cret\""
            ),
        );
        let history = History::open(dir.path()).unwrap();
        Self { history, dir }
    }

    /// Sends `draft` in the environment, and keeps it. The server always says `KEPT`, so every
    /// one is sent it.
    async fn send(&self, mut draft: Draft, given: &str, responses: bool) -> (Past, String) {
        if !draft.headers.iter().any(|row| row.name == "X-Used") {
            draft.headers.push(Row::new("X-Used", "{{kept}}"));
        }
        let folder = self.dir.path().join("apis/c/_folder.toml");
        std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
        std::fs::write(folder, format!("schema_version = 1\n{given}")).unwrap();
        let files = CollectionsFolder::new(self.dir.path(), FileOf::Person);
        let unsent = Unsent {
            draft,
            given: Some(files.given_in("c").unwrap()),
            environment: Some(
                EnvironmentsFolder::personal(self.dir.path())
                    .open("e")
                    .unwrap(),
            ),
            request: RequestOf::Saved(Box::new(SavedRequest {
                id: "c/r".into(),
                says: Request::new("GET", "/"),
            })),
            proxy: PersonsProxy::directly(),
            trusted: None,
        };
        let sources = SecretSources {
            environment: Arc::new(|name| match name {
                "KEPT" => Some(KEPT.to_owned()),
                "PIN" => Some("042".to_owned()),
                "WORD" => Some("word".to_owned()),
                "LINES" => Some("l1ne-one of it\r\nl1ne-two of it\r\n".to_owned()),
                "LONG" => Some(long()),
                _ => None,
            }),
            ..SecretSources::system()
        };
        let Step::Ready(ready) = unsent.prepare(&sources).unwrap() else {
            panic!("it asks");
        };
        let (mut sending, trace) = ready.send(&Client::new());
        let state = end(&mut sending).await;
        let came = match &state {
            SendState::Done(answer) => {
                String::from_utf8_lossy(&answer.body.bytes(0, 1 << 20).unwrap()).into_owned()
            }
            _ => String::new(),
        };
        self.history.keep(&trace, &state, responses).unwrap();
        let [last] = &self.history.list(None, 1).unwrap()[..] else {
            panic!("it was not kept");
        };
        (self.history.past(last.id).unwrap().unwrap(), came)
    }

    /// Looks for every secret in all that the history wrote, in each way to write it.
    fn has_no_secret(&self) {
        let mut looked = 0;
        for file in std::fs::read_dir(self.dir.path().join("api")).unwrap() {
            let file = file.unwrap().path();
            let bytes = std::fs::read(&file).unwrap();
            for secret in [KEPT, PLAIN].iter().chain(&TYPED).chain(&MINTED) {
                for form in ways(secret) {
                    assert!(!has(&bytes, &form), "{form} is in {}", file.display());
                }
            }
            looked += 1;
        }
        assert!(looked > 0);
        self.finds_no_secret();
    }

    /// Looks for every secret as a person would, whole and by its end alone.
    fn finds_no_secret(&self) {
        let found = |text: &str| {
            let sought = Sought {
                text: text.to_owned(),
                request: None,
            };
            self.history.find(&sought, None, 1).unwrap()
        };
        assert!(!found("127.0.0.1").is_empty(), "nothing is found");
        for secret in [KEPT, PLAIN].iter().chain(&TYPED).chain(&MINTED) {
            for form in ways(secret) {
                let half = form.char_indices().nth(form.chars().count() / 2).unwrap().0;
                for text in [&form[..], &form[half..]] {
                    assert_eq!(found(text), [], "{text} is found");
                    assert_eq!(found(&text.to_uppercase()), [], "{text} is found");
                }
            }
        }
    }
}

fn has(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|window| window.eq_ignore_ascii_case(text.as_bytes()))
}

fn in_json(text: &str) -> String {
    let whole = serde_json::to_string(text).unwrap();
    whole[1..whole.len() - 1].to_owned()
}

fn ways(secret: &str) -> Vec<String> {
    let encoded: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
    vec![
        secret.to_owned(),
        in_json(secret),
        // The store writes JSON, and so may what is in it be.
        in_json(&in_json(secret)),
        encoded.replace('+', "%20"),
        encoded,
        STANDARD.encode(secret),
        URL_SAFE_NO_PAD.encode(secret),
    ]
}

/// Answers with all that it is sent, as it came and decoded, and with secrets of its own.
async fn telltale() -> Server {
    server(|mut talk| async move {
        let head = talk.head().await.unwrap();
        let length = head.iter().find_map(|line| {
            let (name, value) = line.split_once(": ")?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.parse().unwrap())
        });
        let body = String::from_utf8(talk.body(length.unwrap_or(0)).await).unwrap();
        let asked = head[0].split(' ').nth(1).unwrap();
        let query = asked.split_once('?').map_or("", |(_, query)| query);
        let decoded: Vec<_> = url::form_urlencoded::parse(query.as_bytes()).collect();
        let basic = head.iter().find_map(|line| {
            let encoded = line.split_once("Basic ")?.1;
            Some(String::from_utf8(STANDARD.decode(encoded).unwrap()).unwrap())
        });
        let said = serde_json::json!({
            "head": head, "body": body, "decoded": decoded, "basic": basic,
            "access_token": MINTED[0],
        });
        let html = KEPT.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
        let said = format!("{said}\n{html}\n{}", ways(KEPT).join("\n"));
        talk.write(format!(
            "HTTP/1.1 200 {asked}\r\nX-Echo: {}\r\nSet-Cookie: s={}; Path=/\r\n\
             Location: https://a.test/?token={}\r\nX-Kept: {KEPT}\r\nContent-Length: {}\r\n\r\n{said}",
            head.join("; "),
            MINTED[1],
            MINTED[2],
            said.len()
        ))
        .await;
    })
    .await
}

fn to(server: &Server, rest: &str) -> Draft {
    Draft {
        method: "POST".into(),
        address: format!("http://127.0.0.1:{}{rest}", server.port),
        ..Draft::default()
    }
}

fn basic(password: &str) -> Auth {
    user("ana", password)
}

fn user(username: &str, password: &str) -> Auth {
    Auth::Basic {
        username: username.into(),
        password: password.into(),
    }
}

fn key(value: &str, place: ApiKeyPlace) -> Auth {
    Auth::ApiKey {
        // Nothing in its name says that it is one.
        name: "X-Team".into(),
        value: value.into(),
        place,
    }
}

#[tokio::test]
async fn no_secret_that_was_used_is_in_the_database() {
    let person = Person::new();
    let server = telltale().await;
    let bearer = |token: &str| Auth::Bearer {
        token: token.into(),
    };
    let auths = [
        (basic("{{kept}}"), KEPT),
        (basic("{{password}}"), PLAIN),
        (basic(TYPED[0]), TYPED[0]),
        (bearer("{{kept}}"), KEPT),
        (bearer(TYPED[1]), TYPED[1]),
        // Nothing in the variable's name says it either.
        (bearer("{{team}}"), PLAIN),
        (key("{{team}}", ApiKeyPlace::Header), PLAIN),
        (key("{{team}}", ApiKeyPlace::Query), PLAIN),
        // Some services have their key as the user.
        (user(TYPED[0], ""), TYPED[0]),
        (user("{{team}}", ""), PLAIN),
        (key("{{kept}}", ApiKeyPlace::Header), KEPT),
        (key("{{kept}}", ApiKeyPlace::Query), KEPT),
        (key(TYPED[2], ApiKeyPlace::Header), TYPED[2]),
        (key(TYPED[2], ApiKeyPlace::Query), TYPED[2]),
    ];
    for (auth, secret) in auths {
        let draft = Draft {
            auth: Some(auth),
            ..to(&server, "/a?q=1")
        };
        let (past, came) = person.send(draft, "", true).await;
        assert!(
            ways(secret).iter().any(|way| came.contains(way)),
            "the server never had {secret}: {came}"
        );
        assert_eq!(past.body, BodyKept::Whole);
        assert_eq!(past.environment.as_deref(), Some("Testing"));
        person.has_no_secret();
    }
}

#[tokio::test]
async fn nor_is_one_that_was_typed_anywhere_or_that_a_folder_gives() {
    let person = Person::new();
    let server = telltale().await;
    let text = |text: String| Content::Text {
        text,
        variables: true,
    };
    let part = Part {
        name: "password".into(),
        value: Some(TYPED[8].into()),
        file: None,
        content_type: None,
        enabled: true,
        description: Some(format!("it is {{{{kept}}}}, once {KEPT}")),
    };
    for body in [
        Body::Json(text(format!(
            "{{\"password\": \"{}\", \"other\": \"{{{{kept}}}}\"}}",
            TYPED[6]
        ))),
        Body::Form {
            fields: vec![Row::new("api_key", TYPED[7]), Row::new("a", "{{kept}}")],
        },
        Body::Multipart { parts: vec![part] },
    ] {
        let draft = Draft {
            headers: vec![
                Row::new("X-Api-Key", TYPED[3]),
                Row::new("Cookie", format!("a={}; b={{{{kept}}}}", TYPED[4])),
                Row::new("X-Same", KEPT),
            ],
            body: Some(body),
            ..to(&server, &format!("/a?token={}", TYPED[5]))
        };
        let (past, came) = person.send(draft, "", true).await;
        assert!(came.contains(TYPED[3]) && came.contains(TYPED[5]), "{came}");
        assert!(
            past.request.missing.iter().any(|name| name == "X-Api-Key"),
            "{:?}",
            past.request.missing
        );
        person.has_no_secret();
    }

    // Of its folder: the header, and the authentication.
    for of_the_folder in [
        "headers = [{ name = \"X-Api-Key\", value = \"typed-header\" }]",
        "auth = { type = \"api_key\", name = \"X-Team\", value = \"{{kept}}\", in = \"query\" }",
        "auth = { type = \"basic\", username = \"ana\", password = \"{{password}}\" }",
    ] {
        let given = format!(
            "base_url = \"http://127.0.0.1:{}\"\n{of_the_folder}",
            server.port
        );
        let draft = Draft {
            address: "/a".into(),
            ..to(&server, "")
        };
        let (past, _) = person.send(draft, &given, true).await;
        assert_eq!(past.request.address, "/a");
        assert_eq!(past.request.auth, None, "it is still its folder's");
        assert_eq!(past.folder.as_deref(), Some("c"));
        person.has_no_secret();
    }
}

#[tokio::test]
async fn one_that_is_too_short_to_be_found_keeps_nothing_that_came() {
    let person = Person::new();
    let server = telltale().await;
    let bearer = Auth::Bearer {
        token: "q7z".into(),
    };
    // In a variable, and typed in the authentication.
    for (auth, short) in [
        (basic("{{pin}}"), "ana:042"),
        (basic("q7z"), "ana:q7z"),
        (user("q7z", ""), "q7z:"),
        (bearer, "Bearer q7z"),
        (key("q7z", ApiKeyPlace::Header), "q7z"),
        (key("q7z", ApiKeyPlace::Query), "q7z"),
    ] {
        let draft = Draft {
            auth: Some(auth),
            ..to(&server, "/a")
        };
        let (past, came) = person.send(draft, "", true).await;
        assert!(came.contains(short), "{came}");
        assert_eq!(past.body, BodyKept::MayHaveSecret, "{short}");
        let SendState::Done(answer) = past.state else {
            panic!("it ended in another way");
        };
        assert!(answer.head.headers.is_empty() && answer.head.reason.is_empty());
        assert!(answer.body.is_empty());
        person.has_no_secret();
    }
}

/// The server reads the cookie or the header, and answers with only the part that is secret.
#[tokio::test]
async fn a_secret_that_is_a_part_of_what_was_typed_is_not_kept() {
    const PART: &str = "sek-9f8e7d6c5b";
    let person = Person::new();
    let server = server(|mut talk| async move {
        talk.head().await.unwrap();
        talk.answer(&format!("{{\"received\": \"{PART}\"}}")).await;
    })
    .await;
    for (header, value) in [
        ("Cookie", format!("s=ana:{PART}")),
        ("Cookie", format!("p={{\"t\":\"{PART}\"}}; a=1")),
        ("Cookie", format!("p=%7B%22t%22%3A%22{PART}%22%7D")),
        ("X-Api-Key", format!("id=1234, key={PART}")),
        ("Authorization", format!("ApiKey ana:{PART}")),
        (
            "Authorization",
            format!("SharedAccessSignature sr=a.test&sig={PART}&se=1767225600"),
        ),
        ("Cookie", format!("u=ana|{PART}")),
        ("X-Api-Key", format!("ana/{PART}")),
    ] {
        let mut draft = to(&server, "/a");
        draft.headers.push(Row::new(header, value.as_str()));
        let (past, came) = person.send(draft, "", true).await;
        assert!(came.contains(PART));
        assert_eq!(past.body, BodyKept::Whole);
        for file in std::fs::read_dir(person.dir.path().join("api")).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            assert!(!has(&bytes, PART), "{header}: {value}");
        }
    }
}

/// In a header and in a variable with a plain name. The rest of the value is no secret: the server
/// of an address is in most answers.
#[tokio::test]
async fn a_secret_inside_a_value_with_a_plain_name_is_not_kept() {
    const PART: &str = "sek-9f8e7d6c5b";
    let server = server(|mut talk| async move {
        talk.head().await.unwrap();
        talk.answer(&format!("{PART} https://a.test/b")).await;
    })
    .await;
    for value in [
        format!("https://john.doe:1234 {PART}@a.test/x"),
        format!("https://ana maria: {PART}@a.test"),
        format!("https://a.test/?token={PART}&b=1"),
        format!("Server=a.test;Password={PART};b=1"),
        format!("ana:{PART}@a.test"),
        format!("https://a.test/?next=https%3Aana%3A{PART}%40b.test"),
        format!("{{\"a\": \"https://ana:my {PART}@a.test/x\"}}"),
    ] {
        for sent in [value.as_str(), "{{note}}"] {
            // Only a variable gives a server with no scheme: in a header it is an email.
            if sent.starts_with("ana:") {
                continue;
            }
            let person = Person::new();
            let environment = person.dir.path().join("environments/e.toml");
            let mut says = std::fs::read_to_string(&environment).unwrap();
            says.push_str(&format!("\nnote = '{value}'"));
            std::fs::write(&environment, says).unwrap();
            let mut draft = to(&server, "/a");
            draft.headers.push(Row::new("X-Note", sent));
            let (past, came) = person.send(draft, "", true).await;
            assert!(came.contains(PART));
            assert_eq!(past.body, BodyKept::Whole);
            let SendState::Done(answer) = past.state else {
                panic!("it ended in another way");
            };
            let kept = answer.body.bytes(0, 1 << 20).unwrap();
            let kept = String::from_utf8_lossy(&kept).into_owned();
            assert!(kept.contains("https://a.test/b"), "{value}: {kept}");
            for file in std::fs::read_dir(person.dir.path().join("api")).unwrap() {
                let bytes = std::fs::read(file.unwrap().path()).unwrap();
                assert!(!has(&bytes, PART), "{sent}: {value}");
            }
        }
    }
}

#[tokio::test]
async fn an_answer_that_the_person_does_not_keep_is_not_there() {
    let person = Person::new();
    let server = telltale().await;
    let (past, _) = person.send(to(&server, "/a"), "", false).await;
    assert_eq!(past.body, BodyKept::TurnedOff);
    let SendState::Done(answer) = past.state else {
        panic!("it ended in another way");
    };
    assert_eq!(answer.head.status, 200);
    assert!(answer.head.headers.is_empty() && answer.body.is_empty());
    let database = std::fs::read(person.dir.path().join("api/history.db")).unwrap();
    assert!(!has(&database, "x-echo"));
}

#[tokio::test]
async fn a_send_that_failed_says_why_without_its_secrets() {
    let person = Person::new();
    let server = server(|mut talk| async move {
        talk.head().await;
    })
    .await;
    let draft = Draft {
        auth: Some(basic("{{kept}}")),
        ..to(&server, "/a")
    };
    let (past, _) = person.send(draft, "", true).await;
    let SendState::Failed(failure) = past.state else {
        panic!("it ended in another way");
    };
    assert!(matches!(failure.error.problem, SendProblem::Lost { .. }));
    let [listed] = &person.history.list(None, 9).unwrap()[..] else {
        panic!("one was sent");
    };
    assert_eq!(listed.outcome, Outcome::Failed);
    assert_eq!(listed.request.as_deref(), Some("c/r"));
    person.has_no_secret();
}

#[tokio::test]
async fn what_is_kept_can_be_sent_as_it_was_and_is_not_sent_by_seeing_it() {
    let person = Person::new();
    let server = telltale().await;
    let draft = Draft {
        path: [("id".to_owned(), "7".to_owned())].into(),
        headers: vec![Row::new("X-Used", "{{kept}}")],
        auth: Some(basic("{{kept}}")),
        body: Some(Body::Json(Content::Text {
            text: "{\"a\": \"{{password}}\"}".into(),
            variables: true,
        })),
        ..to(&server, "/u/{id}?q=a%20b")
    };
    let (past, _) = person.send(draft.clone(), "", true).await;
    for _ in 0..3 {
        let [listed] = &person.history.list(None, 9).unwrap()[..] else {
            panic!("one was sent");
        };
        person.history.past(listed.id).unwrap().unwrap();
    }
    assert_eq!(server.seen.connections(), 1);
    let kept = past.request;
    assert_eq!(
        (kept.address, kept.path, kept.headers),
        (draft.address, draft.path, draft.headers)
    );
    assert_eq!((kept.auth, kept.body), (draft.auth, draft.body));
    assert!(kept.missing.is_empty() && !kept.without_body);
}

/// The words of a cookie are in many addresses, and the name of a variable can be what it is worth.
#[tokio::test]
async fn what_is_taken_out_changes_nothing_else_of_the_request() {
    let person = Person::new();
    let server = telltale().await;
    let body = Body::Json(Content::Text {
        text: "{\"user\": {\"theme\": \"dark\"}, \"a\": \"{{word}}\"}".into(),
        variables: true,
    });
    for (header, value) in [
        (
            "Cookie",
            "session=9f8e7d6c5b; user=ana1; lang=es; theme=dark",
        ),
        (
            "Authorization",
            "AWS4-HMAC-SHA256 Credential=AKIA1/s3, SignedHeaders=127.0.0.1;user, Signature=0a1b2c",
        ),
        (
            "Authorization",
            "Digest username=\"ana1\", uri=\"/api/user/7\", response=\"6629fae4\"",
        ),
    ] {
        let draft = Draft {
            headers: vec![Row::new(header, value)],
            auth: (header == "Cookie").then(|| basic("{{word}}")),
            body: Some(body.clone()),
            ..to(&server, "/api/user/7?lang=es&view=dark&a={{word}}")
        };
        let (past, _) = person.send(draft.clone(), "", true).await;
        let kept = past.request;
        assert_eq!((kept.address, kept.body), (draft.address, draft.body));
        assert_eq!((kept.auth, kept.missing), (draft.auth, vec![header.into()]));
        assert_eq!(kept.headers[0], Row::new(header, ""));
        let database = std::fs::read(person.dir.path().join("api/history.db")).unwrap();
        for secret in ["9f8e7d6c5b", "0a1b2c", "6629fae4"] {
            assert!(!has(&database, secret), "{secret}");
        }
    }
}

#[test]
fn it_is_only_for_this_person() {
    let dir = tempfile::tempdir().unwrap();
    History::open(dir.path()).unwrap();
    let file: &Path = &dir.path().join("api/history.db");
    assert!(file.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = file.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
    }
}

/// What is kept has its secrets taken out where they are whole: one that the server says in
/// pieces, one in each event, is whole again once they are joined.
#[tokio::test]
async fn a_stream_is_kept_as_its_events_and_what_they_say_is_not_joined() {
    let server = server(|mut talk| async move {
        talk.head().await;
        let (first, last) = PLAIN.split_at(7);
        let say = |text: &str| {
            format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}}}}]}}\n\n")
        };
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n";
        let whole = format!("event: whole\ndata: it is {PLAIN}\n\n");
        talk.write(format!("{head}{whole}{}{}", say(first), say(last)))
            .await;
    })
    .await;
    let person = Person::new();
    let mut draft = to(&server, "/chat");
    draft.headers.push(Row::new("X-Password", "{{password}}"));
    let (past, came) = person.send(draft, "", true).await;
    assert!(came.contains(PLAIN), "the server says it");
    let SendState::Done(answer) = past.state else {
        panic!("{:?}", past.state);
    };
    let events = answer.events.as_ref().unwrap();
    assert_eq!(events.sizes().count, 3);
    assert!(events.joined().is_none());
    let rows = events.window(0, 10).unwrap();
    assert!(
        rows[0].text.starts_with("whole  it is "),
        "{:?}",
        rows[0].text
    );
    assert!(rows.iter().all(|row| !row.text.contains(PLAIN)));
    person.has_no_secret();
}

/// The body goes with other line ends, and a server can say it with others too.
#[tokio::test]
async fn a_secret_of_several_lines_is_not_kept_however_they_end() {
    let person = Person::new();
    for ends in ["\n", "\r\n"] {
        let server = server(move |mut talk| async move {
            let head = talk.head().await.unwrap();
            let length = head.iter().find_map(|line| {
                let (name, value) = line.split_once(": ")?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.parse().unwrap())
            });
            let body = String::from_utf8(talk.body(length.unwrap()).await).unwrap();
            let body = body.replace("\r\n", "\n").replace('\n', ends);
            let said = serde_json::json!({ "body": body });
            talk.answer(&format!("{said}\n{body}")).await;
        })
        .await;
        let draft = Draft {
            body: Some(Body::Text(Content::Text {
                text: "{{lines}}".into(),
                variables: true,
            })),
            ..to(&server, "/a")
        };
        let (past, came) = person.send(draft, "", true).await;
        assert!(came.contains("l1ne-two of it"), "{came}");
        assert_eq!(past.body, BodyKept::Whole);
        for file in std::fs::read_dir(person.dir.path().join("api")).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            for line in ["l1ne-one of it", "l1ne-two of it"] {
                assert!(!has(&bytes, line), "{line} is there");
            }
        }
    }
}

/// Only the start of an answer is kept, and with it only the start of the secret.
#[tokio::test]
async fn a_secret_that_goes_past_what_is_kept_of_an_answer_leaves_none_of_it() {
    for write in [
        |secret: &str| secret.to_owned(),
        in_json,
        |secret: &str| url::form_urlencoded::byte_serialize(secret.as_bytes()).collect(),
        |secret: &str| STANDARD.encode(secret),
    ] {
        let person = Person::new();
        let said = write(&long());
        let start = said[..40].to_owned();
        let answer = format!("before {said}");
        let server = server(move |mut talk| {
            let answer = answer.clone();
            async move {
                talk.head().await.unwrap();
                talk.answer(&answer).await;
            }
        })
        .await;
        // It is sent as the name of nobody: the server has it from before.
        let mut draft = to(&server, "/a");
        draft.auth = Some(Auth::ApiKey {
            name: "a".into(),
            value: "{{long}}".into(),
            place: ApiKeyPlace::Header,
        });
        let (past, came) = person.send(draft, "", true).await;
        assert!(came.contains(&start));
        let SendState::Done(answer) = past.state else {
            panic!("it ended in another way");
        };
        let kept = String::from_utf8(answer.body.bytes(0, 1 << 20).unwrap()).unwrap();
        assert!(!kept.contains(&start), "{}", &kept[..80]);
        assert_eq!(past.body, BodyKept::Start);
        for file in std::fs::read_dir(person.dir.path().join("api")).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            assert!(!has(&bytes, &start), "{start} is there");
        }
    }
}

/// Nothing says that the variable is a secret but where it is used, and the server says it alone.
#[tokio::test]
async fn what_a_variable_has_is_not_kept_when_it_is_used_as_a_secret() {
    const USED: &str = "us3d&as-a-s3cret";
    let server = server(move |mut talk| async move {
        talk.head().await.unwrap();
        talk.answer(&format!("{USED} is not the one")).await;
    })
    .await;
    let json = Content::Text {
        text: "{\"password\": \"{{used}}\"}".into(),
        variables: true,
    };
    let in_path = Draft {
        path: [("token".to_owned(), "{{used}}".to_owned())].into(),
        ..to(&server, "/a/{token}")
    };
    let in_header = Draft {
        headers: vec![Row::new("X-Api-Key", "{{used}}")],
        ..to(&server, "/a")
    };
    let in_body = Draft {
        body: Some(Body::Json(json)),
        ..to(&server, "/a")
    };
    for draft in [
        in_path,
        in_header,
        in_body,
        to(&server, "/a?token={{used}}"),
    ] {
        let person = Person::new();
        let (past, came) = person.send(draft, "", true).await;
        assert!(came.contains(USED), "{came}");
        assert_eq!(past.body, BodyKept::Whole);
        for file in std::fs::read_dir(person.dir.path().join("api")).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            for part in USED.split('&') {
                assert!(!has(&bytes, part), "{part} is there");
            }
        }
    }
}

/// The same of one that has a `/`, a `?` or a `#`, as a password in base64: no address has them
/// before its `@`.
#[tokio::test]
async fn a_password_that_a_variable_gives_to_an_address_is_not_kept_whatever_its_signs() {
    for sign in ["/", "?", "#", "&", "\""] {
        let (start, end) = ("st4rt-of-it", "3nd-of-it");
        let value = format!("{start}{sign}{end}");
        let said = value.clone();
        let server = server(move |mut talk| {
            let said = said.clone();
            async move {
                talk.head().await.unwrap();
                talk.answer(&format!("{said} is not the one")).await;
            }
        })
        .await;
        for dsn in ["postgres://app:{{db}}@h/x", "postgres://{{who}}:{{db}}@h/x"] {
            let json = Content::Text {
                text: format!("{{\"dsn\": \"{dsn}\", \"a\": \"{{{{who}}}}\"}}"),
                variables: true,
            };
            let in_header = Draft {
                headers: vec![Row::new("X-Dsn", dsn)],
                ..to(&server, "/a")
            };
            let in_body = Draft {
                body: Some(Body::Json(json)),
                ..to(&server, "/a")
            };
            for (draft, given) in [
                (in_header, String::new()),
                (in_body, String::new()),
                // Its folder gives it.
                (
                    Draft {
                        address: "/a".into(),
                        ..to(&server, "")
                    },
                    format!(
                        "base_url = \"http://127.0.0.1:{}\"\n\
                         headers = [{{ name = \"X-Dsn\", value = \"{dsn}\" }}]",
                        server.port
                    ),
                ),
            ] {
                let person = Person::new();
                let file = person.dir.path().join("environments/e.toml");
                let mut environment = std::fs::read_to_string(&file).unwrap();
                environment += &format!("\ndb = \"{}\"\nwho = \"postgres\"", in_json(&value));
                std::fs::write(&file, environment).unwrap();
                let (past, came) = person.send(draft, &given, true).await;
                assert!(came.contains(&value), "{came}");
                assert_eq!(past.body, BodyKept::Whole);
                // It can be sent again: only what was written there and may be a secret is missing.
                let is_left = past.request.missing.is_empty();
                assert_eq!(is_left, !dsn.contains("app:") || !given.is_empty());
                if let Some(Body::Json(Content::Text { text, .. })) = &past.request.body
                    && is_left
                {
                    assert!(text.contains(dsn), "{text}");
                }
                for file in std::fs::read_dir(person.dir.path().join("api")).unwrap() {
                    let bytes = std::fs::read(file.unwrap().path()).unwrap();
                    for half in [start, end] {
                        assert!(!has(&bytes, half), "{half} is there: {value} in {dsn}");
                    }
                }
            }
        }
    }
}

/// What is beside it in a JSON of one line is no secret, whatever variable has no quotes there: all
/// that the server says but the password is kept.
#[tokio::test]
async fn what_is_beside_a_password_in_a_json_is_kept() {
    const VALUE: &str = "q7/st4rt+of=it";
    let says = |db: &str| {
        format!(
            "{{\"id\": 7, \"server\": \"api.b.test\", \"next\": \"https://api.b.test/users\", \
             \"limit\": 20, \"region\": \"eu-west-1\", \"db\": \"{db}\"}}"
        )
    };
    let said = says(VALUE);
    let server = server(move |mut talk| {
        let said = said.clone();
        async move {
            talk.head().await.unwrap();
            talk.answer(&said).await;
        }
    })
    .await;
    let json = "{\"token\": \"{{db}}\", \"limit\": {{page}}, \"url\": \"https://{{host}}/users\", \
                \"server\": \"{{host}}\", \"region\": \"{{region}}\"}";
    let text = Body::Json(Content::Text {
        text: json.into(),
        variables: true,
    });
    let form = Body::Form {
        fields: vec![Row::new("filter", json)],
    };
    for body in [text, form] {
        let person = Person::new();
        let file = person.dir.path().join("environments/e.toml");
        let mut environment = std::fs::read_to_string(&file).unwrap();
        environment += &format!(
            "\ndb = \"{VALUE}\"\npage = \"20\"\nhost = \"api.b.test\"\nregion = \"eu-west-1\""
        );
        std::fs::write(&file, environment).unwrap();
        let draft = Draft {
            body: Some(body.clone()),
            ..to(&server, "/a")
        };
        let (past, _) = person.send(draft, "", true).await;
        let SendState::Done(answer) = &past.state else {
            panic!("{:?}", past.state);
        };
        let kept = answer.body.bytes(0, 1 << 20).unwrap();
        assert_eq!(String::from_utf8(kept).unwrap(), says("***"), "{body:?}");
        assert_eq!(past.request.body, Some(body));
    }
}

/// The same of a variable that is the whole address, or all its query, with a secret in it.
#[tokio::test]
async fn a_secret_in_an_address_that_a_variable_has_is_not_kept() {
    const USED: &str = "us3d+in/the=address";
    let server = server(move |mut talk| async move {
        talk.head().await.unwrap();
        talk.answer(&format!("{USED} is not the one")).await;
    })
    .await;
    let start = to(&server, "").address;
    for (value, address) in [
        (format!("{start}/a?token={USED}"), "{{whole}}".to_owned()),
        (
            format!("{start}/a?b=c&token={USED}#d"),
            "{{whole}}".to_owned(),
        ),
        (format!("token={USED}"), format!("{start}/a?{{{{whole}}}}")),
        (format!("a?token={USED}"), format!("{start}/{{{{whole}}}}")),
    ] {
        let person = Person::new();
        let file = person.dir.path().join("environments/e.toml");
        let said = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, format!("{said}\nwhole = \"{value}\"")).unwrap();
        let draft = Draft {
            address: address.clone(),
            ..to(&server, "/")
        };
        let (past, came) = person.send(draft, "", true).await;
        assert!(came.contains(USED), "{came}");
        assert_eq!(past.body, BodyKept::Whole);
        for file in std::fs::read_dir(person.dir.path().join("api")).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            let there = has(&bytes, USED);
            assert!(!there, "{value} in {address} is there");
        }
    }
}
