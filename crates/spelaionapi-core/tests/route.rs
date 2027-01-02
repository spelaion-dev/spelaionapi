//! Sending through a network profile, from its file to the server: by a proxy of the test's own
//! and, the ones that are ignored, by the two bastions of `testing/docker`:
//!
//! ```sh
//! docker compose -f testing/docker/compose.yaml up -d --build --wait
//! cargo test -p spelaionapi-core --test route -- --ignored
//! ```

mod real_folder;
mod servers;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::Disconnect;
use russh::keys::{Algorithm, PrivateKey};
use russh::server::{Auth, ChannelOpenHandle, Msg, Response, Session};
use servers::{Server, parrot, server, text};
use spelaion_files::Secret;
use spelaion_files::keychain::{Keychain, KeychainError};
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::agents::{AgentLimits, Agents, Asked as AskedByAgent, Refused, Stopped};
use spelaionapi_core::collections::Options;
use spelaionapi_core::environments::{
    EnvironmentsFolder, NotSent, RequestOf, Step, TunnelProblem, Unsent,
};
use spelaionapi_core::history::{BodyKept, History, Past};
use spelaionapi_core::known_hosts::{NotForgotten, forget_server, known_servers};
use spelaionapi_core::proxy::{PersonsProxy, ProxyFor, SystemProxy, SystemProxyError};
use spelaionapi_core::send::{
    Answer, Arrival, Asked, Client, Draft, Failure, Phase, RouteAnswer, RouteProblem,
    RouteQuestion, RouteStep, Said, SendProblem, SendState, Sending,
};
use spelaionapi_core::trust::{Review, TrustedFolders};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};

const PASSWORD: &str = "hunter2-of-the-proxy";

#[derive(Default)]
struct Memory(Mutex<BTreeMap<String, String>>);

impl Keychain for Memory {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        Ok(self.0.lock().unwrap().get(entry).map(Secret::new))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        let secret = secret.expose().to_owned();
        self.0.lock().unwrap().insert(entry.to_owned(), secret);
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.0.lock().unwrap().remove(entry);
        Ok(())
    }
}

/// A person, a team's folder and what the person's client keeps open.
struct Person {
    dir: tempfile::TempDir,
    keychain: Arc<Memory>,
    client: Client,
    /// In seconds, to be connected.
    limit: Option<u32>,
}

impl Person {
    fn new() -> Self {
        let person = Self {
            dir: real_folder::real_folder(),
            keychain: Arc::default(),
            client: Client::new(),
            limit: None,
        };
        std::fs::create_dir_all(person.personal()).unwrap();
        std::fs::create_dir_all(person.team()).unwrap();
        person
    }

    fn personal(&self) -> PathBuf {
        self.dir.path().join("personal")
    }

    fn team(&self) -> PathBuf {
        self.dir.path().join("repo/.spelaion")
    }

    fn write(&self, folder: &Path, file: &str, text: &str) {
        let file = folder.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, format!("schema_version = 1\n{text}")).unwrap();
    }

    /// The person's environment `id`, which goes by their profile `way`.
    fn environment(&self, id: &str) {
        let says = "tunnel = \"way\"";
        self.write(&self.personal(), &format!("environments/{id}.toml"), says);
    }

    fn profile(&self, says: &str) {
        self.write(&self.personal(), "tunnels/way.toml", says);
    }

    fn sources(&self) -> SecretSources {
        SecretSources {
            keychain: self.keychain.clone(),
            environment: Arc::new(|name| (name == "HOP_USER").then(|| "spelaion".to_owned())),
            ..SecretSources::system()
        }
    }

    fn step(&self, folder: &EnvironmentsFolder, id: &str, address: &str) -> Result<Step, NotSent> {
        let unsent = Unsent {
            draft: Draft {
                method: "GET".into(),
                address: address.into(),
                options: Options {
                    connect_timeout: self.limit,
                    ..Options::default()
                },
                ..Draft::default()
            },
            given: None,
            environment: Some(folder.open(id).unwrap()),
            request: RequestOf::New,
            proxy: PersonsProxy::directly(),
            trusted: Some(self.trusted()),
        };
        unsent.prepare(&self.sources())
    }

    fn trusted(&self) -> TrustedFolders {
        TrustedFolders::new(&self.personal())
    }

    #[track_caller]
    fn sends(&self, folder: &EnvironmentsFolder, id: &str, address: &str) -> Sending {
        match self.step(folder, id, address).unwrap() {
            Step::Ready(ready) => ready.send(&self.client).0,
            other => panic!("{other:?}"),
        }
    }

    /// Sends in one of the person's environments.
    #[track_caller]
    fn send(&self, id: &str, address: &str) -> Sending {
        self.sends(&EnvironmentsFolder::personal(&self.personal()), id, address)
    }

    #[track_caller]
    fn refused(&self, address: &str) -> TunnelProblem {
        let folder = EnvironmentsFolder::personal(&self.personal());
        match self.step(&folder, "e", address) {
            Err(NotSent::Tunnel { problem, .. }) => *problem,
            other => panic!("{other:?}"),
        }
    }

    fn teams(&self) -> EnvironmentsFolder {
        EnvironmentsFolder::team(&self.team(), &self.personal())
    }

    /// What has to be reviewed before it is sent in the team's environment `e`.
    #[track_caller]
    fn untrusted(&self) -> Vec<String> {
        match self.step(&self.teams(), "e", "http://inside.test/") {
            Err(NotSent::NotTrusted(review)) => items(&review),
            other => panic!("{other:?}"),
        }
    }

    fn trust(&self) {
        let review = self.trusted().review(&self.team()).unwrap();
        self.trusted().trust(&review).unwrap();
    }
}

fn items(review: &Review) -> Vec<String> {
    let items = review.items().iter();
    items.map(|one| one.item().to_owned()).collect()
}

/// Its next question, or how it ended.
async fn next(sending: &Sending) -> Result<Arc<Asked>, SendState> {
    let mut states = sending.states();
    let wait = states.wait_for(|state| matches!(state, SendState::Asking(_)) || state.is_final());
    let state = tokio::time::timeout(Duration::from_secs(40), wait).await;
    match state.expect("neither asked nor ended").unwrap().clone() {
        SendState::Asking(asked) => Ok(asked),
        ended => Err(ended),
    }
}

/// Answers `question`, and waits until it is not asked any more.
async fn says(sending: &Sending, question: &Asked, answer: RouteAnswer) {
    assert!(sending.answer(question.number, answer));
    let is_asked =
        |state: &SendState| matches!(state, SendState::Asking(now) if **now == *question);
    let mut states = sending.states();
    states.wait_for(|state| !is_asked(state)).await.unwrap();
}

async fn asked(sending: &Sending) -> Arc<Asked> {
    next(sending).await.unwrap_or_else(|end| panic!("{end:?}"))
}

async fn done(sending: &Sending) -> Arc<Answer> {
    match next(sending).await {
        Err(SendState::Done(answer)) => answer,
        other => panic!("{other:?}"),
    }
}

async fn failed(sending: &Sending) -> Arc<Failure> {
    match next(sending).await {
        Err(SendState::Failed(failure)) => failure,
        other => panic!("{other:?}"),
    }
}

/// A SOCKS5 proxy. `*.test` is `server`, and only it knows; any other name is nobody.
struct Proxy {
    port: u16,
    /// What each connection asked for.
    asked: Arc<Mutex<Vec<String>>>,
}

impl Proxy {
    async fn to(server: &Server, wants_password: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let (all, to) = (asked.clone(), server.port);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(attend(stream, to, wants_password, all.clone()));
            }
        });
        Self { port, asked }
    }

    fn profile(&self, more: &str) -> String {
        let port = self.port;
        format!("[proxy]\ntype = \"socks5\"\nhost = \"127.0.0.1\"\nport = {port}\n{more}")
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

/// `None`: whoever it is left, or was not let in.
async fn attend(
    mut stream: TcpStream,
    to: u16,
    wants_password: bool,
    asked: Arc<Mutex<Vec<String>>>,
) -> Option<()> {
    async fn text(stream: &mut TcpStream) -> Option<String> {
        let mut text = vec![0; stream.read_u8().await.ok()?.into()];
        stream.read_exact(&mut text).await.ok()?;
        Some(String::from_utf8(text).unwrap())
    }
    stream.read_u8().await.ok()?;
    text(&mut stream).await?;
    let method = if wants_password { 2 } else { 0 };
    stream.write_all(&[5, method]).await.ok()?;
    if wants_password {
        stream.read_u8().await.ok()?;
        text(&mut stream).await?;
        let is_right = text(&mut stream).await? == PASSWORD;
        stream.write_all(&[1, u8::from(!is_right)]).await.ok()?;
        if !is_right {
            return None;
        }
    }
    let mut request = [0; 4];
    stream.read_exact(&mut request).await.ok()?;
    assert_eq!(request[3], 3, "not a name: {request:?}");
    let name = text(&mut stream).await?;
    let port = stream.read_u16().await.ok()?;
    let is_known = name.ends_with(".test");
    asked.lock().unwrap().push(format!("{name}:{port}"));
    let reply = if is_known { 0 } else { 4 };
    let reply = [5, reply, 0, 1, 0, 0, 0, 0, 0, 0];
    stream.write_all(&reply).await.ok()?;
    if is_known {
        let mut server = TcpStream::connect(("127.0.0.1", to)).await.ok()?;
        copy_bidirectional(&mut stream, &mut server).await.ok()?;
    }
    Some(())
}

#[tokio::test]
async fn a_name_is_looked_up_at_the_far_end_and_never_here() {
    let server = parrot().await;
    let proxy = Proxy::to(&server, false).await;
    let person = Person::new();
    person.environment("e");
    person.profile(&proxy.profile(""));
    let answer = done(&person.send("e", "http://inside.test/a")).await;
    assert_eq!(text(&answer), "GET /a HTTP/1.1");
    assert_eq!(proxy.asked(), ["inside.test:80"]);
    assert!(answer.timings.route.is_some());
    assert!(answer.timings.dns.is_none(), "it was looked up here");
    assert!(answer.timings.tcp.is_some());

    // The same connection does for the next one.
    let answer = done(&person.send("e", "http://inside.test/b")).await;
    assert_eq!((answer.timings.route, answer.timings.tcp), (None, None));
    assert_eq!(server.seen.connections(), 1);
    // And the same way, for another server.
    let answer = done(&person.send("e", "http://another.test:81/")).await;
    assert!(answer.timings.route.is_none() && answer.timings.tcp.is_some());
    assert_eq!(proxy.asked()[1..], ["another.test:81"]);
}

#[tokio::test]
async fn a_connection_is_of_its_way_and_of_its_environment() {
    let server = parrot().await;
    let proxy = Proxy::to(&server, false).await;
    let person = Person::new();
    for id in ["e", "other"] {
        person.environment(id);
    }
    person.write(&person.personal(), "environments/direct.toml", "");
    person.profile(&proxy.profile(""));
    let address = format!("http://localhost.test:{}/", server.port);
    done(&person.send("e", &address)).await;
    let other = done(&person.send("other", &address)).await;
    assert!(other.timings.route.is_some(), "the way of another");
    assert_eq!(server.seen.connections(), 2);
    // The name means nothing here: with no profile it does not go by what is open.
    let failure = failed(&person.send("direct", &address)).await;
    assert_eq!(failure.error.phase, Phase::Dns);

    // With another profile of the same name, the way is another.
    let second = Proxy::to(&server, false).await;
    person.profile(&second.profile(""));
    done(&person.send("e", &address)).await;
    assert_eq!((proxy.asked().len(), second.asked().len()), (2, 1));
}

#[tokio::test]
async fn an_error_on_the_way_says_where_and_nothing_goes_directly() {
    let server = parrot().await;
    let proxy = Proxy::to(&server, false).await;
    let person = Person::new();
    person.environment("e");
    person.profile(&proxy.profile(""));
    // This machine does reach that one.
    let here = format!("http://localhost:{}/", server.port);
    let failure = failed(&person.send("e", &here)).await;
    assert_eq!(failure.error.phase, Phase::Tcp);
    assert_eq!(failure.error.arrival, Arrival::No);
    assert!(
        matches!(&failure.error.problem, SendProblem::NotReachedFromRoute { host, .. }
            if host == "localhost"),
        "{failure:?}"
    );

    let closed = servers::closed_port();
    let port = closed.number;
    person.profile(&format!(
        "[[hops]]\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"x\""
    ));
    let failure = failed(&person.send("e", &here)).await;
    assert_eq!(failure.error.phase, Phase::Route);
    let SendProblem::Route(error) = &failure.error.problem else {
        panic!("{failure:?}");
    };
    assert_eq!((error.step, &*error.host), (RouteStep::Hop(1), "127.0.0.1"));
    assert_eq!(server.seen.connections(), 0);
}

#[tokio::test]
async fn what_the_person_takes_to_answer_is_of_no_time_nor_limit() {
    let server = parrot().await;
    let proxy = Proxy::to(&server, true).await;
    let person = Person {
        limit: Some(1),
        ..Person::new()
    };
    person.environment("e");
    person.profile(&proxy.profile("user = \"me\"\npassword = { secret = \"keychain\" }"));
    let sending = person.send("e", "http://inside.test/");
    let question = asked(&sending).await;
    assert!(
        matches!(&question.question, RouteQuestion::ProxyPassword { user, can_be_kept: true, .. }
            if user == "me"),
        "{question:?}"
    );
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let answer = |secret: &str| RouteAnswer::Text {
        secret: Secret::new(secret),
        keep: true,
    };
    // Neither a yes nor an answer to another question is one to this.
    assert!(!sending.answer(question.number, RouteAnswer::Yes));
    assert!(!sending.answer(question.number + 1, answer(PASSWORD)));
    says(&sending, &question, answer(PASSWORD)).await;
    let route = done(&sending).await.timings.route.unwrap();
    assert!(route < Duration::from_millis(1000), "{route:?}");
    let entry = "~/tunnel/way/proxy/password";
    let kept = person.keychain.0.lock().unwrap().clone();
    assert_eq!(kept.get(entry).map(String::as_str), Some(PASSWORD));

    // Without having been let in there is nothing to keep, and a no sends nothing.
    person.keychain.0.lock().unwrap().clear();
    let other = Person {
        client: Client::new(),
        ..person
    };
    let sending = other.send("e", "http://inside.test/");
    let question = asked(&sending).await;
    says(&sending, &question, answer("wrong")).await;
    let failure = failed(&sending).await;
    assert_eq!(failure.error.phase, Phase::Route);
    assert!(!format!("{failure:?}").contains("wrong"));
    assert!(other.keychain.0.lock().unwrap().is_empty());
    let sending = other.send("e", "http://inside.test/");
    let question = asked(&sending).await;
    says(&sending, &question, RouteAnswer::No).await;
    assert!(matches!(next(&sending).await, Err(SendState::Cancelled)));
    assert_eq!(server.seen.connections(), 1);
}

/// Says `secret` to a question that wants a text.
fn typed(secret: &str, keep: bool) -> RouteAnswer {
    let secret = Secret::new(secret);
    RouteAnswer::Text { secret, keep }
}

impl Person {
    /// The same one, once the app is started again.
    fn again(self) -> Self {
        Self {
            client: Client::new(),
            ..self
        }
    }

    fn kept(&self) -> BTreeMap<String, String> {
        self.keychain.0.lock().unwrap().clone()
    }

    /// Sends, answers the only question with `secret`, which it keeps, and says how it ended.
    async fn sends_with(&self, secret: &str) -> SendState {
        self.sends_to_with("http://inside.test/", secret).await
    }

    async fn sends_to_with(&self, address: &str, secret: &str) -> SendState {
        let sending = self.send("e", address);
        let question = asked(&sending).await;
        says(&sending, &question, typed(secret, true)).await;
        next(&sending).await.unwrap_err()
    }
}

/// An HTTP proxy that wants the password that it is told, and goes to `server` for `*.test`.
/// `far.test` it does not reach, of `silent.test` it says nothing, and `repeats.test` it does not
/// reach either, and says so with what it was told.
async fn http_proxy(server: &Server, password: Arc<Mutex<String>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (port, to) = (listener.local_addr().unwrap().port(), server.port);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let pair = format!("me:{}", password.lock().unwrap());
            let right = base64_of(&pair);
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    if stream.read_line(&mut head).await.unwrap_or(0) == 0 {
                        return;
                    }
                }
                let says = if !head.contains(&format!("Basic {right}\r\n")) {
                    "407 Who are you".to_owned()
                } else if head.starts_with("CONNECT repeats.test") {
                    format!("502 Basic {right} of {pair}")
                } else if head.starts_with("CONNECT far.test") {
                    "502 Not there".to_owned()
                } else if head.starts_with("CONNECT silent.test") {
                    return std::future::pending().await;
                } else {
                    "200 Go on".to_owned()
                };
                let says = format!("HTTP/1.1 {says}\r\n\r\n");
                let _ = stream.get_mut().write_all(says.as_bytes()).await;
                if says.contains("200") {
                    let mut server = TcpStream::connect(("127.0.0.1", to)).await.unwrap();
                    let _ = copy_bidirectional(&mut stream, &mut server).await;
                }
            });
        }
    });
    port
}

fn base64_of(text: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(text)
}

const PROXY_ENTRY: &str = "~/tunnel/way/proxy/password";

async fn by_http_proxy(server: &Server, password: &Arc<Mutex<String>>) -> Person {
    let port = http_proxy(server, password.clone()).await;
    let person = Person::new();
    person.environment("e");
    person.profile(&format!(
        "[proxy]\ntype = \"http\"\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"me\"\n\
         password = {{ secret = \"keychain\" }}"
    ));
    person
}

/// An HTTP proxy only looks at the password when it is asked for a server.
#[tokio::test]
async fn a_password_that_an_http_proxy_refuses_is_not_kept_and_is_asked_for_again() {
    let server = parrot().await;
    let password = Arc::new(Mutex::new(PASSWORD.to_owned()));
    let person = by_http_proxy(&server, &password).await;
    for _ in 0..2 {
        let ended = person.sends_with("a-typo").await;
        assert!(matches!(ended, SendState::Failed(_)), "{ended:?}");
        assert!(person.kept().is_empty());
    }
    // One that is refused where it wanted to go had not been let in for sure.
    let sending = person.send("e", "http://far.test/");
    let question = asked(&sending).await;
    says(&sending, &question, typed(PASSWORD, true)).await;
    failed(&sending).await;
    assert!(person.kept().is_empty());
    // It goes by the same way, with no question, and now it is known to be right.
    done(&person.send("e", "http://inside.test/")).await;
    assert_eq!(person.kept()[PROXY_ENTRY], PASSWORD);
    let person = person.again();
    done(&person.send("e", "http://inside.test/")).await;
}

#[tokio::test]
async fn a_kept_password_that_a_proxy_refuses_now_is_asked_for() {
    let server = parrot().await;
    let password = Arc::new(Mutex::new(PASSWORD.to_owned()));
    let person = by_http_proxy(&server, &password).await;
    let ended = person.sends_with(PASSWORD).await;
    assert!(matches!(ended, SendState::Done(_)), "{ended:?}");
    *password.lock().unwrap() = "the-next-one".into();
    // The old one is in the keychain still, and is not tried again.
    let to = "http://another.test/";
    failed(&person.send("e", to)).await;
    let ended = person.sends_to_with(to, "the-next-one").await;
    assert!(matches!(ended, SendState::Done(_)), "{ended:?}");
    assert_eq!(person.kept()[PROXY_ENTRY], "the-next-one");
    done(&person.again().send("e", to)).await;
}

/// What they took with one connection is of no limit of the next.
#[tokio::test]
async fn the_time_of_an_answer_does_not_make_the_next_limit_longer() {
    let server = servers::server(|mut talk| async move {
        talk.head().await;
        let to = "Location: http://silent.test/\r\nContent-Length: 0";
        talk.write(format!("HTTP/1.1 302 Found\r\n{to}\r\n\r\n"))
            .await;
        talk.left().await;
    })
    .await;
    let password = Arc::new(Mutex::new(PASSWORD.to_owned()));
    let person = Person {
        limit: Some(1),
        ..by_http_proxy(&server, &password).await
    };
    let sending = person.send("e", "http://inside.test/");
    let question = asked(&sending).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let since = std::time::Instant::now();
    says(&sending, &question, typed(PASSWORD, false)).await;
    let failure = failed(&sending).await;
    let took = since.elapsed();
    assert!(
        matches!(failure.error.problem, SendProblem::TimedOut { .. }),
        "{failure:?}"
    );
    assert_eq!(failure.hops.len(), 1);
    assert!(took < Duration::from_millis(2500), "{took:?}");
}

/// What an app of the person's says, that an SSH server asks for.
const CODE: &str = "493817";

/// An SSH server of the test's own, which takes the password that it is told.
struct Bastion {
    port: u16,
    /// `ssh-ed25519 AAAA…`
    key: String,
    now: Arc<BastionNow>,
}

struct BastionNow {
    password: Mutex<String>,
    logins: AtomicUsize,
    /// How many connections are open.
    open: AtomicUsize,
    /// It says nothing to who asks for a server.
    is_silent: AtomicBool,
    /// It closes on whoever it has let in, and says why with the password that it was told.
    repeats: AtomicBool,
    /// Its questions say the last password that it was told, and it asks for a code after one.
    asks_with_it: AtomicBool,
    last: Mutex<String>,
    to: u16,
    waiting: Mutex<Vec<ChannelOpenHandle>>,
}

impl BastionNow {
    fn takes(&self, password: &str) -> Auth {
        *self.last.lock().unwrap() = password.to_owned();
        if password != *self.password.lock().unwrap() {
            return Auth::reject();
        }
        self.logins.fetch_add(1, Ordering::SeqCst);
        Auth::Accept
    }
}

#[derive(Clone)]
struct Attends(Arc<BastionNow>);

impl russh::server::Handler for Attends {
    type Error = russh::Error;

    async fn auth_password(&mut self, _user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(self.0.takes(password))
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _user: &str,
        _submethods: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let asks_with_it = self.0.asks_with_it.load(Ordering::SeqCst);
        let ask = |what: &'static str| {
            let last = self.0.last.lock().unwrap();
            Auth::Partial {
                name: "".into(),
                instructions: format!("{last} has expired").into(),
                prompts: vec![(format!("{what} (after {last}): ").into(), false)].into(),
            }
        };
        let Some(mut said) = response else {
            if asks_with_it {
                return Ok(ask("New password"));
            }
            return Ok(Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Password: ".into(), false)].into(),
            });
        };
        let said = said.next().unwrap_or_default();
        let said = std::str::from_utf8(&said).unwrap();
        if asks_with_it && said != CODE {
            *self.0.last.lock().unwrap() = said.to_owned();
            return Ok(ask("The code of your app"));
        }
        if asks_with_it {
            return Ok(Auth::Accept);
        }
        Ok(self.0.takes(said))
    }

    async fn auth_succeeded(&mut self, session: &mut Session) -> Result<(), Self::Error> {
        if self.0.repeats.load(Ordering::SeqCst) {
            let why = format!("no {} here", self.0.password.lock().unwrap());
            session.disconnect(Disconnect::ByApplication, &why, "")?;
        }
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: russh::Channel<Msg>,
        _host: &str,
        _port: u32,
        _from: &str,
        _from_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if self.0.is_silent.load(Ordering::SeqCst) {
            self.0.waiting.lock().unwrap().push(reply);
            return Ok(());
        }
        reply.accept().await;
        let to = self.0.to;
        tokio::spawn(async move {
            let mut server = TcpStream::connect(("127.0.0.1", to)).await.unwrap();
            let _ = copy_bidirectional(&mut channel.into_stream(), &mut server).await;
        });
        Ok(())
    }
}

impl Bastion {
    async fn to(server: &Server) -> Self {
        let mut random = russh::keys::key::safe_rng();
        let key = PrivateKey::random(&mut random, Algorithm::Ed25519).unwrap();
        let public = key.public_key().to_openssh().unwrap();
        let config = Arc::new(russh::server::Config {
            keys: vec![key],
            auth_rejection_time: Duration::from_millis(10),
            auth_rejection_time_initial: Some(Duration::ZERO),
            ..Default::default()
        });
        let now = Arc::new(BastionNow {
            password: Mutex::new(PASSWORD.into()),
            logins: AtomicUsize::new(0),
            open: AtomicUsize::new(0),
            is_silent: AtomicBool::new(false),
            repeats: AtomicBool::new(false),
            asks_with_it: AtomicBool::new(false),
            last: Mutex::default(),
            to: server.port,
            waiting: Mutex::default(),
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let ours = now.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let (config, now) = (config.clone(), ours.clone());
                tokio::spawn(async move {
                    now.open.fetch_add(1, Ordering::SeqCst);
                    let attends = Attends(now.clone());
                    if let Ok(session) = russh::server::run_stream(config, socket, attends).await {
                        let _ = session.await;
                    }
                    now.open.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Self {
            port,
            key: public,
            now,
        }
    }

    /// Whoever goes by it, with a password. It is only known if `is_known`.
    fn person(&self, is_known: bool) -> Person {
        let person = Person::new();
        person.environment("e");
        person.profile(&format!(
            "[[hops]]\nhost = \"127.0.0.1\"\nport = {}\nuser = \"me\"\nauth = [\"password\"]\n\
             password = {{ secret = \"keychain\" }}",
            self.port
        ));
        if is_known {
            self.says_of_it(&person, "");
        }
        person
    }

    /// Adds its line to the person's own file, after `mark`.
    fn says_of_it(&self, person: &Person, mark: &str) {
        use std::io::Write as _;
        let mut file = std::fs::File::options()
            .create(true)
            .append(true)
            .open(person.personal().join("known_hosts"))
            .unwrap();
        writeln!(file, "{mark}[127.0.0.1]:{} {}", self.port, self.key).unwrap();
    }

    fn logins(&self) -> usize {
        self.now.logins.load(Ordering::SeqCst)
    }

    async fn is_left(&self) {
        let left = async {
            while self.now.open.load(Ordering::SeqCst) > 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let left = tokio::time::timeout(Duration::from_secs(5), left).await;
        left.expect("a connection is still open");
    }
}

/// The session is in a task of its own, which a cancel does not end.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_after_a_cancel_is_not_taken_and_nothing_is_left_open() {
    let server = parrot().await;
    let bastion = Bastion::to(&server).await;
    let person = bastion.person(false);
    for by_letting_go in [false, true] {
        let mut sending = person.send("e", "http://inside.test/");
        let question = asked(&sending).await;
        assert!(matches!(
            question.question,
            RouteQuestion::UnknownHost { .. }
        ));
        if by_letting_go {
            drop(sending);
        } else {
            sending.cancel();
            assert!(matches!(sending.ended().await, SendState::Cancelled));
            assert!(!sending.answer(question.number, RouteAnswer::Yes));
        }
        bastion.is_left().await;
        assert!(!person.personal().join("known_hosts").exists());
    }
}

/// A system with no proxy.
struct NoProxy;

impl SystemProxy for NoProxy {
    fn proxies(&self, _: &ProxyFor) -> Result<Vec<String>, SystemProxyError> {
        Ok(Vec::new())
    }
}

/// Nobody is there to be asked: neither whether the server is that one nor for a password.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_way_would_ask_stops_what_an_agent_sends() {
    let server = parrot().await;
    let bastion = Bastion::to(&server).await;
    for (is_known, why) in [(false, Stopped::UnknownHost), (true, Stopped::RouteSecret)] {
        let person = bastion.person(is_known);
        let write = |file: &str, says: &str| person.write(&person.personal(), file, says);
        write(
            "environments/e.toml",
            "tunnel = \"way\"\nhosts = [\"inside.test\"]",
        );
        write(
            "apis/shop/orders.toml",
            "method = \"GET\"\nurl = \"http://inside.test/\"",
        );
        write(
            "api/agents.toml",
            "[[access]]\ncollection = \"shop\"\nenvironment = \"e\"",
        );
        let limits = AgentLimits::default();
        let system = Arc::new(NoProxy);
        let agents = Agents::open(&person.personal(), person.sources(), system, limits).unwrap();
        let asked = AskedByAgent {
            request: Some("shop/orders".into()),
            environment: Some("e".into()),
            ..AskedByAgent::default()
        };
        let refused = agents
            .send(asked, std::future::pending())
            .await
            .unwrap_err();
        assert!(
            matches!(*refused.why, Refused::Stopped(stopped) if stopped == why),
            "{refused:?}"
        );
        assert_eq!(person.personal().join("known_hosts").exists(), is_known);
        bastion.is_left().await;
    }
    assert_eq!(server.seen.connections(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kept_password_that_a_hop_refuses_now_is_asked_for() {
    let server = parrot().await;
    let bastion = Bastion::to(&server).await;
    let person = bastion.person(true);
    let ended = person.sends_with(PASSWORD).await;
    assert!(matches!(ended, SendState::Done(_)), "{ended:?}");
    let person = person.again();
    done(&person.send("e", "http://inside.test/")).await;

    *bastion.now.password.lock().unwrap() = "the-next-one".into();
    let person = person.again();
    let to = "http://inside.test/";
    failed(&person.send("e", to)).await;
    // A wrong one is not kept, and it goes on being asked for.
    let ended = person.sends_with("a-typo").await;
    assert!(matches!(ended, SendState::Failed(_)), "{ended:?}");
    assert_eq!(person.kept().into_values().collect::<Vec<_>>(), [PASSWORD]);
    let ended = person.sends_with("the-next-one").await;
    assert!(matches!(ended, SendState::Done(_)), "{ended:?}");
    let kept: Vec<_> = person.kept().into_values().collect();
    assert_eq!(kept, ["the-next-one"]);
    done(&person.again().send("e", to)).await;
}

impl Person {
    /// Sends, answers each question with `secret`, and says how it ended, and what is kept of it.
    async fn ends(&self, address: &str, secret: &str) -> (SendState, Past) {
        let folder = EnvironmentsFolder::personal(&self.personal());
        let Step::Ready(ready) = self.step(&folder, "e", address).unwrap() else {
            panic!("it asks");
        };
        let history = History::open(&self.personal()).unwrap();
        let (sending, trace) = ready.send(&self.client);
        let ended = loop {
            match next(&sending).await {
                Ok(question) => says(&sending, &question, typed(secret, false)).await,
                Err(ended) => break ended,
            }
        };
        history.keep(&trace, &ended, true).unwrap();
        let [last] = &history.list(None, 1).unwrap()[..] else {
            panic!("it was not kept");
        };
        (ended, history.past(last.id).unwrap().unwrap())
    }

    /// The same of one that ends badly: what is shown of it. Neither that nor what is kept has any
    /// of `secrets`.
    async fn fails_without_saying(&self, secret: &str, secrets: &[&str]) -> String {
        let (ended, kept) = self.ends("http://inside.test/", secret).await;
        let SendState::Failed(failure) = &ended else {
            panic!("{ended:?}");
        };
        let shown = format!("{} {failure:?}", failure.error);
        let mut said = vec![("shown".to_owned(), shown.clone())];
        said.push(("kept".to_owned(), format!("{:?}", kept.state)));
        for file in std::fs::read_dir(self.personal().join("api")).unwrap() {
            let file = file.unwrap().path();
            let bytes = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
            said.push((file.display().to_string(), bytes));
        }
        for (what, said) in said {
            for secret in secrets {
                assert!(!said.contains(secret), "{secret} is in {what}: {shown}");
            }
        }
        shown
    }
}

/// The way fails before it is open, and by then the proxy has been told.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_proxy_repeats_as_it_refuses_a_hop_is_neither_shown_nor_kept() {
    let server = parrot().await;
    let port = http_proxy(&server, Arc::new(Mutex::new(PASSWORD.into()))).await;
    let pair = base64_of(&format!("me:{PASSWORD}"));
    for is_kept in [true, false] {
        let person = Person::new();
        person.environment("e");
        let password = "password = { secret = \"keychain\" }\n";
        let password = if is_kept { password } else { "" };
        person.profile(&format!(
            "[proxy]\ntype = \"http\"\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"me\"\n\
             {password}[[hops]]\nhost = \"repeats.test\"\nuser = \"me\"\nauth = [\"password\"]"
        ));
        if is_kept {
            person
                .keychain
                .set(PROXY_ENTRY, &Secret::new(PASSWORD))
                .unwrap();
        }
        for _ in 0..2 {
            let shown = person
                .fails_without_saying(PASSWORD, &[PASSWORD, &pair])
                .await;
            assert!(shown.contains("502 "), "{shown}");
        }
    }
}

/// So can an SSH server, of the password that it let the person in with.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_hop_repeats_as_it_leaves_is_neither_shown_nor_kept() {
    let server = parrot().await;
    let bastion = Bastion::to(&server).await;
    // One from the keychain, and the ones that are typed: when it is asked for here, and when the
    // server asks.
    let kept = bastion.person(true);
    let ended = kept.sends_with(PASSWORD).await;
    assert!(matches!(ended, SendState::Done(_)), "{ended:?}");
    let types = |auth: &str| {
        let person = bastion.person(true);
        let port = bastion.port;
        person.profile(&format!(
            "[[hops]]\nhost = \"127.0.0.1\"\nport = {port}\nuser = \"me\"\nauth = [\"{auth}\"]"
        ));
        person
    };
    bastion.now.repeats.store(true, Ordering::SeqCst);
    for (person, typed) in [
        (kept.again(), "never asked for"),
        (types("password"), PASSWORD),
        (types("keyboard-interactive"), PASSWORD),
    ] {
        let shown = person.fails_without_saying(typed, &[PASSWORD]).await;
        assert!(shown.contains("no *** here"), "{shown}");
    }
    // An accent apart from its letter is written as a number.
    let accented = "cafe\u{301}-of-mine";
    *bastion.now.password.lock().unwrap() = accented.into();
    let person = types("password");
    let shown = person.fails_without_saying(accented, &["-of-mine"]).await;
    assert!(shown.contains("no *** here"), "{shown}");
}

/// Nor what it asks in its own words is shown with a password that it was told: one from the keychain,
/// which nobody typed, and then the one that is typed.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_of_a_hop_is_shown_without_the_password_that_it_repeats() {
    let server = parrot().await;
    let bastion = Bastion::to(&server).await;
    let person = bastion.person(true);
    let ended = person.sends_with(PASSWORD).await;
    assert!(matches!(ended, SendState::Done(_)), "{ended:?}");
    *bastion.now.password.lock().unwrap() = "another-one".into();
    bastion.now.asks_with_it.store(true, Ordering::SeqCst);
    let person = person.again();
    person.profile(&format!(
        "[[hops]]\nhost = \"127.0.0.1\"\nport = {}\nuser = \"me\"\n\
         auth = [\"password\", \"keyboard-interactive\"]\npassword = {{ secret = \"keychain\" }}",
        bastion.port
    ));
    let sending = person.send("e", "http://inside.test/");
    for (asks, answer) in [
        ("New password (after ***): ", "typed-by-hand"),
        ("The code of your app (after ***): ", CODE),
    ] {
        let question = asked(&sending).await;
        let RouteQuestion::Challenge {
            instructions,
            prompt,
            ..
        } = &question.question
        else {
            panic!("{:?}", question.question);
        };
        assert_eq!(instructions, &Said::Text("*** has expired".into()));
        assert_eq!(prompt, &Said::Text(asks.into()));
        says(&sending, &question, typed(answer, false)).await;
    }
    done(&sending).await;
}

/// The server that answers is never told it: what it says is its own, also when it is a word of any
/// text, or one so short that it could not be looked for.
#[tokio::test(flavor = "multi_thread")]
async fn the_password_of_a_hop_changes_nothing_of_an_answer() {
    const SAID: &str = "{\"role\": \"admin\", \"first\": \"abc\"}";
    let server = server(|mut talk| async move {
        while let Some(head) = talk.head().await {
            if head[0].starts_with("GET /go ") {
                let to = "Location: http://other.test/admin/abc\r\nContent-Length: 0";
                talk.write(format!("HTTP/1.1 302 Found\r\n{to}\r\n\r\n"))
                    .await;
            } else {
                talk.answer(SAID).await;
            }
        }
    })
    .await;
    for password in ["admin", "abc"] {
        let bastion = Bastion::to(&server).await;
        *bastion.now.password.lock().unwrap() = password.into();
        let person = bastion.person(true);
        let (ended, kept) = person.ends("http://inside.test/go", password).await;
        for state in [&ended, &kept.state] {
            let SendState::Done(answer) = state else {
                panic!("{password}: {state:?}");
            };
            assert_eq!(answer.not_followed, None, "{password}");
            assert_eq!(text(answer), SAID, "{password}");
            let [hop] = &answer.hops[..] else {
                panic!("{password}: {:?}", answer.hops);
            };
            assert_eq!(hop.address, "http://other.test/admin/abc", "{password}");
        }
        assert_eq!(kept.body, BodyKept::Whole, "{password}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_way_that_goes_silent_is_not_taken_again() {
    let server = parrot().await;
    let bastion = Bastion::to(&server).await;
    let person = Person {
        limit: Some(2),
        ..bastion.person(true)
    };
    person.sends_with(PASSWORD).await;
    assert_eq!(bastion.logins(), 1);
    bastion.now.is_silent.store(true, Ordering::SeqCst);
    let failure = failed(&person.send("e", "http://another.test/")).await;
    assert_eq!(failure.error.phase, Phase::Tcp);
    bastion.now.is_silent.store(false, Ordering::SeqCst);
    done(&person.send("e", "http://another.test/")).await;
    assert_eq!(bastion.logins(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_the_person_revokes_is_not_used_by_what_is_open() {
    let server = parrot().await;
    let bastion = Bastion::to(&server).await;
    let person = bastion.person(true);
    let to = "http://inside.test/";
    person.sends_with(PASSWORD).await;
    // Another server that they say yes to closes nothing.
    let hosts = person.personal().join("known_hosts");
    let said = std::fs::read_to_string(&hosts).unwrap();
    std::fs::write(&hosts, format!("{said}other {}\n", bastion.key)).unwrap();
    done(&person.send("e", to)).await;
    assert_eq!(bastion.logins(), 1);
    bastion.says_of_it(&person, "@revoked ");
    let failure = failed(&person.send("e", to)).await;
    let SendProblem::Route(error) = &failure.error.problem else {
        panic!("{failure:?}");
    };
    assert!(
        matches!(error.problem, RouteProblem::KeyRevoked { .. }),
        "{error:?}"
    );
}

/// The person may have taken it out because it was never the right one.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_taken_out_is_asked_about_though_its_way_was_open() {
    let server = parrot().await;
    let bastion = Bastion::to(&server).await;
    let person = bastion.person(true);
    let to = "http://inside.test/";
    person.sends_with(PASSWORD).await;
    done(&person.send("e", to)).await;
    assert_eq!(bastion.logins(), 1);

    let known = known_servers(&person.personal()).app.lines;
    let [line] = &known[..] else {
        panic!("{known:?}");
    };
    // One that is not taken out closes nothing.
    let forget = |text: &str| forget_server(&person.personal(), line.line, text, &person.client);
    assert_eq!(forget("other"), Err(NotForgotten::Changed));
    done(&person.send("e", to)).await;
    assert_eq!(bastion.logins(), 1);

    forget(&line.text).unwrap();
    bastion.is_left().await;
    let sending = person.send("e", to);
    let question = asked(&sending).await;
    assert!(
        matches!(question.question, RouteQuestion::UnknownHost { .. }),
        "{question:?}"
    );
    says(&sending, &question, RouteAnswer::Yes).await;
    done(&sending).await;
    assert_eq!(bastion.logins(), 2);
    assert_eq!(known_servers(&person.personal()).app.lines.len(), 1);
}

/// Its key was looked for before it was taken out.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_taken_out_as_its_way_opens_is_asked_about_by_the_next_send() {
    let server = parrot().await;
    let bastion = Bastion::to(&server).await;
    let person = bastion.person(true);
    let to = "http://inside.test/";
    let sending = person.send("e", to);
    let password = asked(&sending).await;
    let known = known_servers(&person.personal()).app.lines;
    forget_server(
        &person.personal(),
        known[0].line,
        &known[0].text,
        &person.client,
    )
    .unwrap();
    says(&sending, &password, typed(PASSWORD, true)).await;
    done(&sending).await;

    let sending = person.send("e", to);
    let question = asked(&sending).await;
    assert!(
        matches!(question.question, RouteQuestion::UnknownHost { .. }),
        "{question:?}"
    );
}

#[test]
fn a_profile_is_used_whole_or_not_at_all() {
    let person = Person::new();
    person.environment("e");
    let to = "https://inside.test/";
    assert_eq!(person.refused(to), TunnelProblem::NotThere);
    let hop = "[[hops]]\nhost = \"bastion\"\nuser = \"x\"\n";
    person.profile(&format!("[ssm]\ntarget = \"i-0abc\"\n{hop}"));
    assert_eq!(person.refused(to), TunnelProblem::Ssm);
    person.profile("[kubernetes]\nresource = \"svc/api\"");
    assert_eq!(person.refused(to), TunnelProblem::Kubernetes);
    person.profile("[[hops]]\nhost = \"${env:GONE}\"\nuser = \"x\"");
    let missing = TunnelProblem::Missing {
        field: "hops.1.host".into(),
        missing: vec!["${env:GONE}".into()],
    };
    assert_eq!(person.refused(to), missing);
    person.profile(&format!(
        "{hop}auth = [\"key\"]\nidentity_file = \"keys/id\""
    ));
    let field = "hops.1.identity_file".into();
    assert_eq!(person.refused(to), TunnelProblem::NotWhole { field });
    person.profile("hops = 3");
    assert!(matches!(person.refused(to), TunnelProblem::DoesNotLoad(_)));
}

/// It could be what brings a VPN up: without it, the way would be another.
#[tokio::test]
async fn a_profile_that_needs_a_program_first_is_not_opened_without_it() {
    let server = parrot().await;
    let proxy = Proxy::to(&server, false).await;
    let person = Person::new();
    person.environment("e");
    let before = "[before]\nprogram = \"vpn\"\nargs = [\"up\"]\n";
    let profile = proxy.profile("");
    // Before its proxy, alone, or before a way that is not spoken here either.
    for says in [
        format!("{profile}\n{before}"),
        before.to_owned(),
        format!("{before}[kubernetes]\nresource = \"svc/api\""),
    ] {
        person.profile(&says);
        let program = "vpn".into();
        let problem = person.refused("http://inside.test/");
        assert_eq!(problem, TunnelProblem::Before { program }, "{says}");
        assert!(problem.to_string().contains("`vpn` has to run"));
    }
    assert!(proxy.asked().is_empty());
    // It goes through it with no such table.
    person.profile(&profile);
    done(&person.send("e", "http://inside.test/")).await;
    assert_eq!(proxy.asked().len(), 1);
}

#[test]
fn the_program_of_a_teams_profile_is_reviewed_and_never_run() {
    let person = Person::new();
    let team = person.team();
    let hop = "[[hops]]\nhost = \"bastion\"\nuser = \"x\"\n";
    let write = |before: &str| {
        let says = format!("{hop}[before]\n{before}");
        person.write(&team, "tunnels/way.toml", &says);
    };
    let seen = || {
        let review = person.trusted().review(&team).unwrap();
        let items = review.items().iter();
        let way = items.filter(|item| item.item() == "tunnels/way.toml");
        let changes = way.flat_map(|item| item.changes().to_vec());
        let after = changes.map(|change| (change.field, format!("{:?}", change.after)));
        after.collect::<BTreeMap<_, _>>()
    };
    person.write(&team, "environments/e.toml", "tunnel = \"way\"");
    write("program = \"vpn\"\nargs = [\"up\"]");
    let first = seen();
    assert!(first["before.program"].contains("vpn"), "{first:?}");
    assert!(first["before.args"].contains("up"), "{first:?}");
    person.trust();
    for (now, field) in [
        ("program = \"calc\"\nargs = [\"up\"]", "before.program"),
        ("program = \"calc\"\nargs = [\"down\"]", "before.args"),
        (
            "program = \"calc\"\nargs = [\"down\"]\ntimeout = 600",
            "before.timeout",
        ),
    ] {
        write(now);
        assert_eq!(person.untrusted(), ["tunnels/way.toml"], "{now}");
        assert_eq!(seen().into_keys().collect::<Vec<_>>(), [field]);
        person.trust();
    }
    // Trusted, and it is not opened all the same.
    let refused = person.step(&person.teams(), "e", "https://inside.test/");
    let Err(NotSent::Tunnel { problem, .. }) = refused else {
        panic!("{refused:?}");
    };
    let field = "before.program".into();
    assert_eq!(*problem, TunnelProblem::RunsAProgram { field });
}

#[tokio::test]
async fn nothing_goes_by_what_a_team_says_until_it_is_trusted() {
    let server = parrot().await;
    let proxy = Proxy::to(&server, false).await;
    let person = Person::new();
    let team = person.team();
    let write = |file: &str, says: &str| person.write(&team, file, says);
    let hosts = |text: &str| std::fs::write(team.join("known_hosts"), text).unwrap();
    write("environments/e.toml", "tunnel = \"way\"");
    write("tunnels/way.toml", &proxy.profile(""));
    let environment = "environments/e.toml";
    let profile = "tunnels/way.toml";
    assert_eq!(person.untrusted(), [environment, profile]);
    person.trust();
    let to = "http://inside.test/";
    done(&person.sends(&person.teams(), "e", to)).await;

    // The way is another, though the environment says the same.
    let another = Proxy::to(&server, false).await;
    write("tunnels/way.toml", &another.profile(""));
    assert_eq!(person.untrusted(), [profile]);
    person.trust();
    done(&person.sends(&person.teams(), "e", to)).await;
    assert_eq!(another.asked().len(), 1);

    // Another key for a server, and one that is not said to be revoked any more.
    hosts("bastion ssh-ed25519 AAAA\n@revoked bastion ssh-ed25519 BBBB\n");
    assert_eq!(person.untrusted(), ["known_hosts"]);
    person.trust();
    hosts("bastion ssh-ed25519 CCCC\n@revoked bastion ssh-ed25519 BBBB\n");
    let review = person.trusted().review(&team).unwrap();
    let changes = review.items()[0].changes();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].field, "bastion ssh-ed25519");
    assert!(changes[0].before.is_some() && changes[0].after.is_some());
    assert_eq!(person.untrusted(), ["known_hosts"]);
    hosts("bastion ssh-ed25519 AAAA\n");
    assert_eq!(person.untrusted(), ["known_hosts"]);
    std::fs::remove_file(team.join("known_hosts")).unwrap();
    assert_eq!(person.untrusted(), ["known_hosts"]);
    person.trust();
    done(&person.sends(&person.teams(), "e", to)).await;

    // Without it, the person's of the same name would be used: that is another way too.
    person.profile(&proxy.profile(""));
    std::fs::remove_file(team.join(profile)).unwrap();
    assert_eq!(person.untrusted(), [profile]);
    person.trust();
    done(&person.sends(&person.teams(), "e", to)).await;
    assert_eq!(proxy.asked().len(), 2);
}

#[test]
fn a_team_chooses_no_program_and_is_not_a_way_for_the_person() {
    let person = Person::new();
    let team = person.team();
    person.write(&team, "environments/e.toml", "tunnel = \"way\"");
    let hop = "[[hops]]\nhost = \"bastion\"\nuser = \"x\"\n";
    for (more, field) in [
        ("command = \"calc\"", "hops.1.command"),
        (
            "auth = [\"password\"]\npassword = { secret = \"cmd:calc\" }",
            "hops.1.password",
        ),
        (
            "auth = [\"password\"]\npassword = { secret = \"op://a/b/c\" }",
            "hops.1.password",
        ),
    ] {
        person.write(&team, "tunnels/way.toml", &format!("{hop}{more}"));
        person.trust();
        let refused = person.step(&person.teams(), "e", "https://inside.test/");
        let Err(NotSent::Tunnel { problem, .. }) = refused else {
            panic!("{refused:?}");
        };
        let field = field.into();
        assert_eq!(*problem, TunnelProblem::RunsAProgram { field }, "{more}");
    }
    // One of the person's own environments does not go by it.
    person.environment("e");
    let problem = person.refused("https://inside.test/");
    assert_eq!(problem, TunnelProblem::NotThere);
}

fn keys() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testing/docker/keys")
        .canonicalize()
        .expect("start testing/docker first")
}

/// Two bastions, and the team's keys of both in `known_hosts`, which `change` can change.
fn by_two_hops(second: &str, change: impl Fn(String) -> String) -> Person {
    let person = Person::new();
    let team = person.team();
    let keys = keys();
    std::fs::copy(keys.join("ca.pem"), team.join("ca.pem")).unwrap();
    let says = "tunnel = \"way\"\n[tls]\nauthorities = [\"ca.pem\"]";
    person.write(&team, "environments/e.toml", says);
    std::fs::rename(team.join("ca.pem"), team.join("environments/ca.pem")).unwrap();
    let key = keys.join("id_ed25519").display().to_string();
    let hop = |host: &str| {
        format!(
            "[[hops]]\nhost = \"{host}\"\nuser = \"${{env:HOP_USER}}\"\nauth = [\"key\"]\n\
             identity_file = '{key}'\n"
        )
    };
    let way = hop("127.0.0.1").replace("user", "port = 24421\nuser") + &hop(second);
    person.write(&team, "tunnels/way.toml", &way);
    let hosts = std::fs::read_to_string(keys.join("known_hosts")).unwrap();
    std::fs::write(team.join("known_hosts"), change(hosts)).unwrap();
    person.trust();
    person
}

/// API-26's "done when".
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_request_goes_through_two_hops() {
    let person = by_two_hops("bastion2", |hosts| hosts);
    for address in ["http://inside/echo", "https://inside/echo"] {
        let sending = person.sends(&person.teams(), "e", address);
        let answer = done(&sending).await;
        assert_eq!(answer.head.status, 200);
        let is_first = address.starts_with("http:");
        assert_eq!(answer.timings.route.is_some(), is_first, "one way for both");
        assert!(answer.timings.dns.is_none());
    }
    let sending = person.sends(&person.teams(), "e", "http://nowhere.inside/");
    let failure = failed(&sending).await;
    assert!(
        matches!(
            failure.error.problem,
            SendProblem::NotReachedFromRoute { .. }
        ),
        "{failure:?}"
    );
}

async fn problem_of(person: &Person) -> (RouteStep, RouteProblem) {
    let sending = person.sends(&person.teams(), "e", "http://inside/echo");
    let failure = failed(&sending).await;
    assert_eq!(failure.error.phase, Phase::Route);
    match &failure.error.problem {
        SendProblem::Route(error) => (error.step, error.problem.clone()),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn an_error_names_the_hop() {
    let person = by_two_hops("bastion3", |hosts| hosts);
    let (step, _) = problem_of(&person).await;
    assert_eq!(step, RouteStep::Hop(2));
}

/// The second hop shows the key of neither line: nobody is asked, and nothing goes on.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_changed_or_revoked_key_blocks_and_nobody_is_asked() {
    // Each bastion with the key of the other.
    let person = by_two_hops("bastion2", |hosts| {
        let first = hosts.lines().find(|line| line.starts_with("bastion1"));
        let other = first.unwrap().replace("bastion1", "bastion2");
        let rest = hosts.lines().filter(|line| !line.starts_with("bastion2"));
        rest.chain([&*other]).collect::<Vec<_>>().join("\n")
    });
    let (step, problem) = problem_of(&person).await;
    assert_eq!(step, RouteStep::Hop(2));
    assert!(
        matches!(&problem, RouteProblem::KeyChanged { file, .. }
            if file.ends_with(".spelaion/known_hosts")),
        "{problem:?}"
    );

    let person = by_two_hops("bastion2", |hosts| {
        hosts.replace("\nbastion2", "\n@revoked bastion2")
    });
    let (step, problem) = problem_of(&person).await;
    assert_eq!(step, RouteStep::Hop(2));
    assert!(
        matches!(problem, RouteProblem::KeyRevoked { .. }),
        "{problem:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_server_that_nobody_knows_is_asked_about_and_kept_with_a_yes() {
    let without = |hosts: String| {
        let known = hosts.lines().filter(|line| !line.starts_with("bastion2"));
        known.collect::<Vec<_>>().join("\n")
    };
    let person = by_two_hops("bastion2", without);
    let sending = person.sends(&person.teams(), "e", "http://inside/echo");
    let question = asked(&sending).await;
    let RouteQuestion::UnknownHost {
        hop,
        host,
        fingerprint,
        ..
    } = &question.question
    else {
        panic!("{question:?}");
    };
    assert_eq!((*hop, &**host), (2, "bastion2"));
    assert!(fingerprint.starts_with("SHA256:"));
    says(&sending, &question, RouteAnswer::No).await;
    assert!(matches!(next(&sending).await, Err(SendState::Cancelled)));
    let own = person.personal().join("known_hosts");
    assert!(!own.exists(), "a no is kept");

    let sending = person.sends(&person.teams(), "e", "http://inside/echo");
    let question = asked(&sending).await;
    says(&sending, &question, RouteAnswer::Yes).await;
    assert_eq!(done(&sending).await.head.status, 200);
    let kept = std::fs::read_to_string(own).unwrap();
    assert!(kept.contains("bastion2"));
    // By a client that has nothing open, and it does not ask again.
    let again = Person {
        client: Client::new(),
        ..person
    };
    let sending = again.sends(&again.teams(), "e", "http://inside/echo");
    assert_eq!(done(&sending).await.head.status, 200);
}
