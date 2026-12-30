//! Answers that point somewhere else, and the cookies of each environment: from what a tab has
//! to what reaches each server. And what tries to get around it: to take a credential, a
//! certificate or a body to another server, to do what the environment asks about, and to leave
//! a secret in the history.

mod real_folder;
mod servers;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use hyper::Response;
use hyper::header::{HeaderMap, HeaderValue, LOCATION, SET_COOKIE};
use servers::*;
use spelaion_files::FileOf;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::collections::{
    ApiKeyPlace, Auth, Body, CollectionsFolder, Content, Options, Row,
};
use spelaionapi_core::environments::{EnvironmentsFolder, RequestOf, Step, Unsent};
use spelaionapi_core::history::{History, Past};
use spelaionapi_core::proxy::PersonsProxy;
use spelaionapi_core::send::{
    Answer, Arrival, Client, Draft, NotFollowed, Phase, SendProblem, SendState, TlsProblem,
};

const SECRET: &str = "s3cr3t-of-the-environment";

/// All that a server was sent, one text for each request.
#[derive(Clone, Default)]
struct Heard(Arc<Mutex<Vec<String>>>);

impl Heard {
    fn note(&self, request: String) {
        self.0.lock().unwrap().push(request);
    }

    fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }

    fn last(&self) -> String {
        self.all().pop().expect("it was sent something")
    }
}

/// A server that says `head` to what is asked for as `path`, and else `ok` and what it was sent.
async fn pointing(points: Vec<(&'static str, String)>) -> (Server, Heard) {
    let heard = Heard::default();
    let ours = heard.clone();
    let server = server(move |mut talk| {
        let (points, ours) = (points.clone(), ours.clone());
        async move {
            while let Some(head) = talk.head().await {
                let length = head
                    .iter()
                    .find_map(|line| line.strip_prefix("Content-Length: "))
                    .map_or(0, |length| length.parse().unwrap());
                let body = String::from_utf8(talk.body(length).await).unwrap();
                let whole = format!("{}\n\n{body}", head.join("\n"));
                ours.note(whole.clone());
                let path = head[0].split([' ', '?']).nth(1).unwrap();
                match points.iter().find(|(from, _)| *from == path) {
                    Some((_, says)) => {
                        talk.write(format!("HTTP/1.1 {says}\r\nContent-Length: 4\r\n\r\ngone"))
                            .await;
                    }
                    None => talk.answer(&format!("ok {whole}")).await,
                }
            }
        }
    })
    .await;
    (server, heard)
}

fn found(to: impl AsRef<str>) -> String {
    format!("302 Found\r\nLocation: {}", to.as_ref())
}

struct Person {
    dir: tempfile::TempDir,
    client: Client,
}

impl Person {
    fn new() -> Self {
        let person = Self {
            dir: real_folder::real_folder(),
            client: Client::new(),
        };
        person.environment("e", "");
        person
    }

    fn at(&self, file: &str) -> PathBuf {
        self.dir.path().join(file)
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.at(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn environment(&self, id: &str, says: &str) {
        let text = format!(
            "schema_version = 1\n{says}\n[variables]\nkept = {{ secret = \"env:KEPT\" }}\n"
        );
        self.write(&format!("environments/{id}.toml"), &text);
    }

    fn key(&self, id: &str) -> Option<String> {
        Some(EnvironmentsFolder::personal(self.dir.path()).key(id))
    }

    fn prepare(&self, draft: Draft, environment: Option<&str>, folder: Option<&str>) -> Step {
        let given = folder.map(|says| {
            self.write(
                "apis/c/_folder.toml",
                &format!("schema_version = 1\n{says}"),
            );
            let files = CollectionsFolder::new(self.dir.path(), FileOf::Person);
            files.given_in("c").unwrap()
        });
        let folder = EnvironmentsFolder::personal(self.dir.path());
        let unsent = Unsent {
            draft,
            given,
            environment: environment.map(|id| folder.open(id).unwrap()),
            request: RequestOf::New,
            proxy: PersonsProxy::directly(),
            trusted: None,
        };
        let sources = SecretSources {
            environment: Arc::new(|name| (name == "KEPT").then(|| SECRET.to_owned())),
            ..SecretSources::system()
        };
        unsent.prepare(&sources).unwrap()
    }

    /// Says yes, if it is asked.
    async fn send(
        &self,
        draft: Draft,
        environment: Option<&str>,
        folder: Option<&str>,
    ) -> (SendState, Past) {
        let ready = match self.prepare(draft, environment, folder) {
            Step::Ready(ready) => *ready,
            Step::Ask(question) => question.yes().unwrap(),
            Step::AskSecrets(_) => panic!("it has them"),
        };
        let (mut sending, trace) = ready.send(&self.client);
        let state = end(&mut sending).await;
        let history = History::open(self.dir.path()).unwrap();
        history.keep(&trace, &state, true).unwrap();
        let last = history.list(None, 1).unwrap()[0].id;
        (state, history.past(last).unwrap().unwrap())
    }

    async fn get(&self, address: &str, environment: Option<&str>) -> Arc<Answer> {
        done(self.send(get_of(address), environment, None).await.0)
    }

    /// Whether anything that the history wrote has `text`.
    fn history_has(&self, text: &str) -> bool {
        std::fs::read_dir(self.at("api")).unwrap().any(|file| {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            bytes.windows(text.len()).any(|one| one == text.as_bytes())
        })
    }
}

fn get_of(address: &str) -> Draft {
    Draft {
        method: "GET".into(),
        address: address.into(),
        ..Draft::default()
    }
}

fn done(state: SendState) -> Arc<Answer> {
    match state {
        SendState::Done(answer) => answer,
        other => panic!("{other:?}"),
    }
}

fn at(server: &Server, rest: &str) -> String {
    format!("http://127.0.0.1:{}{rest}", server.port)
}

#[tokio::test]
async fn each_one_that_is_followed_is_told_and_is_sent_once() {
    let (server, heard) = pointing(vec![
        ("/a", found("/b?x=1")),
        ("/b", found("c")),
        ("/d", "302 Found".into()),
    ])
    .await;
    let person = Person::new();
    let answer = person.get(&at(&server, "/a"), None).await;
    assert!(text(&answer).starts_with("ok GET /c "));
    let told: Vec<_> = answer
        .hops
        .iter()
        .map(|hop| (hop.status, &*hop.method, &*hop.address, hop.elsewhere))
        .collect();
    assert_eq!(
        told,
        [
            (302, "GET", &*at(&server, "/b?x=1"), false),
            (302, "GET", &*at(&server, "/c"), false),
        ]
    );
    assert_eq!(answer.not_followed, None);
    assert!(answer.hops[0].timings.tcp.is_some());
    // By the same connection, whose body was read.
    assert!(answer.timings.tcp.is_none() && answer.timings.wait.is_some());
    assert_eq!(server.seen.connections(), 1);
    assert_eq!(heard.all().len(), 3);
    // One that points nowhere is an answer.
    let answer = person.get(&at(&server, "/d"), None).await;
    assert_eq!((answer.head.status, answer.not_followed), (302, None));
}

#[tokio::test]
async fn it_can_be_turned_off_for_a_request_or_its_folder() {
    let (server, heard) = pointing(vec![("/a", found("/b"))]).await;
    let person = Person::new();
    let off = "[options]\nfollow_redirects = false";
    for (own, folder, follows) in [
        (None, None, true),
        (Some(false), None, false),
        (None, Some(off), false),
        (Some(true), Some(off), true),
        (Some(false), Some(""), false),
    ] {
        let before = heard.all().len();
        let draft = Draft {
            options: Options {
                follow_redirects: own,
                ..Options::default()
            },
            ..get_of(&at(&server, "/a"))
        };
        let answer = done(person.send(draft, None, folder).await.0);
        let expected = if follows { (200, 1) } else { (302, 0) };
        assert_eq!((answer.head.status, answer.hops.len()), expected);
        assert_eq!(answer.not_followed, None);
        assert_eq!(heard.all().len() - before, 1 + answer.hops.len());
    }
}

#[tokio::test]
async fn no_credential_reaches_another_server() {
    let (other, there) = pointing(vec![]).await;
    let to = at(&other, "/taken");
    let (server, here) = pointing(vec![("/a", found("/b")), ("/b", found(&to))]).await;
    let person = Person::new();
    let key = |place| Auth::ApiKey {
        name: "X-Team".into(),
        value: "{{kept}}".into(),
        place,
    };
    let auths = [
        Auth::Basic {
            username: "ana".into(),
            password: "{{kept}}".into(),
        },
        Auth::Bearer {
            token: "{{kept}}".into(),
        },
        key(ApiKeyPlace::Header),
        key(ApiKeyPlace::Query),
    ];
    for auth in auths {
        let draft = Draft {
            headers: vec![
                Row::new("Cookie", "s={{kept}}"),
                Row::new("X-Own", "{{kept}}"),
                Row::new("X-Typed", "hunter2"),
                Row::new("User-Agent", "me/{{kept}}"),
                Row::new("Accept", "text/csv"),
            ],
            auth: Some(auth),
            ..get_of(&at(&server, "/a"))
        };
        let (state, past) = person.send(draft, Some("e"), None).await;
        let answer = done(state);
        assert!(answer.hops[1].elsewhere && !answer.hops[0].elsewhere);
        // The first two were for its own server, and had all of it.
        assert!(here.last().contains("X-Own: s3cr3t"), "{}", here.last());
        let sent = there.last();
        assert_eq!(
            sent.trim_end().lines().collect::<Vec<_>>(),
            [
                "GET /taken HTTP/1.1",
                &format!("Host: 127.0.0.1:{}", other.port),
                "Accept: text/csv",
                "Accept-Encoding: gzip, br, zstd",
                &format!("User-Agent: SpelaionAPI/{}", spelaionapi_core::VERSION),
            ]
        );
        assert!(!person.history_has(SECRET));
        let SendState::Done(kept) = past.state else {
            panic!("it ended in another way");
        };
        assert_eq!(kept.hops[1].address, to);
    }
}

#[tokio::test]
async fn a_body_goes_on_only_to_its_own_server() {
    let (other, there) = pointing(vec![]).await;
    let temporary = |to: &str| format!("307 Temporary\r\nLocation: {to}");
    let (server, here) = pointing(vec![
        ("/same", temporary("/b")),
        ("/other", temporary(&at(&other, "/"))),
        ("/seen", format!("303 See\r\nLocation: {}", at(&other, "/"))),
    ])
    .await;
    let person = Person::new();
    person.write("body.txt", "of a file");
    let file = person.at("body.txt").display().to_string();
    let here_text = Content::Text {
        text: "{{kept}}".into(),
        variables: true,
    };
    for (body, says) in [
        (Body::Text(here_text), SECRET),
        (Body::File { file }, "of a file"),
    ] {
        let to = |rest| Draft {
            method: "POST".into(),
            body: Some(body.clone()),
            ..get_of(&at(&server, rest))
        };
        let answer = done(person.send(to("/same"), Some("e"), None).await.0);
        assert_eq!(answer.hops[0].method, "POST");
        assert!(here.last().starts_with("POST /b "));
        assert!(here.last().ends_with(&format!("\n\n{says}")));

        let answer = done(person.send(to("/other"), Some("e"), None).await.0);
        assert_eq!(answer.head.status, 307);
        assert_eq!(answer.not_followed, Some(NotFollowed::BodyElsewhere));
        assert_eq!(text(&answer), "gone");
        assert!(there.all().is_empty());
    }
    let draft = Draft {
        method: "POST".into(),
        body: Some(Body::File {
            file: person.at("body.txt").display().to_string(),
        }),
        ..get_of(&at(&server, "/seen"))
    };
    done(person.send(draft, None, None).await.0);
    assert!(there.last().starts_with("GET / ") && !there.last().contains("of a file"));
}

#[tokio::test]
async fn no_session_reaches_another_server_in_an_address() {
    const SESSION: &str = "abcdef123456";
    // Short, and with a letter: no port has it in it.
    const PIN: &str = "9k7";
    let (other, there) = pointing(vec![]).await;
    let to = |rest: &str| found(at(&other, rest));
    let (server, _) = pointing(vec![
        ("/typed", to(&format!("/x?session={SESSION}"))),
        ("/pin", to(&format!("/x?pin={PIN}"))),
        (
            "/set",
            format!("200 OK\r\nSet-Cookie: sid={SESSION}; Path=/"),
        ),
    ])
    .await;
    let person = Person::new();
    let stopped = |answer: &Arc<Answer>| {
        assert_eq!(answer.not_followed, Some(NotFollowed::SecretElsewhere));
        assert!(there.all().is_empty());
    };
    for cookie in [format!("sid={SESSION}"), format!("a=1; sid={SESSION}")] {
        let draft = Draft {
            headers: vec![Row::new("Cookie", cookie)],
            ..get_of(&at(&server, "/typed"))
        };
        stopped(&done(person.send(draft, None, None).await.0));
    }
    person.get(&at(&server, "/set"), None).await;
    stopped(&person.get(&at(&server, "/typed"), None).await);
    assert!(!person.history_has(SESSION));
    let pin = Draft {
        auth: Some(Auth::ApiKey {
            name: "pin".into(),
            value: PIN.into(),
            place: ApiKeyPlace::Query,
        }),
        ..get_of(&at(&server, "/pin"))
    };
    stopped(&done(person.send(pin, None, None).await.0));
}

#[tokio::test]
async fn the_code_of_one_that_is_not_followed_is_not_kept() {
    const CODE: &str = "onetimecode77";
    let (server, _) = pointing(vec![
        (
            "/a",
            found(format!("http://other.test/cb?code={CODE}&state=9")),
        ),
        ("/b", found(format!("/cb#code={CODE}"))),
    ])
    .await;
    let person = Person::new();
    for path in ["/a", "/b"] {
        let draft = Draft {
            options: Options {
                follow_redirects: Some(false),
                ..Options::default()
            },
            ..get_of(&at(&server, path))
        };
        let (state, past) = person.send(draft, None, None).await;
        // The person sees it.
        assert!(format!("{:?}", done(state).head.headers).contains(CODE));
        assert!(!person.history_has(CODE));
        let kept = done(past.state);
        let (_, location) = &kept.head.headers[0];
        assert!(
            location.ends_with("***") && location.contains("/cb"),
            "{location}"
        );
    }
}

/// The usual redirect of a company's own server.
#[tokio::test(flavor = "multi_thread")]
async fn from_clear_to_tls_the_authorities_of_the_environment_are_trusted() {
    let authority = Authority::new();
    let server = secure(
        &authority,
        &["localhost"],
        VALID,
        &["http/1.1"],
        |_| async { Ok(Response::new(Pieces::whole(""))) },
    )
    .await;
    let to = format!("https://localhost:{}/", server.port);
    let (clear, _) = pointing(vec![("/", found(&to))]).await;
    let person = Person::new();
    person.write("environments/ca.pem", &authority.pem());
    person.environment("known", "[tls]\nauthorities = [\"ca.pem\"]");
    let answer = person.get(&at(&clear, "/"), Some("known")).await;
    assert_eq!((answer.head.status, answer.hops.len()), (200, 1));
    let (state, _) = person.send(get_of(&at(&clear, "/")), Some("e"), None).await;
    assert!(matches!(state, SendState::Failed(_)), "{state:?}");
}

#[tokio::test]
async fn what_an_environment_asks_about_is_not_done_by_an_answer() {
    let (other, there) = pointing(vec![]).await;
    let (server, here) = pointing(vec![
        ("/away", found(at(&other, "/"))),
        ("/same", found("/b")),
        ("/delete", found("/b?_method=DELETE")),
    ])
    .await;
    let person = Person::new();
    person.write(
        "connection-types.toml",
        "schema_version = 1\n[types.every]\nname = \"Every\"\ntone = \"red\"\nconfirm_execution = true\n\
         [types.changes]\nname = \"Changes\"\ntone = \"amber\"\nconfirm_data_changes = true\n",
    );
    person.environment("every", "env = \"every\"");
    person.environment("changes", "env = \"changes\"");
    let asks = |answer: &Answer| answer.not_followed == Some(NotFollowed::Asks);
    let away = person.get(&at(&server, "/away"), Some("every")).await;
    assert!(asks(&away) && there.all().is_empty());
    let same = person.get(&at(&server, "/same"), Some("every")).await;
    assert_eq!((same.head.status, same.hops.len()), (200, 1));
    let before = here.all().len();
    let hidden = person.get(&at(&server, "/delete"), Some("changes")).await;
    assert!(asks(&hidden));
    assert_eq!(here.all().len(), before + 1);
}

#[tokio::test]
async fn it_stops_after_too_many() {
    let (server, heard) = pointing(vec![("/a", found("/a"))]).await;
    let answer = Person::new().get(&at(&server, "/a"), None).await;
    assert_eq!(answer.not_followed, Some(NotFollowed::TooMany));
    assert_eq!((answer.hops.len(), heard.all().len()), (10, 11));
}

/// By a server that always points somewhere else.
#[tokio::test]
async fn how_many_are_followed_is_what_the_request_or_its_folder_says_and_never_more_than_50() {
    let (server, heard) = pointing(vec![("/a", found("/a"))]).await;
    let person = Person::new();
    let three = "[options]\nmax_redirects = 3";
    let none = "[options]\nfollow_redirects = false\nmax_redirects = 3";
    for (own, folder, hops) in [
        (None, None, 10),
        (Some(1), None, 1),
        (None, Some(three), 3),
        (Some(12), Some(three), 12),
        (Some(50), None, 50),
        // No file says it, and what gives a draft is not one.
        (Some(1_000), None, 50),
        // Where none is, how many says nothing.
        (None, Some(none), 0),
        (Some(5), Some(none), 0),
    ] {
        let before = heard.all().len();
        let draft = Draft {
            options: Options {
                max_redirects: own,
                ..Options::default()
            },
            ..get_of(&at(&server, "/a"))
        };
        let answer = done(person.send(draft, None, folder).await.0);
        assert_eq!(answer.hops.len(), hops, "{own:?}, {folder:?}");
        let why = (hops > 0).then_some(NotFollowed::TooMany);
        assert_eq!(answer.not_followed, why);
        // Each one once.
        assert_eq!(heard.all().len() - before, hops + 1);
    }
}

/// With the values of its variables, which nobody that wrote the request knows.
#[tokio::test]
async fn nothing_of_a_parameter_is_another_one_nor_another_request() {
    let (server, heard) = pointing(vec![]).await;
    let person = Person::new();
    person.write(
        "environments/v.toml",
        "schema_version = 1\n[variables]\nx = \"1&admin=true#a%2C+ b\\r\\nX-Own: 1\"\nkey = \"a=b\"\n",
    );
    for (written, arrives) in [
        (
            "q={{x}}",
            "q=1%26admin%3Dtrue%23a%252C%2B%20b%0D%0AX-Own%3A%201",
        ),
        // With the mark that `%2C` has.
        (
            "q=%2C{{x}}",
            "q=%2C1%26admin%3Dtrue%23a%252C%2B%20b%0D%0AX-Own%3A%201",
        ),
        ("{{key}}=%2C", "a%3Db=%2C"),
        ("q=a+b%2C&q=a%20b", "q=a+b%2C&q=a%20b"),
        ("q=%0d%0aX-Own:1", "q=%0d%0aX-Own:1"),
    ] {
        let state = person
            .send(
                get_of(&at(&server, &format!("/x?{written}"))),
                Some("v"),
                None,
            )
            .await;
        done(state.0);
        let sent = heard.last();
        let line = sent.lines().next().unwrap();
        assert_eq!(line, format!("GET /x?{arrives} HTTP/1.1"), "{written}");
        assert!(
            !sent.lines().any(|line| line.starts_with("X-Own")),
            "{sent}"
        );
    }
}

#[tokio::test]
async fn the_cookies_of_an_environment_can_stay_out_of_a_send() {
    let set = |name: &str| format!("Set-Cookie: {name}=1; Path=/");
    let (server, heard) = pointing(vec![
        ("/first", format!("200 OK\r\n{}", set("first"))),
        ("/more", format!("200 OK\r\n{}", set("more"))),
        ("/again", format!("{}\r\n{}", found("/x"), set("again"))),
    ])
    .await;
    let person = Person::new();
    let cookies = |person: &Person| {
        let all = person.client.cookies(person.key("e"));
        let mut names: Vec<_> = all.into_iter().map(|one| one.name).collect();
        names.sort();
        names.join(" ")
    };
    let send = async |path: &str, go: Option<bool>, taken: Option<bool>, folder: Option<&str>| {
        let draft = Draft {
            options: Options {
                send_cookies: go,
                accept_cookies: taken,
                ..Options::default()
            },
            ..get_of(&at(&server, path))
        };
        done(person.send(draft, Some("e"), folder).await.0)
    };
    let sent = || {
        let last = heard.last();
        let line = last.lines().find_map(|line| line.strip_prefix("Cookie: "));
        line.unwrap_or("none").to_owned()
    };
    send("/first", None, None, None).await;
    assert_eq!(cookies(&person), "first");

    // None goes, and the new one is taken: signing in again.
    send("/more", Some(false), None, None).await;
    assert_eq!(
        (sent().as_str(), &*cookies(&person)),
        ("none", "first more")
    );
    // They go, and none is taken, in the one that it points to either.
    let answer = send("/again", None, Some(false), None).await;
    assert_eq!(answer.hops.len(), 1);
    assert_eq!(sent(), "first=1; more=1");
    assert_eq!(cookies(&person), "first more");
    // Neither, as its folder says.
    let neither = "[options]\nsend_cookies = false\naccept_cookies = false";
    send("/again", None, None, Some(neither)).await;
    assert_eq!(
        (sent().as_str(), &*cookies(&person)),
        ("none", "first more")
    );
    // The request says it of one, and its folder of the other.
    send("/again", Some(true), None, Some(neither)).await;
    assert_eq!(sent(), "first=1; more=1");
    assert_eq!(cookies(&person), "first more");
    // What the person writes goes always.
    let own = Draft {
        headers: vec![Row::new("Cookie", "own=1")],
        options: Options {
            send_cookies: Some(false),
            ..Options::default()
        },
        ..get_of(&at(&server, "/x"))
    };
    person.send(own, Some("e"), None).await;
    assert_eq!(sent(), "own=1");
}

#[tokio::test]
async fn one_that_fails_says_what_was_followed_and_that_the_first_arrived() {
    let closed = closed_port();
    let port = closed.number;
    let (server, _) = pointing(vec![(
        "/a",
        found(format!("http://127.0.0.1:{port}/x?code=hunter2")),
    )])
    .await;
    let person = Person::new();
    let (state, past) = person.send(get_of(&at(&server, "/a")), None, None).await;
    let SendState::Failed(failure) = state else {
        panic!("{state:?}");
    };
    assert_eq!(failure.error.phase, Phase::Tcp);
    assert_eq!(failure.error.arrival, Arrival::Yes);
    assert_eq!(failure.hops.len(), 1);
    let SendState::Failed(kept) = past.state else {
        panic!("it ended in another way");
    };
    // What gives a session can have any name.
    assert_eq!(
        kept.hops[0].address,
        format!("http://127.0.0.1:{port}/x?***")
    );
    assert!(!person.history_has("hunter2"));
}

#[tokio::test]
async fn a_cookie_goes_back_in_its_environment_alone_and_is_not_kept() {
    const SESSION: &str = "minted-by-the-server";
    let (server, heard) = pointing(vec![(
        "/login",
        format!(
            "{}\r\nSet-Cookie: sid=ana|{SESSION}; Path=/; HttpOnly",
            found("/home")
        ),
    )])
    .await;
    let person = Person::new();
    person.environment("other", "");
    // What the first answer sets goes with what it points to, and the server says it again.
    let (state, _) = person
        .send(get_of(&at(&server, "/login")), Some("e"), None)
        .await;
    let said = text(&done(state));
    assert!(
        said.contains(&format!("\nCookie: sid=ana|{SESSION}")),
        "{said}"
    );
    assert!(!person.history_has(SESSION));

    let has_it = |heard: &Heard| heard.last().contains(SESSION);
    person.get(&at(&server, "/x"), Some("e")).await;
    assert!(has_it(&heard));
    assert!(!person.history_has(SESSION));
    for another in [Some("other"), None] {
        person.get(&at(&server, "/x"), another).await;
        assert!(!has_it(&heard), "{another:?}");
    }
    // Whoever writes a `Cookie` says all of it.
    let own = Draft {
        headers: vec![Row::new("Cookie", "own=1")],
        ..get_of(&at(&server, "/x"))
    };
    person.send(own, Some("e"), None).await;
    assert!(heard.last().contains("\nCookie: own=1\n") && !has_it(&heard));

    let all = person.client.cookies(person.key("e"));
    let [cookie] = &all[..] else {
        panic!("{all:?}");
    };
    assert_eq!((&*cookie.name, &*cookie.domain), ("sid", "127.0.0.1"));
    assert!(cookie.http_only && !cookie.secure && cookie.expires.is_none());
    let value = person.client.cookie_value(person.key("e"), cookie.id);
    assert_eq!(value, Some(format!("ana|{SESSION}")));
    assert!(person.client.cookies(person.key("other")).is_empty());
    person.client.delete_cookie(person.key("e"), cookie.id);
    person.get(&at(&server, "/x"), Some("e")).await;
    assert!(!has_it(&heard));
}

/// By TLS: to another server goes no certificate, and it is verified whatever its environment
/// says. Nor does it take what is for TLS alone in clear.
#[tokio::test(flavor = "multi_thread")]
async fn another_server_is_verified_and_is_not_told_who_this_is() {
    let answer = |headers: HeaderMap| {
        let mut answer = Response::new(Pieces::whole(""));
        if headers.contains_key(LOCATION) {
            *answer.status_mut() = hyper::StatusCode::FOUND;
        }
        *answer.headers_mut() = headers;
        Ok(answer)
    };
    let mut authority = Authority::new();
    authority.asks_who = true;
    let asks_who = secure(
        &authority,
        &["localhost"],
        VALID,
        &["h2"],
        move |_| async move { answer(HeaderMap::new()) },
    )
    .await;
    // The first one does not ask, though its environment has something to show.
    authority.asks_who = false;
    let (clear, in_clear) = pointing(vec![]).await;
    let to = [
        format!("https://localhost:{}/", asks_who.port),
        format!("http://localhost:{}/", clear.port),
    ];
    let heard = Heard::default();
    let ours = heard.clone();
    let server = secure(
        &authority,
        &["localhost"],
        VALID,
        &["h2", "http/1.1"],
        move |request| {
            ours.note(format!("{:?}", request.headers().get("cookie")));
            let at: usize = request.uri().path()[1..].parse().unwrap();
            let mut headers = HeaderMap::new();
            // With letters: the port of another server, which is any one, cannot have it in it.
            let cookie = HeaderValue::from_static("sid=set-by-the-server; Secure; Path=/");
            headers.insert(SET_COOKIE, cookie);
            if let Some(to) = to.get(at) {
                headers.insert(LOCATION, to.parse().unwrap());
            }
            async move { answer(headers) }
        },
    )
    .await;

    let person = Person::new();
    let (certificate, key) = authority.client();
    person.write("environments/me.pem", &format!("{certificate}{key}"));
    person.write("environments/ca.pem", &authority.pem());
    person.environment(
        "known",
        "[tls]\nauthorities = [\"ca.pem\"]\nclient_certificate = \"me.pem\"\nclient_key = \"me.pem\"",
    );
    person.environment("open", "[tls]\nverify = false");
    let address = |at: usize| format!("https://localhost:{}/{at}", server.port);
    for (environment, reason) in [
        ("known", TlsProblem::ClientCertificate),
        ("open", TlsProblem::Untrusted),
    ] {
        let first = person.get(&address(9), Some(environment)).await;
        assert_eq!(first.head.status, 200);
        let (state, _) = person
            .send(get_of(&address(0)), Some(environment), None)
            .await;
        let SendState::Failed(failure) = state else {
            panic!("{environment}: {state:?}");
        };
        assert_eq!(failure.hops.len(), 1);
        let SendProblem::Tls { reason: why, .. } = &failure.error.problem else {
            panic!("{environment}: {failure:?}");
        };
        assert_eq!(*why, reason, "{environment}");
        assert_eq!(asks_who.seen.times(""), 0);
        // By HTTP/2 it went as any other.
        assert!(heard.last().contains("sid=set-by-the-server"));
    }
    person.environment("two", "[tls]\nauthorities = [\"ca.pem\"]");
    let answer = person.get(&address(1), Some("two")).await;
    assert_eq!(answer.head.status, 200);
    assert!(answer.hops[0].elsewhere);
    // `localhost` is this machine: nobody reads it on the way.
    assert!(in_clear.last().contains("Cookie: sid=set-by-the-server"));
}
