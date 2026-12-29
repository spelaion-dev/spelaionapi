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
                 long = {{ secret = \"env:LONG\" }}"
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

/// The words of a cookie of 4 KB, which nobody else says.
fn words_of(cookie: usize) -> Vec<String> {
    let mut words = Vec::new();
    let mut len = 0;
    while len < 4_000 {
        let number = (cookie * 1_000 + words.len() + 1) as u64;
        let word = format!("w{:016x}", number.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let word = word[..6 + words.len() % 8].to_owned();
        len += word.len() + 1;
        words.push(word);
    }
    words
}

/// `/30/5`: gives thirty cookies in five redirects, some in each one, and then answers with every
/// word of the cookies that it is sent.
async fn generous() -> Server {
    server(|mut talk| async move {
        while let Some(head) = talk.head().await {
            let asked = head[0].split(' ').nth(1).unwrap();
            let mut numbers = asked.split('/').skip(1).map(|one| one.parse().unwrap());
            let (gives, left): (usize, usize) = (numbers.next().unwrap(), numbers.next().unwrap());
            if left == 0 {
                let cookies = head.iter().find_map(|line| line.split_once("ookie: "));
                let cookies = cookies.unwrap().1;
                let words = cookies.split(';').flat_map(|one| {
                    let (_, value) = one.split_once('=').unwrap();
                    value.split(':')
                });
                let words: Vec<&str> = words.collect();
                let said: String = words.iter().map(|word| format!("got {word}\n")).collect();
                talk.write(format!(
                    "HTTP/1.1 200 {}\r\nX-Echo: {}\r\nContent-Length: {}\r\n\r\n{said}",
                    words[0],
                    words[1..4].join(" "),
                    said.len()
                ))
                .await;
                continue;
            }
            let rest = gives - gives.div_ceil(left);
            let given: String = (rest..gives)
                .map(|one| format!("Set-Cookie: c{one}={}; Path=/\r\n", words_of(one).join(":")))
                .collect();
            let next = format!("/{rest}/{}", left - 1);
            talk.write(format!(
                "HTTP/1.1 302 Found\r\nLocation: {next}\r\n{given}Content-Length: 0\r\n\r\n"
            ))
            .await;
        }
    })
    .await
}

#[tokio::test]
async fn large_cookies_are_not_kept_nor_keep_the_history_busy() {
    let server = generous().await;
    // The ones that were given before go again after each redirect, and count once.
    for (path, cookies, is_kept) in [("/10/6", 10, true), ("/100/4", 100, false)] {
        let person = Person::new();
        let start = std::time::Instant::now();
        let (past, came) = person.send(to(&server, path), "", true).await;
        // One text after another, it took minutes.
        assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
        let words: Vec<String> = (0..cookies).flat_map(words_of).collect();
        assert_eq!(came.lines().count(), words.len(), "not all of them came");
        let SendState::Done(answer) = past.state else {
            panic!("it ended in another way");
        };
        let head = &answer.head;
        if is_kept {
            let kept = String::from_utf8(answer.body.bytes(0, 1 << 20).unwrap()).unwrap();
            assert_eq!(kept, "got ***\n".repeat(words.len()));
            assert_eq!(past.body, BodyKept::Whole);
            assert_eq!(answer.hops.len(), 6);
            assert_eq!(head.reason, "***");
            let echo = head.headers.iter().find(|(name, _)| name == "x-echo");
            assert_eq!(echo.unwrap().1, "*** *** ***");
        } else {
            assert_eq!(past.body, BodyKept::MayHaveSecret);
            assert!(head.headers.is_empty() && head.reason.is_empty());
            assert!(answer.body.is_empty() && answer.hops.is_empty());
        }
        for file in std::fs::read_dir(person.dir.path().join("api")).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            for word in words.iter().step_by(words.len() / 60) {
                assert!(!has(&bytes, word), "{word} is there");
            }
        }
    }
}

/// Its body usually has the address too.
#[tokio::test]
async fn nor_is_the_long_code_of_a_redirect_that_was_not_followed() {
    let server = server(|mut talk| async move {
        let head = talk.head().await.unwrap();
        let many: usize = head[0].split(['/', ' ']).nth(2).unwrap().parse().unwrap();
        let words: Vec<String> = (0..many).flat_map(words_of).collect();
        let said: String = words.iter().map(|word| format!("got {word}\n")).collect();
        talk.write(format!(
            "HTTP/1.1 302 Found\r\nLocation: https://a.test/?a={}\r\nX-Echo: {}\r\n\
             Content-Length: {}\r\n\r\n{said}",
            words.join(":"),
            words[0],
            said.len()
        ))
        .await;
    })
    .await;
    for (many, is_kept) in [(2, true), (20, false)] {
        let person = Person::new();
        let mut draft = to(&server, &format!("/{many}"));
        draft.options.follow_redirects = Some(false);
        let (past, came) = person.send(draft, "", true).await;
        let words: Vec<String> = (0..many).flat_map(words_of).collect();
        assert!(came.contains(words.last().unwrap()));
        let SendState::Done(answer) = past.state else {
            panic!("it ended in another way");
        };
        let kept = String::from_utf8(answer.body.bytes(0, 1 << 20).unwrap()).unwrap();
        if is_kept {
            assert_eq!(kept, "got ***\n".repeat(words.len()));
        } else {
            assert_eq!(past.body, BodyKept::MayHaveSecret);
            assert!(answer.head.headers.is_empty() && kept.is_empty());
        }
        for file in std::fs::read_dir(person.dir.path().join("api")).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            for word in words.iter().step_by(words.len() / 60) {
                assert!(!has(&bytes, word), "{word} is there");
            }
        }
    }
}

/// The address that it was sent on to has one of the cookies in it, and then nothing answers.
#[tokio::test]
async fn nor_does_a_send_that_failed_tell_them() {
    let server = server(|mut talk| async move {
        let head = talk.head().await.unwrap();
        if head.iter().any(|line| line.contains("ookie: ")) {
            return;
        }
        let many: usize = head[0].split(['/', ' ']).nth(2).unwrap().parse().unwrap();
        let given: String = (0..many)
            .map(|one| format!("Set-Cookie: c{one}={}\r\n", words_of(one).join(":")))
            .collect();
        let next = &words_of(0)[9];
        talk.write(format!(
            "HTTP/1.1 302 Found\r\nLocation: /of/{next}\r\n{given}Content-Length: 0\r\n\
             Connection: close\r\n\r\n"
        ))
        .await;
    })
    .await;
    for (many, is_kept) in [(3, true), (25, false)] {
        let person = Person::new();
        let (past, _) = person
            .send(to(&server, &format!("/{many}")), "", true)
            .await;
        let SendState::Failed(failure) = past.state else {
            panic!("it ended in another way");
        };
        if is_kept {
            let [hop] = &failure.hops[..] else {
                panic!("it was sent on once");
            };
            assert!(hop.address.ends_with("/of/***"), "{}", hop.address);
        } else {
            assert!(failure.hops.is_empty());
        }
        let word = &words_of(0)[9];
        for file in std::fs::read_dir(person.dir.path().join("api")).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            assert!(!has(&bytes, word), "{word} is there");
        }
    }
}
