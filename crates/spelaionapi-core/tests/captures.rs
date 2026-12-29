//! What a request takes of its answer for the ones after it, from what a tab has to what reaches
//! each server. And what tries to get around it: to say where a secret goes, to be read as
//! another variable, to go to another environment, and to be left written somewhere.

mod servers;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use servers::*;
use spelaion_files::FileOf;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::captures::{CaptureResult, NotTaken};
use spelaionapi_core::collections::{
    Auth, Body, Capture, CaptureFrom, CollectionsFolder, Content, Edited, NamedCapture, Part,
    Request, RequestProblem, Row,
};
use spelaionapi_core::environments::{
    EnvironmentsFolder, NotSent, RequestOf, SavedRequest, Shown, Step, Unsent, ValueError,
};
use spelaionapi_core::history::History;
use spelaionapi_core::send::{
    Answer, Client, Cut, Draft, DraftProblem, NotFollowed, OutgoingProblem, SendState,
};
use spelaionapi_core::trust::TrustedFolders;

/// What the server makes, with nothing that says that it is a secret.
const TOKEN: &str = "winter-Harbour-42";
/// Of the environment.
const KEPT: &str = "s3cr3t-of-the-environment";

/// The address of `path` in `server`.
fn at(server: &Server, path: &str) -> String {
    format!("http://127.0.0.1:{}{path}", server.port)
}

/// What a server says to each path, from the first that is asked, and all that it was sent.
#[derive(Clone, Default)]
struct Script {
    says: Arc<Mutex<BTreeMap<String, String>>>,
    heard: Arc<Mutex<Vec<String>>>,
}

impl Script {
    /// `head` has the status and what comes after it, with no end of line at its end.
    fn says(&self, path: &str, head: &str, body: &str) {
        let answer = format!(
            "HTTP/1.1 {head}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        self.says.lock().unwrap().insert(path.to_owned(), answer);
    }

    /// The answer has the session in a header and in what comes, and `more` bytes that it says
    /// that are to come and do not.
    fn stream(&self, path: &str, session: &str, more: usize) {
        let body = format!("data: the session is {session}\n\n");
        let answer = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nX-Session: {session}\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len() + more
        );
        self.says.lock().unwrap().insert(path.to_owned(), answer);
    }

    fn json(&self, path: &str, body: &str) {
        self.says(path, "200 OK\r\nContent-Type: application/json", body);
    }

    fn heard(&self) -> Vec<String> {
        self.heard.lock().unwrap().clone()
    }

    fn last(&self) -> String {
        self.heard().pop().expect("it was sent something")
    }
}

async fn scripted() -> (Server, Script) {
    let script = Script::default();
    let ours = script.clone();
    let server = server(move |mut talk| {
        let ours = ours.clone();
        async move {
            while let Some(head) = talk.head().await {
                let length = head.iter().find_map(|line| {
                    let (name, value) = line.split_once(": ")?;
                    let is_length = name.eq_ignore_ascii_case("content-length");
                    is_length.then(|| value.parse().unwrap())
                });
                let body = String::from_utf8(talk.body(length.unwrap_or(0)).await).unwrap();
                // The names of the headers in lower case.
                let told: Vec<_> = head
                    .iter()
                    .map(|line| match line.split_once(": ") {
                        Some((name, value)) => format!("{}: {value}", name.to_lowercase()),
                        None => line.clone(),
                    })
                    .collect();
                let whole = format!("{}\n\n{body}", told.join("\n"));
                ours.heard.lock().unwrap().push(whole);
                let path = head[0].split([' ', '?']).nth(1).unwrap();
                let says = ours.says.lock().unwrap().get(path).cloned();
                match says {
                    // Nothing comes back.
                    Some(says) if says.is_empty() => return,
                    Some(says) => {
                        talk.write(says).await;
                        if path.ends_with("/cut") {
                            return;
                        }
                    }
                    None => talk.answer("ok").await,
                }
            }
        }
    })
    .await;
    (server, script)
}

struct Person {
    dir: tempfile::TempDir,
    client: Client,
}

/// What a tab sends, and from where.
#[derive(Clone, Default)]
struct Tab {
    draft: Draft,
    environment: Option<String>,
    /// Of the person, what `_folder.toml` says.
    folder: Option<String>,
}

impl Tab {
    fn get(address: impl Into<String>) -> Self {
        Self {
            draft: Draft {
                method: "GET".into(),
                address: address.into(),
                ..Draft::default()
            },
            environment: Some("e".into()),
            folder: None,
        }
    }

    fn with(mut self, change: impl FnOnce(&mut Draft)) -> Self {
        change(&mut self.draft);
        self
    }

    fn header(self, name: &str, value: &str) -> Self {
        self.with(|draft| draft.headers.push(Row::new(name, value)))
    }

    fn takes(self, name: &str, capture: Capture) -> Self {
        self.with(|draft| {
            let name = name.into();
            draft.capture.push(NamedCapture {
                name,
                says: capture,
            });
        })
    }

    fn within(self, environment: Option<&str>) -> Self {
        Self {
            environment: environment.map(str::to_owned),
            ..self
        }
    }

    fn inside(self, folder: impl Into<String>) -> Self {
        Self {
            folder: Some(folder.into()),
            ..self
        }
    }
}

fn json(at: &str) -> Capture {
    Capture::new(CaptureFrom::Json { at: at.into() })
}

fn secret(capture: Capture) -> Capture {
    Capture {
        secret: true,
        ..capture
    }
}

impl Person {
    fn new() -> Self {
        let person = Self {
            dir: tempfile::tempdir().unwrap(),
            client: Client::new(),
        };
        person.environment("e", "");
        person.environment("other", "");
        person
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.dir.path().join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, format!("schema_version = 1\n{text}")).unwrap();
    }

    fn environment(&self, id: &str, says: &str) {
        let text = format!("{says}\n[variables]\nkept = {{ secret = \"env:KEPT\" }}\nx = \"1\"\n");
        self.write(&format!("environments/{id}.toml"), &text);
    }

    fn unsent(&self, tab: Tab) -> Unsent {
        let given = tab.folder.map(|says| {
            self.write("apis/c/_folder.toml", &says);
            let files = CollectionsFolder::new(self.dir.path(), FileOf::Person);
            files.given_in("c").unwrap()
        });
        let environments = EnvironmentsFolder::personal(self.dir.path());
        Unsent {
            draft: tab.draft,
            given,
            environment: tab.environment.map(|id| environments.open(&id).unwrap()),
            request: RequestOf::New,
            trusted: None,
            captures: self.client.captures(),
        }
    }

    async fn end(&self, tab: Tab) -> SendState {
        self.sent(self.unsent(tab)).await
    }

    /// Sends it and keeps it in the history.
    async fn sent(&self, unsent: Unsent) -> SendState {
        let step = unsent.prepare(&sources()).unwrap();
        let Step::Ready(ready) = step else {
            panic!("{step:?}");
        };
        let (mut sending, trace) = ready.send(&self.client);
        let state = end(&mut sending).await;
        let history = History::open(self.dir.path()).unwrap();
        history.keep(&trace, &state, true).unwrap();
        state
    }

    async fn send(&self, tab: Tab) -> Arc<Answer> {
        done(self.end(tab).await)
    }

    fn refused(&self, tab: Tab) -> NotSent {
        refused(self.unsent(tab))
    }

    /// What `name` is worth where `tab` would be sent, as it can be shown.
    fn shown(&self, tab: Tab, name: &str) -> Shown {
        let all = self.unsent(tab).variables(&sources()).unwrap();
        let mut all = all.into_iter();
        all.find(|(own, _)| own == name).expect("it uses it").1
    }

    /// The files where the history wrote `text`, in any way that it can be written.
    fn history_has(&self, text: &str) -> bool {
        let ways = [
            text.to_owned(),
            STANDARD.encode(text),
            url::form_urlencoded::byte_serialize(text.as_bytes()).collect(),
        ];
        let files = std::fs::read_dir(self.dir.path().join("api")).unwrap();
        files.into_iter().any(|file| {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            ways.iter().any(|way| {
                let mut windows = bytes.windows(way.len());
                windows.any(|one| one.eq_ignore_ascii_case(way.as_bytes()))
            })
        })
    }
}

fn sources() -> SecretSources {
    SecretSources {
        environment: Arc::new(|name| (name == "KEPT").then(|| KEPT.to_owned())),
        ..SecretSources::system()
    }
}

#[track_caller]
fn done(state: SendState) -> Arc<Answer> {
    match state {
        SendState::Done(answer) => answer,
        other => panic!("{other:?}"),
    }
}

#[track_caller]
fn refused(unsent: Unsent) -> NotSent {
    let error = unsent.prepare(&sources()).map(|_| ()).unwrap_err();
    let told = format!("{error} {error:?}");
    assert!(!told.contains(TOKEN) && !told.contains(KEPT), "{told}");
    error
}

#[track_caller]
fn why(result: &CaptureResult) -> &NotTaken {
    result.took.as_ref().expect_err("it found something")
}

fn no_value(name: &str) -> NotSent {
    NotSent::Draft(DraftProblem::Variable { name: name.into() })
}

/// Has `name` taken from an answer, as `capture` says.
async fn after_a_login(name: &str, capture: Capture) -> (Person, Server, Script) {
    let (server, script) = scripted().await;
    script.json(
        "/login",
        &format!(r#"{{"data": {{"it": "{TOKEN}"}}, "id": 7}}"#),
    );
    let person = Person::new();
    let answer = person
        .send(Tab::get(at(&server, "/login")).takes(name, capture))
        .await;
    assert!(answer.captures[0].took.is_ok(), "{:?}", answer.captures);
    (person, server, script)
}

#[tokio::test]
async fn a_login_feeds_the_next_one() {
    let (server, script) = scripted().await;
    script.says(
        "/login",
        "201 Created\r\nContent-Type: application/json\r\nX-Request-Id: r-1\r\n\
         Set-Cookie: flavour=c-2; Path=/nowhere",
        r#"{"token": "t-3", "user": {"id": 40000000000000000001}}"#,
    );
    let person = Person::new();
    let on = |from| Capture::new(from);
    let login = Tab::get(at(&server, "/login"))
        .takes("token", secret(json("$.token")))
        .takes("user", json("$.user.id"))
        .takes(
            "trace",
            on(CaptureFrom::Header {
                at: "x-request-id".into(),
            }),
        )
        .takes(
            "flavour",
            on(CaptureFrom::Cookie {
                at: "flavour".into(),
            }),
        )
        .takes("status", on(CaptureFrom::Status));
    let answer = person.send(login).await;
    let told: Vec<_> = answer
        .captures
        .iter()
        .map(|one| {
            let took = one.took.as_ref().unwrap();
            (&*one.name, took.text.as_deref(), took.found)
        })
        .collect();
    assert_eq!(
        told,
        [
            // A secret.
            ("token", None, 1),
            ("user", Some("40000000000000000001"), 1),
            ("trace", Some("r-1"), 1),
            ("flavour", Some("c-2"), 1),
            ("status", Some("201"), 1),
        ]
    );

    let next = Tab::get(at(&server, "/users/{{user}}?from={{trace}}"))
        .header("X-Session", "{{flavour}}-{{status}}")
        .with(|draft| {
            draft.auth = Some(Auth::Bearer {
                token: "{{token}}".into(),
            });
        });
    person.send(next).await;
    let heard = script.last();
    for says in [
        "GET /users/40000000000000000001?from=r-1 ",
        "\nx-session: c-2-201\n",
        "\nauthorization: Bearer t-3",
    ] {
        assert!(heard.contains(says), "{says} is not in {heard}");
    }
}

#[tokio::test]
async fn what_is_not_there_is_said_and_the_next_one_does_not_go() {
    let (person, server, script) = after_a_login("it", json("$.data.it")).await;
    // With what it took before, it would go with something else's.
    script.json("/login", r#"{"error": "no"}"#);
    let again = Tab::get(at(&server, "/login")).takes("it", json("$.data.it"));
    let answer = person.send(again).await;
    assert_eq!(why(&answer.captures[0]), &NotTaken::NotThere);

    let sent = script.heard().len();
    let next = Tab::get(at(&server, "/next")).header("X-It", "{{it}}");
    assert_eq!(
        person.refused(next.clone()),
        NotSent::Value(ValueError::NotCaptured {
            name: "it".into(),
            why: NotTaken::NotThere
        })
    );
    assert_eq!(script.heard().len(), sent);
    let shown = person.shown(next, "it");
    assert!(
        matches!(&shown, Shown::NotCaptured { why, .. } if *why == NotTaken::NotThere),
        "{shown:?}"
    );
}

/// Not even one that the environment has of that name: a login that fails would send another's.
#[tokio::test]
async fn what_is_not_there_is_not_taken_from_the_environment() {
    let (server, script) = scripted().await;
    script.json("/login", "{}");
    let person = Person::new();
    let login = Tab::get(at(&server, "/login")).takes("x", json("$.x"));
    person.send(login).await;
    let next = Tab::get(at(&server, "/{{x}}"));
    let NotSent::Value(ValueError::NotCaptured { name, .. }) = person.refused(next) else {
        panic!("it was sent with the environment's");
    };
    assert_eq!(name, "x");
}

#[tokio::test]
async fn a_send_with_no_answer_changes_nothing() {
    let (person, server, script) = after_a_login("it", json("$.data.it")).await;
    script
        .says
        .lock()
        .unwrap()
        .insert("/login".into(), String::new());
    let again = Tab::get(at(&server, "/login")).takes("it", json("$.data.it"));
    let state = person.end(again).await;
    assert!(matches!(state, SendState::Failed(_)), "{state:?}");
    person
        .send(Tab::get(at(&server, "/next")).header("X-It", "{{it}}"))
        .await;
    assert!(script.last().contains(TOKEN));
}

/// Where the page could show only one of the two.
/// One that comes as it is made is here once the server ends it. One that is cut, or that the
/// person stops, is shown with what had come, which is not the whole answer.
#[tokio::test]
async fn of_a_stream_it_is_taken_once_it_ends() {
    let (server, script) = scripted().await;
    let person = Person::new();
    let takes = |path| {
        let at = at(&server, path);
        let header = CaptureFrom::Header {
            at: "X-Session".into(),
        };
        let body = Capture {
            matches: Some("the session is (.+)".into()),
            ..Capture::new(CaptureFrom::Body)
        };
        Tab::get(at)
            .takes("a", Capture::new(header))
            .takes("b", secret(body))
    };
    let next = Tab::get(at(&server, "/next")).header("X-It", "{{a}} {{b}}");

    script.stream("/events", "one", 0);
    let answer = person.send(takes("/events")).await;
    assert!(answer.events.is_some() && answer.cut.is_none());
    let took: Vec<_> = answer.captures.iter().map(|one| one.took.is_ok()).collect();
    assert_eq!(took, [true, true]);
    person.send(next.clone()).await;
    assert!(script.last().contains("\nx-it: one one\n"));

    script.stream("/cut", "two", 100);
    let answer = person.send(takes("/cut")).await;
    assert!(matches!(answer.cut, Some(Cut::Failed(_))));
    assert_eq!(answer.captures, []);

    script.stream("/events", "three", 100);
    let unsent = person.unsent(takes("/events"));
    let Step::Ready(ready) = unsent.prepare(&sources()).unwrap() else {
        panic!("it asks nothing");
    };
    let (mut sending, _) = ready.send(&person.client);
    let came = |state: &SendState| match state {
        SendState::Downloading {
            events: Some(events),
            ..
        } => events.sizes().count == 1,
        _ => false,
    };
    let mut states = sending.states();
    let come = states.wait_for(came);
    let come = tokio::time::timeout(Duration::from_secs(10), come).await;
    drop(come.expect("it is told").unwrap());
    sending.cancel();
    let answer = done(sending.ended().await);
    assert_eq!(answer.cut, Some(Cut::Stopped));
    assert_eq!(answer.captures, []);

    person.send(next).await;
    assert!(script.last().contains("\nx-it: one one\n"));
}

#[tokio::test]
async fn two_for_the_same_variable_are_not_sent() {
    let (server, script) = scripted().await;
    let person = Person::new();
    let twice = Tab::get(at(&server, "/login"))
        .takes("it", json("$.a"))
        .takes("other", json("$.a"))
        .takes("it", json("$.b"));
    let name = "it".into();
    assert_eq!(
        person.refused(twice),
        NotSent::Draft(DraftProblem::CapturedTwice { name })
    );
    assert!(script.heard().is_empty());
}

/// In a path it is one part of it, whatever a server says: it never goes up to another folder.
#[tokio::test]
async fn it_does_not_leave_the_folder_of_the_address() {
    for value in ["..", ".", "%2e%2E", ".%2e"] {
        let (server, script) = scripted().await;
        script.json("/login", &format!(r#"{{"id": "{value}"}}"#));
        let person = Person::new();
        let login = Tab::get(at(&server, "/login")).takes("id", json("$.id"));
        person.send(login).await;
        let next = |address: &str| Tab::get(at(&server, address));
        let in_braces = next("/users/{id}/orders").with(|draft| {
            draft.path.insert("id".into(), "{{id}}".into());
        });
        for tab in [next("/users/{{id}}/orders"), in_braces] {
            match person.unsent(tab.clone()).prepare(&sources()) {
                Err(NotSent::Draft(DraftProblem::Path(_))) => {}
                Err(other) => panic!("{value}: {other:?}"),
                Ok(_) => {
                    person.send(tab).await;
                    let heard = script.last();
                    let asked = heard.lines().next().unwrap().to_owned();
                    // What was a `%` is one, and names nothing.
                    let escaped = value.replace('%', "%25");
                    assert!(value.contains('%'), "{value}: {asked}");
                    assert!(
                        asked.contains(&format!("/users/{escaped}/orders")),
                        "{value}: {asked}"
                    );
                }
            }
        }
    }
}

#[tokio::test]
async fn it_is_of_its_environment_alone() {
    let (person, server, script) = after_a_login("it", json("$.data.it")).await;
    let next = Tab::get(at(&server, "/next")).header("X-It", "{{it}}");
    let sent = script.heard().len();
    for environment in [Some("other"), None] {
        let there = next.clone().within(environment);
        assert_eq!(person.refused(there.clone()), no_value("it"));
        assert_eq!(person.shown(there, "it"), Shown::None);
    }
    assert_eq!(script.heard().len(), sent);

    // And what is taken in none is for what is sent in none.
    let login = Tab::get(at(&server, "/login")).takes("own", json("$.id"));
    person.send(login.within(None)).await;
    let next = Tab::get(at(&server, "/next")).header("X-Own", "{{own}}");
    assert_eq!(person.refused(next.clone()), no_value("own"));
    person.send(next.within(None)).await;
    assert!(script.last().contains("\nx-own: 7\n"));
}

/// One that is made again with the name of another that was deleted has nothing of it, not even
/// what was on its way.
#[tokio::test]
async fn it_goes_with_its_environment() {
    let (person, server, _script) = after_a_login("it", json("$.data.it")).await;
    let key = Some(EnvironmentsFolder::personal(person.dir.path()).key("e"));
    let login = Tab::get(at(&server, "/login")).takes("late", json("$.data.it"));
    let step = person.unsent(login).prepare(&sources()).unwrap();
    person.client.captures().clear(&key);
    let Step::Ready(ready) = step else {
        panic!("{step:?}");
    };
    done(end(&mut ready.send(&person.client).0).await);
    for name in ["it", "late"] {
        let next = Tab::get(at(&server, "/next")).header("X-It", &format!("{{{{{name}}}}}"));
        assert_eq!(person.refused(next), no_value(name));
    }
}

#[tokio::test]
async fn one_that_is_forgotten_leaves_the_environments() {
    let (person, server, script) = after_a_login("x", json("$.data.it")).await;
    let next = Tab::get(at(&server, "/next")).header("X-It", "{{x}}");
    let Shown::Captured { id, text } = person.shown(next.clone(), "x") else {
        panic!("it was not captured");
    };
    assert_eq!(text.as_deref(), Some(TOKEN));
    let key = Some(EnvironmentsFolder::personal(person.dir.path()).key("e"));
    person.client.captures().forget(&key, id);
    person.send(next).await;
    assert!(script.last().contains("\nx-it: 1\n"));
}

/// Another's of the same name, older, is not what is sent then.
#[tokio::test]
async fn one_that_is_forgotten_leaves_no_older_one() {
    let teams = Teams::new().await;
    let mine = Tab::get(at(&teams.server, "/two")).takes("x", json("$.x"));
    teams.person.send(mine).await;
    done(teams.person.sent(teams.unsent("one", "login", false)).await);
    let x_of = |unsent: Unsent| {
        let all: BTreeMap<_, _> = unsent.all_variables(&sources()).into_iter().collect();
        all["x"].clone()
    };
    let of_one = || teams.unsent("one", "next", false);
    let Shown::Captured { id, text } = x_of(of_one()) else {
        panic!("it was not captured");
    };
    assert_eq!(text.as_deref(), Some("of-one"));
    let key = Some(EnvironmentsFolder::personal(teams.person.dir.path()).key("e"));
    teams.person.client.captures().forget(&key, id);
    assert_eq!(x_of(of_one()), Shown::Text("1".into()));
}

// Where it goes.

/// Whatever it is worth, and whether it is a secret or not.
#[tokio::test]
async fn it_never_says_which_server_a_request_goes_to() {
    let (server, script) = scripted().await;
    let port = server.port;
    script.json(
        "/login",
        &format!(
            r#"{{"host": "127.0.0.1", "port": {port}, "whole": "{}"}}"#,
            at(&server, "")
        ),
    );
    let person = Person::new();
    for (n, is_secret) in [false, true].into_iter().enumerate() {
        let capture = |at| Capture {
            secret: is_secret,
            ..json(at)
        };
        let login = Tab::get(at(&server, "/login"))
            .takes("host", capture("$.host"))
            .takes("port", capture("$.port"))
            .takes("whole", capture("$.whole"));
        person.send(login).await;
        let sent = script.heard().len();
        assert_eq!(sent, n + 1);

        let of_folder = |base: &str| {
            let folder = format!("base_url = \"{base}\"");
            Tab::get("/next").inside(folder)
        };
        for (name, tab) in [
            ("whole", Tab::get("{{whole}}/next")),
            ("whole", Tab::get("{{whole}}")),
            ("host", Tab::get(format!("http://{{{{host}}}}:{port}/next"))),
            (
                "host",
                Tab::get(format!("http://{{{{host}}}}.a.test:{port}/")),
            ),
            ("host", Tab::get("http://a.{{host}}/")),
            ("host", Tab::get("{{host}}/next")),
            ("port", Tab::get("http://127.0.0.1:{{port}}/next")),
            ("host", Tab::get("{{host}}://127.0.0.1/")),
            ("whole", of_folder("{{whole}}")),
            ("host", of_folder("http://{{host}}/v1")),
            // Behind one address there can be many, and this says which.
            (
                "host",
                Tab::get(at(&server, "/next")).header("Host", "{{host}}"),
            ),
            (
                "host",
                Tab::get(at(&server, "/next")).header(" hOST ", "a.{{host}}"),
            ),
            (
                "host",
                Tab::get(at(&server, "/next"))
                    .inside("headers = [{ name = \"Host\", value = \"{{host}}\" }]"),
            ),
        ] {
            assert_eq!(
                person.refused(tab.clone()),
                NotSent::CapturedInServer { name: name.into() },
                "{}",
                tab.draft.address
            );
        }
        assert_eq!(script.heard().len(), sent);
    }
}

/// A folder's credential is for its own `base_url`. What is compared with that is what the
/// environment says, never what a server did.
#[tokio::test]
async fn it_does_not_say_which_server_a_folders_credential_is_for() {
    let (server, script) = scripted().await;
    let whole = at(&server, "");
    script.json("/login", &format!(r#"{{"base": "{whole}"}}"#));
    let person = Person::new();
    person.write(
        "environments/e.toml",
        "[variables]\nbase = \"https://api.test\"\nkept = { secret = \"env:KEPT\" }",
    );
    let login = Tab::get(at(&server, "/login")).takes("base", json("$.base"));
    person.send(login).await;
    let sent = script.heard().len();
    let folder = "base_url = \"{{base}}\"\n[auth]\ntype = \"bearer\"\ntoken = \"{{kept}}\"";
    let elsewhere = Tab::get(at(&server, "/next")).inside(folder);
    let NotSent::Draft(DraftProblem::CredentialElsewhere { .. }) =
        person.refused(elsewhere.clone())
    else {
        panic!("it went to the server that said so");
    };
    // Nor when what it is worth is known because it is sent too.
    let told = person.refused(elsewhere.header("X-Base", "{{base}}"));
    assert_eq!(
        told,
        NotSent::CapturedInServer {
            name: "base".into()
        }
    );
    assert_eq!(script.heard().len(), sent);
}

#[tokio::test]
async fn it_does_not_say_which_file_is_sent() {
    let (server, script) = scripted().await;
    let person = Person::new();
    person.write("apis/c/mine.pem", "a private key");
    script.json("/login", r#"{"file": "mine.pem"}"#);
    let login = Tab::get(at(&server, "/login")).takes("file", json("$.file"));
    person.send(login).await;
    let file = || "{{file}}".to_owned();
    let part = Part {
        name: "f".into(),
        value: None,
        file: Some(file()),
        content_type: None,
        enabled: true,
        description: None,
    };
    for body in [
        Body::File { file: file() },
        Body::Json(Content::File { file: file() }),
        Body::Multipart { parts: vec![part] },
    ] {
        let next = Tab::get(at(&server, "/next"))
            .inside("")
            .with(|draft| draft.body = Some(body));
        assert_eq!(
            person.refused(next),
            NotSent::CapturedInFileName {
                name: "file".into()
            }
        );
    }
    assert_eq!(script.heard().len(), 1);
}

#[tokio::test]
async fn a_secret_one_goes_only_to_the_environments_hosts() {
    let (person, server, script) = after_a_login("it", secret(json("$.data.it"))).await;
    let sent = script.heard().len();
    person.environment("e", "hosts = [\"api.test\"]");
    let next = Tab::get(at(&server, "/next")).header("X-It", "{{it}}");
    let told = person.refused(next);
    let NotSent::SecretElsewhere { names, .. } = told else {
        panic!("{told:?}");
    };
    assert_eq!(names, ["it"]);
    assert_eq!(script.heard().len(), sent);
}

#[tokio::test]
async fn a_secret_one_does_not_go_to_another_server_by_a_redirect() {
    let (person, server, script) = after_a_login("it", secret(json("$.data.it"))).await;
    let (elsewhere, theirs) = scripted().await;
    let follows = |tab: Tab| tab.with(|draft| draft.options.follow_redirects = Some(true));

    script.says(
        "/away",
        &format!("302 Found\r\nLocation: {}", at(&elsewhere, "/")),
        "",
    );
    let next = Tab::get(at(&server, "/away"))
        .header("X-It", "{{it}}")
        .with(|draft| {
            draft.auth = Some(Auth::Bearer {
                token: "{{it}}".into(),
            });
        });
    person.send(follows(next)).await;
    let heard = theirs.last();
    assert!(!heard.contains(TOKEN), "{heard}");

    // The server that was sent it writes it in the address.
    let to = at(&elsewhere, &format!("/?t={TOKEN}"));
    script.says("/away", &format!("302 Found\r\nLocation: {to}"), "");
    let next = Tab::get(at(&server, "/away")).header("X-It", "{{it}}");
    let answer = person.send(follows(next)).await;
    assert_eq!(answer.not_followed, Some(NotFollowed::SecretElsewhere));
    assert_eq!(theirs.heard().len(), 1);
}

// What it is read as.

#[tokio::test]
async fn it_is_sent_as_it_came_and_never_read_again() {
    let (server, script) = scripted().await;
    let person = Person::new();
    for said in ["{{kept}}", "${env:KEPT}", "${user.kept}", "$${x} {x} {{"] {
        script.json("/login", &serde_json::json!({ "it": said }).to_string());
        let login = Tab::get(at(&server, "/login")).takes("it", json("$.it"));
        person.send(login).await;
        let next = Tab::get(at(&server, "/next"))
            .header("X-It", "{{it}}")
            .with(|draft| {
                draft.body = Some(Body::Text(Content::Text {
                    text: "<{{it}}>".into(),
                    variables: true,
                }));
            });
        person.send(next).await;
        let heard = script.last();
        assert!(heard.contains(&format!("\nx-it: {said}\n")), "{heard}");
        assert!(heard.ends_with(&format!("\n\n<{said}>")), "{heard}");
        assert!(!heard.contains(KEPT));
    }
}

#[tokio::test]
async fn it_adds_nothing_to_what_is_asked() {
    let (server, script) = scripted().await;
    let person = Person::new();
    let said = "../admin?all=1&x=2#\r\nX-Evil: 1";
    script.json("/login", &serde_json::json!({ "it": said }).to_string());
    let login = Tab::get(at(&server, "/login")).takes("it", json("$.it"));
    person.send(login).await;
    person
        .send(Tab::get(at(&server, "/users/{{it}}/orders?q={{it}}&y=1")))
        .await;
    let heard = script.last();
    let encoded = "..%2Fadmin%3Fall%3D1%26x%3D2%23%0D%0AX-Evil:%201";
    let line = heard.lines().next().unwrap();
    let (path, query) = line.split_once('?').unwrap();
    assert_eq!(
        path.replace("%3A", ":"),
        format!("GET /users/{encoded}/orders")
    );
    assert!(query.ends_with("&y=1 HTTP/1.1"), "{query}");
    assert_eq!(query.matches('&').count(), 1, "{query}");
    assert!(!heard.to_lowercase().contains("\nx-evil"), "{heard}");

    let sent = script.heard().len();
    let told = person.refused(Tab::get(at(&server, "/")).header("X-It", "{{it}}"));
    let NotSent::Draft(DraftProblem::Outgoing(OutgoingProblem::NotHeaderValue { name })) = told
    else {
        panic!("{told:?}");
    };
    assert_eq!(name, "X-It");
    assert_eq!(script.heard().len(), sent);
}

/// Before its path an address has each value as it is, for one to be the whole start of it: there
/// this one would choose what is asked, though not to whom.
#[tokio::test]
async fn it_does_not_choose_the_path_where_it_would_not_be_one_part_of_it() {
    let (server, script) = scripted().await;
    let person = Person::new();
    let base = at(&server, "/v1/");
    person.write(
        "environments/e.toml",
        &format!("[variables]\nbase = \"{base}\""),
    );
    for said in ["../../admin?all=1#/x", "7"] {
        script.json("/login", &serde_json::json!({ "it": said }).to_string());
        let login = Tab::get(at(&server, "/login")).takes("it", json("$.it"));
        person.send(login).await;
        let sent = script.heard().len();
        let server = at(&server, "");
        for address in [
            "{{base}}{{it}}".to_owned(),
            "{{base}}{{it}}/orders".to_owned(),
            format!("{server}{{{{it}}}}"),
            format!("{server}\\users\\{{{{it}}}}"),
        ] {
            assert_eq!(
                person.refused(Tab::get(&address)),
                NotSent::CapturedInServer { name: "it".into() },
                "{address}"
            );
        }
        assert_eq!(script.heard().len(), sent);
    }
    // After a bar it is one part of it, whatever goes before.
    let with_space = format!(" {}/v1/users/{{{{it}}}}", at(&server, ""));
    for address in ["{{base}}/users/{{it}}", &with_space] {
        person.send(Tab::get(address)).await;
        assert!(script.last().starts_with("GET /v1/users/7 "), "{address}");
    }
}

#[tokio::test]
async fn one_that_cannot_be_looked_for_is_said_before_anything_is_sent() {
    let (server, script) = scripted().await;
    let person = Person::new();
    for (name, capture, problem) in [
        ("it", json("$.["), RequestProblem::NotPath),
        ("it", json("$.{{x}}"), RequestProblem::VariableInCapture),
        ("a b", json("$.a"), RequestProblem::NotVariableName),
    ] {
        let told = person.refused(Tab::get(at(&server, "/login")).takes(name, capture));
        let NotSent::Draft(DraftProblem::Capture {
            name: own,
            problem: why,
        }) = told
        else {
            panic!("{told:?}");
        };
        assert_eq!((&*own, why), (name, problem));
    }
    assert!(script.heard().is_empty());
}

// Whose it is.

/// Two teams' folders and the person, each with its login.
struct Teams {
    person: Person,
    server: Server,
    script: Script,
}

impl Teams {
    async fn new() -> Self {
        let (server, script) = scripted().await;
        let teams = Self {
            person: Person::new(),
            server,
            script,
        };
        for team in ["one", "two"] {
            let write = |file: &str, text: &str| {
                teams
                    .person
                    .write(&format!("{team}/.spelaion/{file}"), text);
            };
            let login = at(&teams.server, &format!("/{team}"));
            write("apis/c/_folder.toml", "");
            write(
                "apis/c/login.toml",
                &format!(
                    "method = \"GET\"\nurl = \"{login}\"\n[capture]\n\
                     x = {{ on = \"json\", at = \"$.x\" }}"
                ),
            );
            write(
                "apis/c/next.toml",
                &format!(
                    "method = \"GET\"\nurl = \"{}/{{{{x}}}}\"",
                    at(&teams.server, "/next")
                ),
            );
            write("environments/theirs.toml", "[variables]\nx = \"theirs\"");
            teams
                .script
                .json(&format!("/{team}"), &format!(r#"{{"x": "of-{team}"}}"#));
            teams.trust(team);
        }
        teams
    }

    fn folder(&self, team: &str) -> PathBuf {
        self.person.dir.path().join(team).join(".spelaion")
    }

    fn trust(&self, team: &str) {
        let store = TrustedFolders::new(self.person.dir.path());
        store
            .trust(&store.review(&self.folder(team)).unwrap())
            .unwrap();
    }

    /// The request `id` of `team`, in the person's environment `e` or in the team's.
    fn unsent(&self, team: &str, id: &str, in_theirs: bool) -> Unsent {
        let files = CollectionsFolder::new(&self.folder(team), FileOf::Team);
        let id = format!("c/{id}");
        let says: Request = files.read_request(&id).unwrap().unwrap();
        let edited = Edited::of(&says);
        let mut unsent = self.person.unsent(Tab::get(edited.url));
        unsent.draft.capture = edited.capture;
        unsent.given = Some(files.given_in("c").unwrap());
        unsent.request = RequestOf::Saved(Box::new(SavedRequest { id, says }));
        unsent.trusted = Some(TrustedFolders::new(self.person.dir.path()));
        if in_theirs {
            unsent.environment = Some(self.theirs(team));
        }
        unsent
    }

    fn theirs(&self, team: &str) -> spelaionapi_core::environments::OpenEnvironment {
        let folder = EnvironmentsFolder::team(&self.folder(team), self.person.dir.path());
        folder.open("theirs").unwrap()
    }

    /// What `x` was worth in what was sent.
    async fn x_of(&self, unsent: Unsent) -> String {
        done(self.person.sent(unsent).await);
        let line = self.script.last().lines().next().unwrap().to_owned();
        let (_, x) = line.split_once("/next/").unwrap();
        x.trim_end_matches(" HTTP/1.1").to_owned()
    }

    fn own(&self) -> Tab {
        Tab::get(at(&self.server, "/next/{{x}}"))
    }
}

#[tokio::test]
async fn what_a_team_takes_is_not_read_by_another_nor_by_the_person() {
    let teams = Teams::new().await;
    let one = done(teams.person.sent(teams.unsent("one", "login", false)).await);
    assert!(one.captures[0].took.is_ok());
    assert_eq!(
        teams.x_of(teams.unsent("one", "next", false)).await,
        "of-one"
    );
    // Theirs is the environment's, as if nothing had been taken.
    assert_eq!(teams.x_of(teams.unsent("two", "next", false)).await, "1");
    assert_eq!(teams.x_of(teams.person.unsent(teams.own())).await, "1");

    // Each has its own.
    done(teams.person.sent(teams.unsent("two", "login", false)).await);
    assert_eq!(
        teams.x_of(teams.unsent("one", "next", false)).await,
        "of-one"
    );
    assert_eq!(
        teams.x_of(teams.unsent("two", "next", false)).await,
        "of-two"
    );
}

/// What is offered while a request is written is what it would be sent with, and nothing else's.
#[tokio::test]
async fn what_can_be_used_is_told_to_each_with_its_own() {
    let teams = Teams::new().await;
    teams
        .script
        .json("/one", &format!(r#"{{"x": "of-one", "it": "{TOKEN}"}}"#));
    let login = teams.unsent("one", "login", false);
    done(teams.person.sent(login).await);
    let mine = Tab::get(at(&teams.server, "/one"))
        .takes("fresh", json("$.x"))
        .takes("it", secret(json("$.it")))
        .takes("gone", json("$.gone"));
    teams.person.send(mine).await;

    let told = |unsent: Unsent| -> BTreeMap<String, Shown> {
        unsent.all_variables(&sources()).into_iter().collect()
    };
    let of_one = told(teams.unsent("one", "next", false));
    let of_two = told(teams.unsent("two", "next", false));
    let own = told(teams.person.unsent(teams.own()));
    let captured = |shown: &Shown| match shown {
        Shown::Captured { text, .. } => text.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(captured(&of_one["x"]).as_deref(), Some("of-one"));
    for others in [&of_two, &own] {
        assert_eq!(others["x"], Shown::Text("1".into()));
    }
    for all in [&of_one, &of_two, &own] {
        assert_eq!(captured(&all["fresh"]).as_deref(), Some("of-one"));
        // One that is a secret is there, and says nothing of itself.
        assert_eq!(captured(&all["it"]), None);
        assert!(matches!(all["gone"], Shown::NotCaptured { .. }));
        assert!(!format!("{all:?}").contains(TOKEN));
    }
    // In another environment there is nothing of it, and in none.
    let mut none = teams.person.unsent(teams.own());
    none.environment = None;
    assert!(told(none).is_empty());
}

/// The environment of a team is its requests', and what the person sends there is with them.
#[tokio::test]
async fn in_a_teams_environment_what_it_takes_is_for_the_person_too() {
    let teams = Teams::new().await;
    done(teams.person.sent(teams.unsent("one", "login", true)).await);
    let mut own = teams.person.unsent(teams.own());
    own.environment = Some(teams.theirs("one"));
    own.trusted = Some(TrustedFolders::new(teams.person.dir.path()));
    assert_eq!(teams.x_of(own).await, "of-one");
    assert_eq!(
        teams.x_of(teams.unsent("two", "next", true)).await,
        "theirs"
    );
}

/// What the person takes with their own request is for all that they send there.
#[tokio::test]
async fn what_the_person_takes_is_for_the_teams_too() {
    let teams = Teams::new().await;
    teams.script.json("/mine", r#"{"x": "of-mine"}"#);
    let login = Tab::get(at(&teams.server, "/mine")).takes("x", json("$.x"));
    teams.person.send(login).await;
    assert_eq!(
        teams.x_of(teams.unsent("one", "next", false)).await,
        "of-mine"
    );
    // The last one that was taken, of the ones that it can read.
    done(teams.person.sent(teams.unsent("one", "login", false)).await);
    assert_eq!(
        teams.x_of(teams.unsent("one", "next", false)).await,
        "of-one"
    );
    assert_eq!(
        teams.x_of(teams.person.unsent(teams.own())).await,
        "of-mine"
    );
}

// Where it could be left written.

/// All the ways that a server has to say it again.
fn echo(token: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(token.as_bytes()).collect();
    format!("{token} {} {encoded}", STANDARD.encode(token))
}

#[tokio::test]
async fn a_secret_one_is_not_in_the_history() {
    let (person, server, script) = after_a_login("it", secret(json("$.data.it"))).await;
    assert!(!person.history_has(TOKEN), "the answer that it came in");

    let echoes = format!("200 {TOKEN}\r\nX-Echo: {TOKEN}\r\nLocation: /?a={TOKEN}");
    script.says("/next", &echoes, &echo(TOKEN));
    let with_it = Tab::get(at(&server, "/next?q={{it}}"))
        .header("X-It", "{{it}}")
        .with(|draft| {
            draft.method = "POST".into();
            draft.body = Some(Body::Json(Content::Text {
                text: r#"{"a": "{{it}}"}"#.into(),
                variables: true,
            }));
        });
    person.send(with_it).await;
    assert!(script.last().contains(TOKEN));
    assert!(!person.history_has(TOKEN), "one that was sent it");

    // The server says it again to one that did not have it.
    person.send(Tab::get(at(&server, "/next"))).await;
    assert!(!person.history_has(TOKEN), "one that was not");
}

/// One that is so short that it may be anywhere cannot be taken out: nothing of that answer is
/// kept.
#[tokio::test]
async fn a_secret_one_of_a_stream_is_not_in_the_history() {
    let (server, script) = scripted().await;
    let person = Person::new();
    let capture = Capture {
        matches: Some("the session is (.+)".into()),
        ..Capture::new(CaptureFrom::Body)
    };
    let events = Tab::get(at(&server, "/events"));
    script.stream("/events", TOKEN, 0);
    person
        .send(events.clone().takes("x", secret(capture)))
        .await;
    assert!(person.history_has("the session is"));
    assert!(!person.history_has(TOKEN), "the one that it came in");
    // The server says it again, and this time it is cut.
    script.stream("/cut", TOKEN, 100);
    person.send(Tab::get(at(&server, "/cut"))).await;
    assert!(!person.history_has(TOKEN));
}

#[tokio::test]
async fn an_answer_with_a_short_secret_is_not_kept() {
    let (server, script) = scripted().await;
    script.json("/login", r#"{"note": "the pin is 0f7", "it": "0f7"}"#);
    let person = Person::new();
    let login = Tab::get(at(&server, "/login")).takes("it", secret(json("$.it")));
    person.send(login).await;
    assert!(!person.history_has("the pin is"));
}

/// With nobody saying that it is a secret, its name does.
#[tokio::test]
async fn one_that_looks_like_a_secret_is_covered_all_the_same() {
    let (person, server, script) = after_a_login("access_token", json("$.data.it")).await;
    assert!(!person.history_has(TOKEN));
    script.says("/next", "200 OK", &echo(TOKEN));
    let next = Tab::get(at(&server, "/next")).header("X-It", "{{access_token}}");
    let shown = person.shown(next.clone(), "access_token");
    assert!(
        matches!(shown, Shown::Captured { text: None, .. }),
        "{shown:?}"
    );
    person.send(next).await;
    assert!(script.last().contains(TOKEN));
    assert!(!person.history_has(TOKEN));
}

/// Where the environment has a secret, what is taken in its place is one, whatever its file says.
#[tokio::test]
async fn one_in_the_place_of_a_secret_is_a_secret() {
    let (person, server, script) = after_a_login("kept", json("$.data.it")).await;
    assert!(!person.history_has(TOKEN));
    let next = Tab::get(at(&server, "/next")).header("X-It", "{{kept}}");
    let shown = person.shown(next.clone(), "kept");
    assert!(
        matches!(shown, Shown::Captured { text: None, .. }),
        "{shown:?}"
    );
    person.send(next.clone()).await;
    assert!(script.last().contains(TOKEN));
    person.environment("e", "hosts = [\"api.test\"]");
    let told = person.refused(next);
    assert!(matches!(told, NotSent::SecretElsewhere { .. }), "{told:?}");
}

/// What the app may write in a log, or show when something fails.
#[tokio::test]
async fn nothing_says_one_when_it_is_written_to_look_at_it() {
    for capture in [json("$.data.it"), secret(json("$.data.it"))] {
        let (server, script) = scripted().await;
        script.json("/login", &format!(r#"{{"data": {{"it": "{TOKEN}"}}}}"#));
        let person = Person::new();
        let login = Tab::get(at(&server, "/login")).takes("it", capture);
        let answer = person.send(login).await;
        let next = Tab::get(at(&server, "/next")).header("X-It", "{{it}}");
        let step = person.unsent(next).prepare(&sources()).unwrap();
        for told in [
            format!("{answer:?}"),
            format!("{:?}", answer.captures),
            format!("{step:?}"),
            format!("{:?}", person.client.captures()),
        ] {
            assert!(!told.contains(TOKEN), "{told}");
        }
    }
}
