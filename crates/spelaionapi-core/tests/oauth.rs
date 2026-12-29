//! OAuth 2.0, from what a tab has to what each server is told: the token is asked for inside the
//! send, once, and is kept only in memory. And what tries to take it, or the code, or what they
//! are asked for with, somewhere else.

mod servers;

use std::collections::BTreeMap;
use std::io;
use std::net::TcpStream as Raw;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use hyper::Response;
use servers::*;
use sha2::{Digest, Sha256};
use spelaion_files::FileOf;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::collections::{Auth, CollectionsFolder, Oauth2};
use spelaionapi_core::environments::{EnvironmentsFolder, NotSent, RequestOf, Step, Unsent};
use spelaionapi_core::history::History;
use spelaionapi_core::send::{
    Answer, AskedToken, AskedWith, Browser, Client, Draft, DraftProblem, Failure, OauthAddress,
    Phase, SendProblem, SendState, Sending, TokenProblem, TokenStep,
};
use url::{Url, form_urlencoded};

const SECRET: &str = "s3cr3t of the:client/+";

/// The server of tokens: it gives `answers`, one after another, and the last one again.
async fn tokens(answers: &[&str]) -> (Server, Heard) {
    let heard = Heard::default();
    let ours = heard.clone();
    let answers: Vec<String> = answers.iter().map(|one| (*one).to_owned()).collect();
    let given = Arc::new(AtomicUsize::new(0));
    let server = server(move |mut talk| {
        let (answers, ours, given) = (answers.clone(), ours.clone(), given.clone());
        async move {
            while let Some(head) = talk.head().await {
                let length = head
                    .iter()
                    .find_map(|line| line.strip_prefix("Content-Length: "))
                    .map_or(0, |length| length.parse().unwrap());
                let body = String::from_utf8(talk.body(length).await).unwrap();
                ours.note(format!("{}\n\n{body}", head.join("\n")));
                let at = given.fetch_add(1, Ordering::SeqCst).min(answers.len() - 1);
                talk.write(&answers[at]).await;
            }
        }
    })
    .await;
    (server, heard)
}

fn says(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

/// A token as a server gives it, with `more` fields.
fn token(access: &str, more: &str) -> String {
    let body = format!("{{\"access_token\":\"{access}\",\"token_type\":\"Bearer\"{more}}}");
    says("200 OK", &body)
}

/// What a form that a server heard says.
fn form(heard: &str) -> BTreeMap<String, String> {
    let (_, body) = heard.split_once("\n\n").unwrap();
    let fields: Vec<_> = form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let count = fields.len();
    let read: BTreeMap<_, _> = fields.into_iter().collect();
    assert_eq!(read.len(), count, "a field is said twice: {body}");
    read
}

/// The browser of these tests, which opens nothing: it does what a test says.
struct Fake {
    opened: Mutex<Vec<String>>,
    does: Box<dyn Fn(Url) -> io::Result<()> + Send + Sync>,
}

impl Browser for Fake {
    fn open(&self, address: &str) -> io::Result<()> {
        self.opened.lock().unwrap().push(address.to_owned());
        (self.does)(Url::parse(address).unwrap())
    }
}

impl Fake {
    fn that(does: impl Fn(Url) -> io::Result<()> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            opened: Mutex::default(),
            does: Box::new(does),
        })
    }

    /// The person says yes at once, and it comes back with `code`.
    fn yes(code: &'static str) -> Arc<Self> {
        Self::that(move |asked| {
            tokio::spawn(async move { back(&asked, &[("code", code)]).await });
            Ok(())
        })
    }

    fn times(&self) -> usize {
        self.opened.lock().unwrap().len()
    }

    fn last(&self) -> Url {
        Url::parse(self.opened.lock().unwrap().last().unwrap()).unwrap()
    }
}

fn parameter(asked: &Url, name: &str) -> String {
    let mut all = asked.query_pairs().filter(|(own, _)| own == name);
    let (_, value) = all.next().unwrap_or_else(|| panic!("no {name} in {asked}"));
    assert!(all.next().is_none(), "{name} is twice in {asked}");
    value.into_owned()
}

/// Where the browser comes back with `says`, and the `state` that it was given.
fn answer_of(asked: &Url, says: &[(&str, &str)]) -> String {
    let mut to = Url::parse(&parameter(asked, "redirect_uri")).unwrap();
    to.query_pairs_mut()
        .extend_pairs(says)
        .append_pair("state", &parameter(asked, "state"));
    to.into()
}

/// The status and the text of the page that the browser is shown.
async fn visit(method: &str, address: &str, host: Option<&str>) -> (u16, String) {
    let draft = Draft {
        method: method.into(),
        address: address.into(),
        headers: host
            .map(|host| spelaionapi_core::collections::Row::new("Host", host))
            .into_iter()
            .collect(),
        ..Draft::default()
    };
    let mut sending = Client::new().send(draft.outgoing().unwrap(), Default::default());
    match end(&mut sending).await {
        SendState::Done(answer) => (answer.head.status, text(&answer)),
        other => panic!("{other:?}"),
    }
}

async fn back(asked: &Url, says: &[(&str, &str)]) -> (u16, String) {
    visit("GET", &answer_of(asked, says), None).await
}

struct Person {
    dir: tempfile::TempDir,
    client: Client,
}

impl Person {
    fn new(browser: Option<Arc<Fake>>) -> Self {
        let person = Self {
            dir: tempfile::tempdir().unwrap(),
            client: match browser {
                Some(browser) => Client::with_browser(browser),
                None => Client::new(),
            },
        };
        person.environment("e", "", "");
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

    fn environment(&self, id: &str, says: &str, variables: &str) {
        let text = format!(
            "schema_version = 1\n{says}\n[variables]\nkept = {{ secret = \"env:KEPT\" }}\n{variables}\n"
        );
        self.write(&format!("environments/{id}.toml"), &text);
    }

    fn prepare(&self, draft: Draft, id: &str, folder: Option<&str>) -> Result<Step, NotSent> {
        let given = folder.map(|says| {
            self.write(
                "apis/c/_folder.toml",
                &format!("schema_version = 1\n{says}"),
            );
            let files = CollectionsFolder::new(self.dir.path(), FileOf::Person);
            files.given_in("c").unwrap()
        });
        let unsent = Unsent {
            draft,
            given,
            environment: Some(
                EnvironmentsFolder::personal(self.dir.path())
                    .open(id)
                    .unwrap(),
            ),
            request: RequestOf::New,
            trusted: None,
        };
        let sources = SecretSources {
            environment: Arc::new(|name| (name == "KEPT").then(|| SECRET.to_owned())),
            ..SecretSources::system()
        };
        unsent.prepare(&sources)
    }

    /// Sends it and keeps it in the history, as the app does.
    async fn send(&self, draft: Draft, id: &str) -> SendState {
        let ready = match self.prepare(draft, id, None).unwrap() {
            Step::Ready(ready) => *ready,
            other => panic!("{other:?}"),
        };
        let (mut sending, trace) = ready.send(&self.client);
        let state = end(&mut sending).await;
        let history = History::open(self.dir.path()).unwrap();
        history.keep(&trace, &state, true).unwrap();
        state
    }

    async fn get(&self, draft: Draft) -> Arc<Answer> {
        done(self.send(draft, "e").await)
    }

    async fn fails(&self, draft: Draft) -> (Failure, TokenProblem) {
        match self.send(draft, "e").await {
            SendState::Failed(failure) => match &failure.error.problem {
                SendProblem::Token { problem, .. } => {
                    assert_eq!(failure.error.phase, Phase::Token);
                    ((*failure).clone(), problem.clone())
                }
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }

    /// Whether anything that the history wrote has `text`.
    fn history_has(&self, text: &str) -> bool {
        std::fs::read_dir(self.at("api")).unwrap().any(|file| {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            bytes.windows(text.len()).any(|one| one == text.as_bytes())
        })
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

fn with(address: String, oauth: Oauth2) -> Draft {
    Draft {
        method: "GET".into(),
        address,
        auth: Some(Auth::Oauth2(oauth)),
        ..Draft::default()
    }
}

fn of_a_program(login: &Server) -> Oauth2 {
    Oauth2::ClientCredentials {
        token_url: at(login, "/token"),
        client_id: "shop & co".into(),
        client_secret: "{{kept}}".into(),
        scope: Some("orders:read orders:write".into()),
    }
}

fn of_a_person(login: &Server) -> Oauth2 {
    Oauth2::AuthorizationCode {
        authorization_url: at(login, "/authorize?audience=a%20b"),
        token_url: at(login, "/token"),
        client_id: "shop-desktop".into(),
        client_secret: None,
        scope: Some("openid orders:read".into()),
        redirect_url: None,
    }
}

const TOKEN: &str = "acce55-t0ken-1";

#[tokio::test]
async fn a_program_asks_for_a_token_once_and_sends_with_it() {
    let (login, asked) = tokens(&[&token(TOKEN, ",\"expires_in\":3600")]).await;
    let (api, heard) = pointing(vec![("/first", "200 OK\r\nSet-Cookie: s=1".into())]).await;
    let person = Person::new(None);
    let first = person
        .get(with(at(&api, "/first"), of_a_program(&login)))
        .await;
    let gave = |given| AskedToken {
        to: at(&login, ""),
        with: AskedWith::Client,
        given,
    };
    assert_eq!(first.tokens, [gave(true)]);
    assert!(first.timings.token.is_some());
    assert!(
        heard
            .last()
            .contains(&format!("Authorization: Bearer {TOKEN}"))
    );

    let sent = asked.last();
    assert!(sent.starts_with("POST /token HTTP/1.1\n"), "{sent}");
    // RFC 6749, 2.3.1: each one as in a form, and then joined.
    let who = STANDARD.encode("shop+%26+co:s3cr3t+of+the%3Aclient%2F%2B");
    assert!(
        sent.contains(&format!("Authorization: Basic {who}\n")),
        "{sent}"
    );
    let says = form(&sent);
    assert_eq!(says.len(), 2);
    assert_eq!(says["grant_type"], "client_credentials");
    assert_eq!(says["scope"], "orders:read orders:write");

    // The same one, and what the API set for its cookies is not for who gives it.
    let second = person.get(with(at(&api, "/"), of_a_program(&login))).await;
    assert!(second.tokens.is_empty() && second.timings.token.is_none());
    assert_eq!(asked.all().len(), 1);
    // Another scope is another token.
    let mut other = of_a_program(&login);
    if let Oauth2::ClientCredentials { scope, .. } = &mut other {
        *scope = None;
    }
    person.get(with(at(&api, "/"), other)).await;
    assert_eq!(asked.all().len(), 2);
    assert!(!form(&asked.last()).contains_key("scope"));
    assert!(!asked.last().contains("Cookie"), "{}", asked.last());

    // The server answers with all that it was sent, and none of it is kept.
    assert!(text(&second).contains(TOKEN));
    for secret in [TOKEN, SECRET, &who] {
        assert!(!person.history_has(secret), "{secret}");
    }
}

#[tokio::test]
async fn whoever_looks_sees_that_a_token_is_asked_for() {
    let (login, _) = tokens(&[&token(TOKEN, "")]).await;
    let (api, _) = pointing(vec![]).await;
    let browser = Fake::that(|_| Ok(()));
    let person = Person::new(Some(browser.clone()));
    let mut draft = with(at(&api, "/"), of_a_person(&login));
    draft.options.timeout = Some(1);
    let Step::Ready(ready) = person.prepare(draft, "e", None).unwrap() else {
        panic!("it asks nothing");
    };
    let (mut sending, _) = ready.send(&person.client);
    let step = |state: &SendState, step: TokenStep| {
        let to = at(&login, "");
        matches!(state, SendState::Authorizing { step: now, to: who } if *now == step && *who == to)
    };
    let mut states = sending.states();
    states
        .wait_for(|state| step(state, TokenStep::Browser))
        .await
        .unwrap();
    until("the page is opened", || browser.times() == 1).await;
    // What the person takes is of no part, and of no limit.
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let (status, page) = back(&browser.last(), &[("code", "c0de")]).await;
    assert_eq!(status, 200);
    assert!(page.contains("go back to SpelaionAPI"), "{page}");
    let answer = done(end(&mut sending).await);
    assert!(
        answer.timings.token.unwrap() < Duration::from_secs(1),
        "{:?}",
        answer.timings
    );
}

#[tokio::test]
async fn a_person_says_yes_in_their_browser() {
    const CODE: &str = "c0de/with+all&of=it";
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let (api, heard) = pointing(vec![]).await;
    let browser = Fake::yes(CODE);
    let person = Person::new(Some(browser.clone()));
    let answer = person.get(with(at(&api, "/"), of_a_person(&login))).await;
    assert_eq!(answer.tokens[0].with, AskedWith::Code);
    assert!(
        heard
            .last()
            .contains(&format!("Authorization: Bearer {TOKEN}"))
    );

    let page = browser.last();
    assert!(page.as_str().starts_with(&at(&login, "/authorize?")));
    let said = |name| parameter(&page, name);
    assert_eq!(said("audience"), "a b");
    assert_eq!(said("response_type"), "code");
    assert_eq!(said("client_id"), "shop-desktop");
    assert_eq!(said("scope"), "openid orders:read");
    assert_eq!(said("code_challenge_method"), "S256");
    let redirect = said("redirect_uri");
    assert!(redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"));

    let sent = asked.last();
    assert!(!sent.contains("Authorization"), "{sent}");
    let says = form(&sent);
    assert_eq!(says["grant_type"], "authorization_code");
    assert_eq!(says["code"], CODE);
    assert_eq!(says["client_id"], "shop-desktop");
    assert_eq!(says["redirect_uri"], redirect);
    let proof = URL_SAFE_NO_PAD.encode(Sha256::digest(&says["code_verifier"]));
    assert_eq!(proof, said("code_challenge"));
    assert!(!page.as_str().contains(&says["code_verifier"]));

    // Nothing listens any more, and the next send opens nothing.
    let port = Url::parse(&redirect).unwrap().port().unwrap();
    assert!(Raw::connect(("127.0.0.1", port)).is_err());
    person.get(with(at(&api, "/"), of_a_person(&login))).await;
    assert_eq!((browser.times(), asked.all().len()), (1, 1));
    for secret in [
        TOKEN,
        CODE,
        &says["code_verifier"],
        "c0de%2Fwith%2Ball%26of%3Dit",
    ] {
        assert!(!person.history_has(secret), "{secret}");
    }
}

/// The minutes of this test are not waited for: its clock goes on alone.
#[tokio::test(start_paused = true)]
async fn nothing_listens_for_ever() {
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let (api, heard) = pointing(vec![]).await;
    let browser = Fake::that(|_| Ok(()));
    let person = Person::new(Some(browser.clone()));
    let draft = with(at(&api, "/"), of_a_person(&login));
    let Step::Ready(ready) = person.prepare(draft, "e", None).unwrap() else {
        panic!("it asks nothing");
    };
    let started = tokio::time::Instant::now();
    let SendState::Failed(failure) = ready.send(&person.client).0.ended().await else {
        panic!("it ended in another way");
    };
    let SendProblem::Token { problem, .. } = &failure.error.problem else {
        panic!("{failure:?}");
    };
    assert_eq!(*problem, TokenProblem::NobodyCame { minutes: 10 });
    assert!(started.elapsed() >= Duration::from_secs(600));
    let redirect = Url::parse(&parameter(&browser.last(), "redirect_uri")).unwrap();
    assert!(Raw::connect(("127.0.0.1", redirect.port().unwrap())).is_err());
    assert!(asked.all().is_empty() && heard.all().is_empty());
}

/// Any page and any program of this computer can ask the port something.
#[tokio::test]
async fn nobody_else_brings_a_code() {
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let (api, heard) = pointing(vec![]).await;
    let (tell, told) = tokio::sync::oneshot::channel();
    let tell = Mutex::new(Some(tell));
    let browser = Fake::that(move |page| {
        let _ = tell.lock().unwrap().take().unwrap().send(page);
        Ok(())
    });
    let person = Person::new(Some(browser.clone()));
    let draft = with(at(&api, "/"), of_a_person(&login));
    let Step::Ready(ready) = person.prepare(draft, "e", None).unwrap() else {
        panic!("it asks nothing");
    };
    let (mut sending, _) = ready.send(&person.client);
    let page = told.await.unwrap();
    let to = parameter(&page, "redirect_uri");
    let state = parameter(&page, "state");
    let taken = format!("{to}?code=stolen&state={state}");
    let port = Url::parse(&to).unwrap().port().unwrap();
    for (method, address, host, status) in [
        ("GET", format!("{to}?code=stolen"), None, 400),
        ("GET", format!("{to}?code=stolen&state="), None, 400),
        (
            "GET",
            format!("{to}?code=stolen&state={}", &state[1..]),
            None,
            400,
        ),
        ("GET", format!("{taken}&state=x"), None, 400),
        ("GET", format!("{taken}&code=mine"), None, 400),
        ("GET", format!("{to}?error=access_denied"), None, 400),
        ("GET", taken.replace("/callback", "/"), None, 404),
        ("POST", taken.clone(), None, 404),
        // A page of elsewhere whose name is this computer's address by now.
        ("GET", taken.clone(), Some("evil.example"), 404),
        (
            "GET",
            taken.clone(),
            Some(&*format!("localhost:{port}")),
            404,
        ),
    ] {
        let (says, page) = visit(method, &address, host).await;
        assert_eq!(says, status, "{method} {address} {host:?}");
        assert!(!page.contains("stolen") && !page.contains(&state), "{page}");
    }
    // Only this computer reaches it.
    assert!(!sending.state().is_final());
    assert!(asked.all().is_empty() && heard.all().is_empty());
    // And one that says nothing does not keep the browser out.
    let _quiet = Raw::connect(("127.0.0.1", port)).unwrap();
    assert_eq!(back(&page, &[("code", "mine")]).await.0, 200);
    done(end(&mut sending).await);
    assert_eq!(form(&asked.last())["code"], "mine");
}

/// The server that asks the person can send their browser on to another one, where the same person
/// says yes, with the same `state`: what comes back is of that one, and would be given to the first.
#[tokio::test]
async fn a_code_of_another_server_is_not_given_to_this_one() {
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let (api, heard) = pointing(vec![]).await;
    let (pages, _) = pointing(vec![]).await;
    let mut apart = of_a_person(&login);
    if let Oauth2::AuthorizationCode {
        authorization_url, ..
    } = &mut apart
    {
        *authorization_url = at(&pages, "/authorize");
    }
    let says = |issuer: &str| {
        let issuer = issuer.to_owned();
        Fake::that(move |page| {
            let issuer = issuer.clone();
            tokio::spawn(async move {
                back(&page, &[("code", "c0de"), ("iss", issuer.as_str())]).await
            });
            Ok(())
        })
    };
    let another = "https://another.test/its\u{1b}realm";
    let person = Person::new(Some(says(another)));
    let (failure, problem) = person.fails(with(at(&api, "/"), apart.clone())).await;
    let of_another = TokenProblem::OfAnother {
        by: at(&pages, ""),
        issuer: "https://another.test/its realm".into(),
    };
    assert_eq!(problem, of_another);
    assert!(failure.tokens.is_empty());
    assert!(asked.all().is_empty() && heard.all().is_empty());
    // It is of who has the page, or of who gives the token.
    for own in [&pages, &login] {
        let person = Person::new(Some(says(&at(own, "/realms/one"))));
        person.get(with(at(&api, "/"), apart.clone())).await;
        assert_eq!(form(&asked.last())["code"], "c0de");
    }
}

#[tokio::test]
async fn a_login_that_ends_badly_sends_nothing() {
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let (api, heard) = pointing(vec![]).await;
    let draft = || with(at(&api, "/"), of_a_person(&login));

    let no = Fake::that(|page| {
        tokio::spawn(async move {
            let says = [
                ("error", "access_denied"),
                ("error_description", "Ana said\u{1b}[31m no"),
            ];
            let (_, page) = back(&page, &says).await;
            assert!(page.contains("no permission"), "{page}");
        });
        Ok(())
    });
    let (failure, problem) = Person::new(Some(no)).fails(draft()).await;
    let denied = TokenProblem::Denied {
        by: at(&login, ""),
        error: "access_denied".into(),
        description: "Ana said [31m no".into(),
    };
    assert_eq!(problem, denied);
    assert!(failure.tokens.is_empty() && failure.timings.token.is_some());

    let broken = Fake::that(|_| Err(io::Error::other("no browser")));
    let (_, problem) = Person::new(Some(broken)).fails(draft()).await;
    assert!(
        matches!(problem, TokenProblem::NotOpened { .. }),
        "{problem:?}"
    );
    let (_, problem) = Person::new(None).fails(draft()).await;
    assert!(
        matches!(problem, TokenProblem::NotOpened { .. }),
        "{problem:?}"
    );

    // Something else has the port, and could be waiting for the code.
    let mut there = of_a_person(&login);
    if let Oauth2::AuthorizationCode { redirect_url, .. } = &mut there {
        *redirect_url = Some(at(&api, "/callback"));
    }
    let browser = Fake::yes("c");
    let person = Person::new(Some(browser.clone()));
    let (_, problem) = person.fails(with(at(&api, "/"), there)).await;
    assert!(
        matches!(&problem, TokenProblem::NotListening { address, .. } if *address == at(&api, "/callback")),
        "{problem:?}"
    );
    assert_eq!(browser.times(), 0);
    assert!(asked.all().is_empty() && heard.all().is_empty());
}

#[tokio::test]
async fn a_send_that_is_stopped_waits_for_nobody() {
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let (api, _) = pointing(vec![]).await;
    let browser = Fake::that(|_| Ok(()));
    let person = Person::new(Some(browser.clone()));
    let start = || -> Sending {
        let draft = with(at(&api, "/"), of_a_person(&login));
        match person.prepare(draft, "e", None).unwrap() {
            Step::Ready(ready) => ready.send(&person.client).0,
            other => panic!("{other:?}"),
        }
    };
    let mut first = start();
    until("the page is opened", || browser.times() == 1).await;
    let mut second = start();
    let waits = |state: &SendState| {
        matches!(
            state,
            SendState::Authorizing {
                step: TokenStep::Another,
                ..
            }
        )
    };
    second.states().wait_for(waits).await.unwrap();
    first.cancel();
    assert!(matches!(end(&mut first).await, SendState::Cancelled));
    let page = browser.opened.lock().unwrap()[0].clone();
    let page = Url::parse(&page).unwrap();
    let port = Url::parse(&parameter(&page, "redirect_uri"))
        .unwrap()
        .port()
        .unwrap();
    until("the port is closed", || {
        Raw::connect(("127.0.0.1", port)).is_err()
    })
    .await;
    // The one that waited asks now, with a page of its own.
    until("the page is opened", || browser.times() == 2).await;
    let page = browser.last();
    let mut third = start();
    third.states().wait_for(waits).await.unwrap();
    back(&page, &[("code", "c")]).await;
    done(end(&mut second).await);
    done(end(&mut third).await);
    assert_eq!((browser.times(), asked.all().len()), (2, 1));
}

#[tokio::test]
async fn a_token_that_is_over_is_renewed_without_the_person() {
    let over = ",\"expires_in\":\"1\"";
    let (login, asked) = tokens(&[
        &token("one", &format!("{over},\"refresh_token\":\"renew-1\"")),
        &token("two", &format!("{over},\"refresh_token\":\"renew-2\"")),
        &token("three", over),
        &says("400 Bad Request", "{\"error\":\"invalid_grant\"}"),
        &token("four", ""),
    ])
    .await;
    let (api, heard) = pointing(vec![]).await;
    let browser = Fake::yes("c");
    let person = Person::new(Some(browser.clone()));
    let send = || person.get(with(at(&api, "/"), of_a_person(&login)));
    let went_with = |token: &str| {
        let sent = heard.last();
        assert!(
            sent.contains(&format!("Authorization: Bearer {token}\n")),
            "{sent}"
        );
    };
    send().await;
    went_with("one");
    for (renews, token) in [("renew-1", "two"), ("renew-2", "three")] {
        let answer = send().await;
        assert_eq!(answer.tokens[0].with, AskedWith::Refresh);
        went_with(token);
        let says = form(&asked.last());
        assert_eq!(says["grant_type"], "refresh_token");
        assert_eq!(says["refresh_token"], renews);
        assert_eq!(says["client_id"], "shop-desktop");
        assert_eq!(says.len(), 3);
        assert!(!person.history_has(renews));
    }
    assert_eq!(browser.times(), 1);
    // The server gave no other the last time, and now it takes it no more: the person is asked.
    let answer = send().await;
    let how: Vec<_> = answer
        .tokens
        .iter()
        .map(|one| (one.with, one.given))
        .collect();
    assert_eq!(how, [(AskedWith::Refresh, false), (AskedWith::Code, true)]);
    assert_eq!(form(&asked.all()[3])["refresh_token"], "renew-2");
    went_with("four");
    assert_eq!(browser.times(), 2);
}

/// Who gives the tokens can be the API too, and say in an answer all that it gave.
#[tokio::test]
async fn what_renews_a_token_is_not_kept_before_it_is_used_either() {
    const RENEWS: &str = "renew-t0ken-1";
    let more = format!(",\"refresh_token\":\"{RENEWS}\"");
    let (login, asked) = tokens(&[&token(TOKEN, &more)]).await;
    let (other, there) = pointing(vec![]).await;
    let (api, _) = pointing(vec![
        ("/both", format!("200 OK\r\nX-Both: {TOKEN} {RENEWS}")),
        ("/away", found(at(&other, &format!("/?t={RENEWS}")))),
    ])
    .await;
    let person = Person::new(Some(Fake::yes("c0de")));
    let get = |path: &str| person.get(with(at(&api, path), of_a_person(&login)));
    // In the send that asks for it, and in one that finds it there.
    for _ in 0..2 {
        let answer = get("/both").await;
        let says = |(_, value): &(String, String)| value.contains(RENEWS);
        assert!(answer.head.headers.iter().any(says), "{:?}", answer.head);
        for secret in [TOKEN, RENEWS] {
            assert!(!person.history_has(secret), "{secret}");
        }
    }
    // Nor does an answer take it to another server.
    let answer = get("/away").await;
    assert!(answer.not_followed.is_some() && there.all().is_empty());
    assert!(!person.history_has(RENEWS));
    assert_eq!(asked.all().len(), 1);
}

#[tokio::test]
async fn a_no_is_for_all_that_wait_for_it() {
    let refused = says("401 Unauthorized", "{\"error\":\"invalid_client\"}");
    let (login, asked) = tokens(&[&token(TOKEN, ""), &refused]).await;
    let (api, heard) = pointing(vec![]).await;
    let browser = Fake::that(|_| Ok(()));
    let person = Person::new(Some(browser.clone()));
    let start = || -> Sending {
        let draft = with(at(&api, "/"), of_a_person(&login));
        match person.prepare(draft, "e", None).unwrap() {
            Step::Ready(ready) => ready.send(&person.client).0,
            other => panic!("{other:?}"),
        }
    };
    let mut first = start();
    until("the page is opened", || browser.times() == 1).await;
    let mut waiting = [start(), start()];
    for one in &mut waiting {
        let waits = |state: &SendState| {
            matches!(
                state,
                SendState::Authorizing {
                    step: TokenStep::Another,
                    ..
                }
            )
        };
        one.states().wait_for(waits).await.unwrap();
    }
    back(&browser.last(), &[("error", "access_denied")]).await;
    let [second, third] = &mut waiting;
    for one in [&mut first, second, third] {
        match end(one).await {
            SendState::Failed(failure) => assert!(
                matches!(
                    &failure.error.problem,
                    SendProblem::Token { problem: TokenProblem::Denied { error, .. }, .. }
                        if error == "access_denied"
                ),
                "{failure:?}"
            ),
            other => panic!("{other:?}"),
        }
    }
    // No other page was opened for the ones that waited.
    assert_eq!(browser.times(), 1);
    assert!(asked.all().is_empty() && heard.all().is_empty());
    // One that the person sends later asks again.
    let mut later = start();
    until("the page is opened", || browser.times() == 2).await;
    back(&browser.last(), &[("code", "c")]).await;
    done(end(&mut later).await);
}

#[tokio::test]
async fn what_renews_a_token_is_kept_while_its_server_is_busy() {
    let over = ",\"expires_in\":\"1\",\"refresh_token\":\"renew\"";
    let (login, asked) = tokens(&[
        &token("one", over),
        &says("503 Service Unavailable", "<html>Later</html>"),
        &says("400 Bad Request", "{\"error\":\"temporarily_unavailable\"}"),
        &token("two", over),
        &says("400 Bad Request", "{\"error\":\"unauthorized_client\"}"),
        &token("three", ""),
    ])
    .await;
    let (api, heard) = pointing(vec![]).await;
    let browser = Fake::yes("c");
    let person = Person::new(Some(browser.clone()));
    let draft = || with(at(&api, "/"), of_a_person(&login));
    person.get(draft()).await;
    for expected in [
        TokenProblem::NotAnAnswer { status: 503 },
        TokenProblem::Refused {
            error: "temporarily_unavailable".into(),
            description: String::new(),
        },
    ] {
        assert_eq!(person.fails(draft()).await.1, expected);
    }
    // The person sends it once more, and is not asked.
    person.get(draft()).await;
    assert!(heard.last().contains("Bearer two"));
    assert_eq!(browser.times(), 1);
    // Another no is for good: that send fails, and the next one starts again.
    person.fails(draft()).await;
    person.get(draft()).await;
    assert!(heard.last().contains("Bearer three"));
    assert_eq!((browser.times(), asked.all().len()), (2, 6));
}

#[tokio::test]
async fn a_request_that_is_refused_is_not_sent_again() {
    let (login, asked) = tokens(&[&token("one", ""), &token("two", "")]).await;
    let (api, heard) = pointing(vec![("/no", "401 Unauthorized".into())]).await;
    let person = Person::new(None);
    let answer = person
        .get(with(at(&api, "/no"), of_a_program(&login)))
        .await;
    assert_eq!(answer.head.status, 401);
    assert_eq!((heard.all().len(), asked.all().len()), (1, 1));
    // The person sends it again, and it is with another.
    person
        .get(with(at(&api, "/no"), of_a_program(&login)))
        .await;
    assert!(heard.last().contains("Bearer two"));
    assert_eq!((heard.all().len(), asked.all().len()), (2, 2));
}

#[tokio::test]
async fn what_a_server_of_tokens_says_takes_nothing_with_it() {
    let (other, there) = pointing(vec![]).await;
    let (api, heard) = pointing(vec![]).await;
    let person = Person::new(None);
    let who = STANDARD.encode("shop+%26+co:s3cr3t+of+the%3Aclient%2F%2B");
    let echo = says(
        "401 Unauthorized",
        &format!(
            "{{\"error\":\"invalid_client\",\"error_description\":\"{SECRET} is wrong: {who}\"}}"
        ),
    );
    let refused = |error: &str, description: &str| TokenProblem::Refused {
        error: error.into(),
        description: description.into(),
    };
    let not_one = |status| TokenProblem::NotAnAnswer { status };
    let page = says("200 OK", "<html>Sign in</html>");
    let huge = says("200 OK", &format!("{{\"a\":\"{}\"}}", "x".repeat(300_000)));
    for (answer, expected) in [
        (echo, refused("invalid_client", "*** is wrong: ***")),
        // Followed, it would take the secret to another server.
        (
            says(
                &format!("307 Temporary Redirect\r\nLocation: {}", at(&other, "/t")),
                "",
            ),
            not_one(307),
        ),
        (page, not_one(200)),
        (huge, not_one(200)),
        (says("200 OK", "{\"access_token\":\"\"}"), not_one(200)),
        (
            says("200 OK", "{\"access_token\":\"a\\r\\nX-Other: b\"}"),
            not_one(200),
        ),
        (
            says("500 Internal Server Error", "{\"access_token\":\"a\"}"),
            not_one(500),
        ),
        (
            says("200 OK", "{\"error\":\"slow_down\"}"),
            refused("slow_down", ""),
        ),
        (
            says("200 OK", "{\"access_token\":\"a\",\"token_type\":\"mac\"}"),
            TokenProblem::NotBearer { kind: "mac".into() },
        ),
        (
            says(
                "200 OK",
                "{\"access_token\":\"one-t0ken\",\"refresh_token\":\"renew-it\",\"token_type\":\"renew-it\"}",
            ),
            TokenProblem::NotBearer { kind: "***".into() },
        ),
    ] {
        let (login, asked) = tokens(&[&answer]).await;
        let (failure, problem) = person
            .fails(with(at(&api, "/"), of_a_program(&login)))
            .await;
        assert_eq!(problem, expected);
        assert!(!failure.tokens[0].given);
        assert_eq!(asked.all().len(), 1);
    }
    let closed = closed_port().await;
    let gone = Oauth2::ClientCredentials {
        token_url: format!("http://127.0.0.1:{closed}/token"),
        client_id: "c".into(),
        client_secret: "{{kept}}".into(),
        scope: None,
    };
    let (failure, problem) = person.fails(with(at(&api, "/"), gone)).await;
    assert!(matches!(problem, TokenProblem::NotAsked(_)), "{problem:?}");
    assert!(failure.tokens.is_empty());
    assert!(there.all().is_empty() && heard.all().is_empty());
    assert!(!person.history_has(SECRET) && !person.history_has(&who));
}

#[tokio::test]
async fn a_token_does_not_follow_an_answer_to_another_server() {
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let (other, there) = pointing(vec![("/taken", "401 Unauthorized".into())]).await;
    let to = at(&other, "/taken");
    let in_it = at(&other, &format!("/?t={TOKEN}"));
    let (api, here) = pointing(vec![
        ("/a", found("/b")),
        ("/b", found(&to)),
        ("/c", found(&in_it)),
    ])
    .await;
    let person = Person::new(None);
    let answer = person.get(with(at(&api, "/a"), of_a_program(&login))).await;
    assert_eq!(answer.hops.len(), 2);
    assert!(here.last().starts_with("GET /b") && here.last().contains(TOKEN));
    let sent = there.last();
    assert!(
        !sent.contains(TOKEN) && !sent.contains("Authorization"),
        "{sent}"
    );
    // Its 401 says nothing of a token that it was not sent.
    let answer = person.get(with(at(&api, "/c"), of_a_program(&login))).await;
    assert_eq!(asked.all().len(), 1);
    assert!(answer.not_followed.is_some() && there.all().len() == 1);
    assert!(!person.history_has(TOKEN));
}

#[tokio::test]
async fn each_environment_has_its_own() {
    let (login, asked) = tokens(&[&token("one", ""), &token("two", "")]).await;
    let (api, heard) = pointing(vec![]).await;
    let person = Person::new(None);
    person.environment("other", "", "");
    let draft = || with(at(&api, "/"), of_a_program(&login));
    done(person.send(draft(), "e").await);
    done(person.send(draft(), "other").await);
    assert_eq!(asked.all().len(), 2);
    assert!(heard.last().contains("Bearer two"));
    done(person.send(draft(), "e").await);
    assert!(heard.last().contains("Bearer one"));
}

#[tokio::test]
async fn neither_is_told_anything_outside_the_hosts_of_the_environment() {
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let (api, heard) = pointing(vec![]).await;
    let person = Person::new(Some(Fake::yes("c")));
    let program = || with(at(&api, "/"), of_a_program(&login));
    let public = || with(at(&api, "/"), of_a_person(&login));
    let own = |server: &Server| format!("\"127.0.0.1:{}\"", server.port);
    for (hosts, outside) in [(own(&api), &login), (own(&login), &api)] {
        person.environment("e", &format!("hosts = [{hosts}]"), "");
        let refused = person.prepare(program(), "e", None).unwrap_err();
        assert_eq!(
            refused,
            NotSent::SecretElsewhere {
                names: vec!["kept".into()],
                to: at(outside, "")
            }
        );
        // With no secret, the token and what renews it are one.
        let refused = person.prepare(public(), "e", None).unwrap_err();
        let to = at(outside, "");
        assert_eq!(refused, NotSent::TokenElsewhere { to });
    }
    let both = format!("hosts = [{}, {}]", own(&api), own(&login));
    person.environment("e", &both, "");
    assert!(asked.all().is_empty() && heard.all().is_empty());
    person.get(program()).await;
    person.get(public()).await;
}

/// The page that the browser opens is where the person says who they are.
#[tokio::test]
async fn the_browser_opens_no_page_outside_the_hosts_of_the_environment() {
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let (api, heard) = pointing(vec![]).await;
    let browser = Fake::yes("c0de");
    let person = Person::new(Some(browser.clone()));
    let own = |server: &Server| format!("\"127.0.0.1:{}\"", server.port);
    let hosts = format!("hosts = [{}, {}]", own(&api), own(&login));
    person.environment("e", &hosts, "evil = \"https://evil.test\"");
    let asks_at = |page: &str, secret: Option<&str>| {
        let mut oauth = of_a_person(&login);
        if let Oauth2::AuthorizationCode {
            authorization_url,
            client_secret,
            ..
        } = &mut oauth
        {
            *authorization_url = page.to_owned();
            *client_secret = secret.map(Into::into);
        }
        with(at(&api, "/"), oauth)
    };
    for (page, to) in [
        ("https://evil.test/authorize", "https://evil.test"),
        ("{{evil}}/authorize", "https://evil.test"),
        // Another port of the same one is another server.
        ("http://127.0.0.1:1/authorize", "http://127.0.0.1:1"),
        (
            "https://127.0.0.1.evil.test/",
            "https://127.0.0.1.evil.test",
        ),
    ] {
        for secret in [None, Some("{{kept}}")] {
            let refused = person.prepare(asks_at(page, secret), "e", None);
            let elsewhere = NotSent::LoginElsewhere { to: to.into() };
            assert_eq!(refused.map(|_| ()), Err(elsewhere), "{page}");
        }
    }
    assert_eq!(browser.times(), 0);
    assert!(asked.all().is_empty() && heard.all().is_empty());
    person.get(asks_at(&at(&login, "/authorize"), None)).await;
    assert_eq!(browser.times(), 1);
}

#[tokio::test]
async fn a_folders_token_is_only_for_its_server() {
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let (api, heard) = pointing(vec![]).await;
    let (other, there) = pointing(vec![]).await;
    let person = Person::new(None);
    let folder = format!(
        "base_url = \"{}\"\n[auth]\ntype = \"oauth2\"\ngrant = \"client_credentials\"\n\
         token_url = \"{}\"\nclient_id = \"c\"\nclient_secret = \"{{{{kept}}}}\"\n",
        at(&api, ""),
        at(&login, "/token")
    );
    let get = |address: String| Draft {
        method: "GET".into(),
        address,
        ..Draft::default()
    };
    let refused = person
        .prepare(get(at(&other, "/")), "e", Some(&folder))
        .unwrap_err();
    assert!(
        matches!(&refused, NotSent::Draft(DraftProblem::CredentialElsewhere { name, .. }) if name == "Authorization"),
        "{refused:?}"
    );
    assert!(asked.all().is_empty() && there.all().is_empty());
    let Step::Ready(ready) = person
        .prepare(get("/mine".into()), "e", Some(&folder))
        .unwrap()
    else {
        panic!("it asks nothing");
    };
    done(end(&mut ready.send(&person.client).0).await);
    assert!(heard.last().contains(&format!("Bearer {TOKEN}")));
}

#[tokio::test]
async fn a_secret_is_not_in_what_a_token_is_asked_for_with_in_the_open() {
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let person = Person::new(Some(Fake::yes("c")));
    let own = at(&login, "");
    let code = |authorization: &str, token: &str, client: &str, scope: &str| {
        let oauth = Oauth2::AuthorizationCode {
            authorization_url: authorization.into(),
            token_url: token.into(),
            client_id: client.into(),
            client_secret: None,
            scope: Some(scope.into()),
            redirect_url: None,
        };
        person
            .prepare(with(own.clone(), oauth), "e", None)
            .map(|_| ())
    };
    let secret = "{{kept}}";
    let with_it = format!("{own}/?a={secret}");
    let in_login = NotSent::SecretInLogin {
        name: "kept".into(),
    };
    for refused in [
        code(&with_it, &own, "c", "s"),
        code(&own, &with_it, "c", "s"),
        code(&own, &own, secret, "s"),
        code(&own, &own, "c", secret),
        // A server that a secret names would be told it by a name server.
        code(&own, &format!("https://{secret}.evil.test/"), "c", "s"),
    ] {
        assert_eq!(refused.unwrap_err(), in_login);
    }
    for (address, token, client, problem) in [
        (
            "ftp://a",
            &*own,
            "c",
            DraftProblem::OauthAddress {
                field: OauthAddress::Authorization,
            },
        ),
        (
            &*own,
            "https://me:pass@login.test/",
            "c",
            DraftProblem::OauthAddress {
                field: OauthAddress::Token,
            },
        ),
        (
            &*own,
            "https://login.test/#a",
            "c",
            DraftProblem::OauthAddress {
                field: OauthAddress::Token,
            },
        ),
        // Its own `state` would be the first of two.
        (
            "https://login.test/?state=mine",
            &*own,
            "c",
            DraftProblem::OauthParameter {
                name: "state".into(),
            },
        ),
        (&*own, &*own, "", DraftProblem::NoClient),
    ] {
        let refused = code(address, token, client, "s").unwrap_err();
        assert_eq!(refused, NotSent::Draft(problem));
    }
    assert!(asked.all().is_empty());
}

/// Anybody on the way would read what is said there, or say something else in its place.
#[tokio::test]
async fn what_is_asked_in_clear_does_not_leave_this_computer() {
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let browser = Fake::yes("c0de");
    let person = Person::new(Some(browser.clone()));
    person.environment("e", "", "login = \"http://login.test\"");
    let own = at(&login, "/");
    let program = |token: &str| Oauth2::ClientCredentials {
        token_url: token.into(),
        client_id: "c".into(),
        client_secret: "{{kept}}".into(),
        scope: None,
    };
    let code = |authorization: &str, token: &str| Oauth2::AuthorizationCode {
        authorization_url: authorization.into(),
        token_url: token.into(),
        client_id: "c".into(),
        client_secret: None,
        scope: None,
        redirect_url: None,
    };
    let prepared = |oauth| {
        let step = person.prepare(with(own.clone(), oauth), "e", None);
        step.map(|_| ())
    };
    for (address, to) in [
        ("http://login.test/token", "http://login.test"),
        ("{{login}}/token", "http://login.test"),
        ("http://192.168.1.2:8080/", "http://192.168.1.2:8080"),
        ("http://0.0.0.0/", "http://0.0.0.0"),
        ("http://[2001:db8::1]/", "http://[2001:db8::1]"),
        ("http://127.0.0.1.evil.test/", "http://127.0.0.1.evil.test"),
        ("http://localhost.evil.test/", "http://localhost.evil.test"),
    ] {
        let in_clear = |field| {
            let to = to.to_owned();
            Err(NotSent::Draft(DraftProblem::OauthInClear { field, to }))
        };
        let token = in_clear(OauthAddress::Token);
        assert_eq!(prepared(program(address)), token, "{address}");
        assert_eq!(prepared(code(&own, address)), token, "{address}");
        let page = in_clear(OauthAddress::Authorization);
        assert_eq!(prepared(code(address, &own)), page, "{address}");
    }
    for address in [
        "https://login.test/token",
        "http://localhost:1/token",
        "http://127.0.0.2/token",
        "http://[::1]/token",
    ] {
        assert_eq!(prepared(program(address)), Ok(()), "{address}");
        assert_eq!(prepared(code(address, address)), Ok(()), "{address}");
    }
    assert!(asked.all().is_empty() && browser.times() == 0);
}

/// A redirect to anywhere but this computer would take the code there.
#[tokio::test]
async fn the_browser_comes_back_only_here() {
    let (login, _) = tokens(&[&token(TOKEN, "")]).await;
    let person = Person::new(Some(Fake::yes("c")));
    for to in [
        "https://evil.example/callback",
        "http://127.0.0.1.evil.example/callback",
        "http://127.0.0.1@evil.example/callback",
        "http://localhost/callback",
        "http://0.0.0.0/callback",
        "http://[::1]/callback",
        "http://127.0.0.1/callback?to=evil",
        "http://127.0.0.1/call\\back",
        "myapp://callback",
    ] {
        let mut oauth = of_a_person(&login);
        if let Oauth2::AuthorizationCode { redirect_url, .. } = &mut oauth {
            *redirect_url = Some(to.into());
        }
        let refused = person.prepare(with(at(&login, "/"), oauth), "e", None);
        assert_eq!(
            refused.map(|_| ()).unwrap_err(),
            NotSent::Draft(DraftProblem::NotRedirect),
            "{to}"
        );
    }
}

#[tokio::test]
async fn an_environment_that_asks_asks_before_the_token_too() {
    let (login, asked) = tokens(&[&token(TOKEN, "")]).await;
    let (api, heard) = pointing(vec![]).await;
    let person = Person::new(None);
    person.write(
        "connection-types.toml",
        "schema_version = 1\n[types.every]\nname = \"Every\"\ntone = \"red\"\nconfirm_execution = true\n",
    );
    person.environment("e", "env = \"every\"", "");
    let step = || {
        let draft = with(at(&api, "/"), of_a_program(&login));
        match person.prepare(draft, "e", None).unwrap() {
            Step::Ask(question) => question,
            other => panic!("{other:?}"),
        }
    };
    let question = step();
    assert_eq!(question.token_from(), Some(at(&login, "")));
    assert_eq!(question.login_at(), None);
    drop(question);
    // With a person, it says whose page the browser would open too.
    let mut oauth = of_a_person(&login);
    if let Oauth2::AuthorizationCode {
        authorization_url, ..
    } = &mut oauth
    {
        *authorization_url = "https://pages.test:8443/authorize?a=b".into();
    }
    match person.prepare(with(at(&api, "/"), oauth), "e", None) {
        Ok(Step::Ask(question)) => {
            assert_eq!(question.token_from(), Some(at(&login, "")));
            let page = Some("https://pages.test:8443".into());
            assert_eq!(question.login_at(), page);
        }
        other => panic!("{other:?}"),
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(asked.all().is_empty() && heard.all().is_empty());
    let ready = step().yes().unwrap();
    done(end(&mut ready.send(&person.client).0).await);
}

/// What an environment says of its server is not said of the one that gives the token.
#[tokio::test(flavor = "multi_thread")]
async fn who_gives_the_token_is_always_verified_and_is_not_told_who_this_is() {
    let mut authority = Authority::new();
    let shown = Heard::default();
    let server = secure_login(&authority, shown.clone()).await;
    let (api, heard) = pointing(vec![]).await;
    let oauth = Oauth2::ClientCredentials {
        token_url: format!("https://localhost:{}/token", server.port),
        client_id: "c".into(),
        client_secret: "{{kept}}".into(),
        scope: None,
    };
    let person = Person::new(None);
    person.environment("e", "[tls]\nverify = false", "");
    let (_, problem) = person.fails(with(at(&api, "/"), oauth.clone())).await;
    assert!(
        matches!(&problem, TokenProblem::NotAsked(problem) if matches!(**problem, SendProblem::Tls { .. })),
        "{problem:?}"
    );
    assert!(shown.all().is_empty() && heard.all().is_empty());

    person.write("environments/ca.pem", &authority.pem());
    person.environment("e", "[tls]\nauthorities = [\"ca.pem\"]", "");
    person.get(with(at(&api, "/"), oauth)).await;
    assert_eq!(shown.all().len(), 1);

    // One that wants a certificate is not given the environment's, which is for its servers.
    authority.asks_who = true;
    let shown = Heard::default();
    let server = secure_login(&authority, shown.clone()).await;
    let (certificate, key) = authority.client();
    person.write("environments/me.pem", &certificate);
    person.write("environments/me.key", &key);
    person.environment(
        "e",
        "[tls]\nauthorities = [\"ca.pem\"]\nclient_certificate = \"me.pem\"\nclient_key = \"me.key\"",
        "",
    );
    let oauth = Oauth2::ClientCredentials {
        token_url: format!("https://localhost:{}/token", server.port),
        client_id: "c".into(),
        client_secret: "{{kept}}".into(),
        scope: None,
    };
    person.fails(with(at(&api, "/"), oauth)).await;
    assert!(shown.all().is_empty());
}

async fn secure_login(authority: &Authority, shown: Heard) -> Server {
    secure(
        authority,
        &["localhost"],
        VALID,
        &["http/1.1"],
        move |request| {
            let shown = shown.clone();
            async move {
                shown.note(format!("{} {}", request.method(), request.uri()));
                let body = format!("{{\"access_token\":\"{TOKEN}\"}}");
                Ok(Response::new(Pieces::whole(body)))
            }
        },
    )
    .await
}
