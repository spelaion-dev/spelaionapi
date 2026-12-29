//! Sending by the person's proxy, with proxies of the test's own that note all that they are told.
//! Most of it tries to get the password of one: from where the request goes, from another proxy,
//! from a file of a team, or from what is kept.

mod real_folder;
mod servers;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use servers::{Authority, Pieces, Server, VALID, all_of, lines, secure, text};
use spelaion_files::Secret;
use spelaion_files::keychain::{Keychain, KeychainError};
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::collections::{Options, Row};
use spelaionapi_core::environments::{EnvironmentsFolder, NotSent, RequestOf, Step, Unsent};
use spelaionapi_core::history::History;
use spelaionapi_core::proxy::{
    PersonsProxy, ProxyFor, ProxyMode, ProxyProblem, ProxySource, ProxyType, SystemProxy,
    SystemProxyError,
};
use spelaionapi_core::send::{
    Answer, Arrival, Asked, Client, Draft, Failure, Phase, RouteAnswer, RouteQuestion, SendProblem,
    SendState, Sending, Way,
};
use spelaionapi_core::trust::TrustedFolders;
use spelaionapi_core::{SettingChange, change_setting, load_settings};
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

/// A system that says `proxies` of every server.
#[derive(Default)]
struct System {
    proxies: Mutex<Vec<String>>,
    asked: Mutex<Vec<String>>,
    /// How long it takes.
    takes: Duration,
}

impl SystemProxy for System {
    fn proxies(&self, to: &ProxyFor) -> Result<Vec<String>, SystemProxyError> {
        self.asked.lock().unwrap().push(to.url());
        std::thread::sleep(self.takes);
        Ok(self.proxies.lock().unwrap().clone())
    }
}

/// A person, with their settings in their folder, and what their client keeps open.
struct Person {
    dir: tempfile::TempDir,
    keychain: Arc<Memory>,
    system: Arc<System>,
    variables: BTreeMap<&'static str, String>,
    client: Client,
}

impl Person {
    /// One whose own proxy is the one at `port`, also for this machine.
    fn with(kind: ProxyType, port: u16, user: &str) -> Self {
        let person = Self {
            dir: real_folder::real_folder(),
            keychain: Arc::default(),
            system: Arc::default(),
            variables: BTreeMap::new(),
            client: Client::new(),
        };
        for change in [
            SettingChange::ProxyMode(ProxyMode::Own),
            SettingChange::ProxyType(kind),
            SettingChange::ProxyHost("127.0.0.1".into()),
            SettingChange::ProxyPort(port),
            SettingChange::ProxyUser(user.into()),
            SettingChange::ProxySkip(Vec::new()),
        ] {
            person.change(change);
        }
        person
    }

    fn change(&self, change: SettingChange) {
        change_setting(&self.personal(), change).unwrap();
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

    fn step(&self, folder: Option<EnvironmentsFolder>, draft: Draft) -> Result<Step, NotSent> {
        let says = load_settings(&self.personal()).ok();
        let unsent = Unsent {
            draft,
            given: None,
            environment: folder.map(|folder| folder.open("e").unwrap()),
            request: RequestOf::New,
            proxy: PersonsProxy::new(says.map(|says| says.proxy), self.system.clone()),
            trusted: Some(TrustedFolders::new(&self.personal())),
        };
        let variables = self.variables.clone();
        unsent.prepare(&SecretSources {
            keychain: self.keychain.clone(),
            // Never this machine's.
            environment: Arc::new(move |name| variables.get(name).cloned()),
            ..SecretSources::system()
        })
    }

    #[track_caller]
    fn sends(&self, draft: Draft) -> Sending {
        match self.step(None, draft).unwrap() {
            Step::Ready(ready) => ready.send(&self.client).0,
            other => panic!("{other:?}"),
        }
    }

    #[track_caller]
    fn send(&self, address: &str) -> Sending {
        self.sends(to(address))
    }

    /// Sends, answers the only question with `secret`, which it keeps, and says how it ended.
    async fn sends_with(&self, address: &str, secret: &str) -> SendState {
        let sending = self.send(address);
        let question = asked(&sending).await;
        says(&sending, &question, secret).await;
        next(&sending).await.unwrap_err()
    }

    fn kept(&self) -> Vec<(String, String)> {
        self.keychain
            .0
            .lock()
            .unwrap()
            .clone()
            .into_iter()
            .collect()
    }
}

fn to(address: &str) -> Draft {
    Draft {
        method: "GET".into(),
        address: address.into(),
        ..Draft::default()
    }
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

async fn asked(sending: &Sending) -> Arc<Asked> {
    next(sending).await.unwrap_or_else(|end| panic!("{end:?}"))
}

/// Answers with `secret`, to be kept, and waits until it is not asked any more.
async fn says(sending: &Sending, question: &Asked, secret: &str) {
    let secret = Secret::new(secret);
    let answer = RouteAnswer::Text { secret, keep: true };
    assert!(sending.answer(question.number, answer));
    let is_asked =
        |state: &SendState| matches!(state, SendState::Asking(now) if **now == *question);
    let mut states = sending.states();
    states.wait_for(|state| !is_asked(state)).await.unwrap();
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

#[track_caller]
fn problem(failure: &Failure) -> &ProxyProblem {
    match &failure.error.problem {
        SendProblem::Proxy(problem) => problem,
        other => panic!("{other:?}"),
    }
}

/// Every head that was read, whole.
#[derive(Clone, Default)]
struct Heads(Arc<Mutex<Vec<String>>>);

impl Heads {
    async fn read(&self, stream: &mut BufReader<TcpStream>) -> Option<String> {
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            if stream.read_line(&mut head).await.ok()? == 0 {
                return None;
            }
        }
        self.0.lock().unwrap().push(head.clone());
        Some(head)
    }

    fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }

    /// The first line of each.
    fn lines(&self) -> Vec<String> {
        let first = |head: &String| head.lines().next().unwrap().to_owned();
        self.all().iter().map(first).collect()
    }

    /// Whether any has something of who goes by the proxy.
    fn know_who(&self) -> bool {
        let pair = STANDARD.encode(format!("me:{PASSWORD}"));
        self.all().iter().any(|head| {
            let lower = head.to_lowercase();
            lower.contains("proxy-auth") || head.contains(PASSWORD) || head.contains(&pair)
        })
    }
}

/// Where a request goes: it notes all that it is told, and says `answer` of everything.
struct Destination {
    port: u16,
    heads: Heads,
}

async fn destination(answer: &'static str) -> Destination {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let heads = Heads::default();
    let ours = heads.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let ours = ours.clone();
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                while ours.read(&mut stream).await.is_some() {
                    let _ = stream.get_mut().write_all(answer.as_bytes()).await;
                }
            });
        }
    });
    Destination { port, heads }
}

const FINE: &str = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nfine";

/// An HTTP proxy. It answers itself what it is asked in the clear, with what it was told, and
/// takes a tunnel to `to` whatever its name is. `far.test` it does not reach, and says so with
/// all that it was told.
struct HttpProxy {
    port: u16,
    heads: Heads,
    rules: Arc<Mutex<Rules>>,
}

/// What it is like.
#[derive(Clone)]
struct Rules {
    /// The one that it wants of `me`; `None`, anybody goes by it.
    password: Option<String>,
    /// How it says that who goes by it may be told, each in a line of its own.
    ways: &'static [&'static str],
    tunnels: Tunnels,
    /// What it is asked in the clear it asks of `to`, and says what that one does. It takes out
    /// who goes by it only when it is its own to know: one that asks nobody passes it on.
    passes_on: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Tunnels {
    All,
    /// To 443 alone, as most do. It says so, with this, before it asks who goes.
    Only443(&'static str),
    No,
    /// It says nothing of them, neither yes nor no.
    Silent,
}

const FORBIDDEN: &str = "403 Not there";
/// What Microsoft's say of a port that is not of TLS.
const PROXY_ERROR: &str = "502 Proxy Error";

impl Rules {
    fn with(password: Option<&str>) -> Self {
        Self {
            password: password.map(str::to_owned),
            ways: &["Basic realm=\"the proxy\""],
            tunnels: Tunnels::All,
            passes_on: false,
        }
    }

    /// What it says to `head` before it does anything; `None`, it goes on.
    fn refusal(&self, head: &str) -> Option<String> {
        let not_there = match self.tunnels {
            Tunnels::All | Tunnels::Silent => None,
            Tunnels::Only443(says) => (!head.contains(":443 HTTP/1.1\r\n")).then_some(says),
            Tunnels::No => Some(FORBIDDEN),
        };
        if let Some(says) = not_there
            && head.starts_with("CONNECT ")
        {
            return Some(format!("{says}\r\nContent-Length: 0\r\n\r\n"));
        }
        let pair = STANDARD.encode(format!("me:{}", self.password.as_ref()?));
        if head.contains(&format!("Proxy-Authorization: Basic {pair}\r\n")) {
            return None;
        }
        let ways = self.ways.iter();
        let ways: String = ways
            .map(|way| format!("Proxy-Authenticate: {way}\r\n"))
            .collect();
        let cookie = "Set-Cookie: of=the-proxy; Domain=inside.test";
        Some(format!(
            "407 Who are you\r\n{ways}{cookie}\r\nContent-Length: 0\r\n\r\n"
        ))
    }
}

/// What the server at `to` answers to `head`, whole.
async fn passed_on(to: u16, head: &str) -> String {
    let server = TcpStream::connect(("127.0.0.1", to)).await.unwrap();
    let mut server = BufReader::new(server);
    server.get_mut().write_all(head.as_bytes()).await.unwrap();
    let mut answer = Heads::default().read(&mut server).await.unwrap();
    let length = answer.lines().find_map(|line| {
        let length = line.strip_prefix("Content-Length: ")?;
        length.parse().ok()
    });
    let mut body = vec![0; length.unwrap()];
    server.read_exact(&mut body).await.unwrap();
    answer.push_str(&String::from_utf8(body).unwrap());
    answer
}

async fn http_proxy(to: u16, password: Option<&str>) -> HttpProxy {
    http_proxy_with(to, Rules::with(password)).await
}

async fn http_proxy_with(to: u16, rules: Rules) -> HttpProxy {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let heads = Heads::default();
    let rules = Arc::new(Mutex::new(rules));
    let (ours, theirs) = (heads.clone(), rules.clone());
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (ours, theirs) = (ours.clone(), theirs.clone());
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                while let Some(head) = ours.read(&mut stream).await {
                    let rules = theirs.lock().unwrap().clone();
                    let told: Vec<&str> = head.lines().filter(|line| !line.is_empty()).collect();
                    let is_tunnel = head.starts_with("CONNECT ");
                    if is_tunnel && rules.tunnels == Tunnels::Silent {
                        std::future::pending::<()>().await;
                    }
                    let says = if let Some(refusal) = rules.refusal(&head) {
                        format!("HTTP/1.1 {refusal}")
                    } else if head.contains("far.test") {
                        let told = told.join(" | ");
                        format!("HTTP/1.1 502 {told} {PASSWORD}\r\nContent-Length: 0\r\n\r\n")
                    } else if is_tunnel {
                        "HTTP/1.1 200 Go on\r\n\r\n".to_owned()
                    } else if rules.passes_on {
                        let is_its_own = |line: &&&str| {
                            rules.password.is_some() && line.starts_with("Proxy-Authorization")
                        };
                        let told = told.iter().filter(|line| !is_its_own(line));
                        let told: Vec<&str> = told.copied().collect();
                        passed_on(to, &format!("{}\r\n\r\n", told.join("\r\n"))).await
                    } else {
                        let told = told.join(" | ");
                        let length = told.len();
                        format!(
                            "HTTP/1.1 200 OK\r\nX-Told: {told}\r\n\
                             Content-Length: {length}\r\n\r\n{told}"
                        )
                    };
                    let _ = stream.get_mut().write_all(says.as_bytes()).await;
                    if is_tunnel && says.starts_with("HTTP/1.1 200") {
                        // One that only asks whether it is let by goes nowhere.
                        let Ok(mut server) = TcpStream::connect(("127.0.0.1", to)).await else {
                            return;
                        };
                        let _ = copy_bidirectional(&mut stream, &mut server).await;
                        return;
                    }
                }
            });
        }
    });
    HttpProxy { port, heads, rules }
}

impl HttpProxy {
    fn way(&self) -> Way {
        self.way_from(ProxySource::Own)
    }

    fn way_from(&self, from: ProxySource) -> Way {
        Way::Proxy {
            kind: ProxyType::Http,
            host: "127.0.0.1".into(),
            port: self.port,
            from,
        }
    }

    fn entry(&self) -> String {
        format!("~/proxy/http/127.0.0.1:{}/me/password", self.port)
    }

    /// As the errors name it.
    fn at(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    fn wants(&self, password: &str) {
        self.rules.lock().unwrap().password = Some(password.to_owned());
    }
}

/// With a `Host` of its own a request goes through the proxy, and not to it.
fn through(address: &str) -> Draft {
    Draft {
        headers: vec![Row::new("Host", "virtual.test")],
        ..to(address)
    }
}

#[tokio::test]
async fn what_goes_in_the_clear_is_asked_of_the_proxy_as_browsers_do() {
    let proxy = http_proxy(0, None).await;
    let person = Person::with(ProxyType::Http, proxy.port, "");
    let answer = done(&person.send("http://inside.test:81/a?b=c")).await;
    assert_eq!(
        proxy.heads.lines(),
        ["GET http://inside.test:81/a?b=c HTTP/1.1"]
    );
    assert!(text(&answer).contains("Host: inside.test:81"));
    assert_eq!(answer.way, Some(proxy.way()));
    let timings = answer.timings;
    assert!(timings.route.is_some(), "{timings:?}");
    // Nothing was looked up, nor connected to, but the proxy.
    assert!(
        timings.dns.is_none() && timings.tcp.is_none(),
        "{timings:?}"
    );
    // The next one goes by the same connection.
    let answer = done(&person.send("http://inside.test:81/")).await;
    assert_eq!(answer.timings.route, None);
    assert_eq!(answer.way, Some(proxy.way()));
}

#[tokio::test]
async fn what_goes_by_tls_goes_through_the_proxy_to_a_server_that_does_not_know_who() {
    let authority = Authority::new();
    let told = Arc::new(Mutex::new(Vec::new()));
    let noted = told.clone();
    let server = secure(
        &authority,
        &["inside.test"],
        VALID,
        &["h2"],
        move |request| {
            noted
                .lock()
                .unwrap()
                .push(format!("{:?}", request.headers()));
            async { Ok(hyper::Response::new(Pieces::whole("fine"))) }
        },
    )
    .await;
    let proxy = http_proxy(server.port, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    let ca = person.personal().join("ca.pem");
    std::fs::write(&ca, authority.pem()).unwrap();
    let tls = format!("[tls]\nauthorities = ['{}']", ca.display());
    person.write(&person.personal(), "environments/e.toml", &tls);
    let folder = EnvironmentsFolder::personal(&person.personal());
    let Step::Ready(ready) = person
        .step(Some(folder), to("https://inside.test/x"))
        .unwrap()
    else {
        panic!("it asks");
    };
    let sending = ready.send(&person.client).0;
    let question = asked(&sending).await;
    says(&sending, &question, PASSWORD).await;
    let answer = done(&sending).await;
    assert_eq!(text(&answer), "fine");
    assert_eq!(answer.way, Some(proxy.way()));
    assert!(answer.timings.tls.is_some());
    // The first says nobody, to know whether it asks.
    assert_eq!(proxy.heads.lines(), ["CONNECT inside.test:443 HTTP/1.1"; 2]);
    assert!(!proxy.heads.all()[0].contains("Proxy-Authorization"));
    let told = told.lock().unwrap().join("");
    assert!(
        !told.contains("proxy") && !told.contains(PASSWORD),
        "{told}"
    );
}

#[tokio::test]
async fn the_password_is_asked_for_with_its_proxy_and_kept_by_it() {
    let proxy = http_proxy(0, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    let sending = person.send("http://inside.test/");
    let question = asked(&sending).await;
    let host = format!("127.0.0.1:{}", proxy.port);
    let expected = RouteQuestion::ProxyPassword {
        user: "me".into(),
        host,
        can_be_kept: true,
    };
    assert_eq!(question.question, expected);
    // It has asked who goes by it, and has not heard of what is sent.
    assert_eq!(proxy.heads.lines(), ["CONNECT inside.test:80 HTTP/1.1"]);
    assert!(!proxy.heads.know_who(), "{:?}", proxy.heads.all());
    says(&sending, &question, PASSWORD).await;
    done(&sending).await;
    assert_eq!(person.kept(), [(proxy.entry(), PASSWORD.to_owned())]);

    // Neither by what is open, nor by what is kept once the app starts again.
    done(&person.send("http://another.test/")).await;
    let person = Person {
        client: Client::new(),
        ..person
    };
    done(&person.send("http://inside.test/")).await;
    assert!(!format!("{:?}", person.send("http://inside.test/")).contains(PASSWORD));
}

#[tokio::test]
async fn a_password_that_the_proxy_does_not_take_is_not_kept_and_is_asked_for_again() {
    let proxy = http_proxy(0, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    let at = format!("127.0.0.1:{}", proxy.port);
    for address in ["http://inside.test/", "https://inside.test/"] {
        let SendState::Failed(failure) = person.sends_with(address, "a-typo").await else {
            panic!("it went on");
        };
        let expected = ProxyProblem::NotLetIn {
            proxy: at.clone(),
            user: "me".into(),
        };
        assert_eq!(problem(&failure), &expected);
        assert_eq!(failure.error.phase, Phase::Route);
        // The server was asked for nothing, though the proxy was.
        assert_eq!(failure.error.arrival, Arrival::No);
        assert_eq!(failure.way, Some(proxy.way()));
        assert!(person.kept().is_empty());
    }
    // What the proxy says when it lets nobody in is not of the server.
    assert!(person.client.cookies(None).is_empty());

    let ended = person.sends_with("http://inside.test/", PASSWORD).await;
    assert!(matches!(ended, SendState::Done(_)), "{ended:?}");
    // The one that was right is not any more: it is asked for, and the new one takes its place.
    proxy.wants("the-next-one");
    failed(&person.send("http://inside.test/")).await;
    let ended = person
        .sends_with("http://inside.test/", "the-next-one")
        .await;
    assert!(matches!(ended, SendState::Done(_)), "{ended:?}");
    assert_eq!(person.kept(), [(proxy.entry(), "the-next-one".to_owned())]);
}

#[tokio::test]
async fn a_proxy_that_asks_who_when_nobody_is_said_is_told_so() {
    let proxy = http_proxy(0, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "");
    for address in ["http://inside.test/", "https://inside.test/"] {
        let failure = failed(&person.send(address)).await;
        let expected = ProxyProblem::AsksWho {
            proxy: format!("127.0.0.1:{}", proxy.port),
        };
        assert_eq!(problem(&failure), &expected);
    }
}

/// A server that says that it is a proxy that wants a password is a server.
#[tokio::test]
async fn a_server_that_asks_for_the_password_of_the_proxy_gets_nothing() {
    let asks = "HTTP/1.1 407 Who are you\r\nProxy-Authenticate: Basic realm=\"proxy\"\r\n\
                Content-Length: 0\r\n\r\n";
    let server = destination(asks).await;
    let proxy = http_proxy(server.port, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    let sending = person.sends(through("http://inside.test/"));
    let question = asked(&sending).await;
    says(&sending, &question, PASSWORD).await;
    assert_eq!(done(&sending).await.head.status, 407);
    // Nor does it make the person say it again.
    assert_eq!(
        done(&person.sends(through("http://inside.test/")))
            .await
            .head
            .status,
        407
    );
    assert_eq!(server.heads.all().len(), 2);
    assert!(!server.heads.know_who(), "{:?}", server.heads.all());
    assert_eq!(person.kept().len(), 1);
}

/// The password would go as it is, with no TLS, to a proxy that has not asked for it like that.
#[tokio::test]
async fn a_proxy_that_does_not_offer_basic_is_not_told_the_password_and_nobody_is_asked_for_it() {
    let proxy = http_proxy(0, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    let kept = Secret::new(PASSWORD);
    person.keychain.set(&proxy.entry(), &kept).unwrap();
    let offers: [(&[&str], &[&str]); 5] = [
        (&["NTLM"], &["NTLM"]),
        (&["Negotiate", "NTLM"], &["Negotiate", "NTLM"]),
        (&["Kerberos, NTLM TlRMTVNTUAAC="], &["Kerberos", "NTLM"]),
        // It is written in it, and is not offered.
        (
            &["Digest realm=\"a\\\", Basic b\", nonce=\"c, Basic d\", Basic = e"],
            &["Digest"],
        ),
        // It does not even say how.
        (&[], &[]),
    ];
    for (offer, ways) in offers {
        proxy.rules.lock().unwrap().ways = offer;
        for user in ["me", ""] {
            person.change(SettingChange::ProxyUser(user.into()));
            for address in ["http://inside.test/", "https://inside.test/"] {
                let failure = failed(&person.send(address)).await;
                let expected = ProxyProblem::AsksOtherwise {
                    proxy: proxy.at(),
                    ways: ways.iter().map(|way| (*way).to_owned()).collect(),
                };
                assert_eq!(problem(&failure), &expected, "{address} as {user:?}");
                assert_eq!(failure.error.arrival, Arrival::No);
            }
        }
    }
    // Nor the one that a variable has.
    let variable = format!("http://me:{PASSWORD}@127.0.0.1:{}", proxy.port);
    let mut person = person;
    person.change(SettingChange::ProxyMode(ProxyMode::System));
    person.variables.insert("ALL_PROXY", variable);
    let failure = failed(&person.send("http://inside.test/")).await;
    assert!(matches!(
        problem(&failure),
        ProxyProblem::AsksOtherwise { .. }
    ));
    assert!(!proxy.heads.know_who(), "{:?}", proxy.heads.all());
}

#[tokio::test]
async fn a_proxy_that_offers_basic_among_others_is_told_the_password() {
    let offers: [&[&str]; 3] = [
        &["Negotiate", "NTLM", "Basic realm=\"the proxy\""],
        &["Digest realm=\"a, b\", nonce=\"c\", basic realm=\"d\""],
        &["Basic"],
    ];
    for ways in offers {
        let rules = Rules {
            ways,
            ..Rules::with(Some(PASSWORD))
        };
        let proxy = http_proxy_with(0, rules).await;
        let person = Person::with(ProxyType::Http, proxy.port, "me");
        let ended = person.sends_with("http://inside.test/", PASSWORD).await;
        assert!(matches!(ended, SendState::Done(_)), "{ways:?}: {ended:?}");
    }
}

/// Whoever says a user may be where the proxy wants none, and what is not asked for is not said.
#[tokio::test]
async fn a_proxy_that_asks_nobody_is_told_nothing_and_nobody_is_asked() {
    let server = destination(FINE).await;
    let proxy = http_proxy(server.port, None).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    let kept = Secret::new(PASSWORD);
    person.keychain.set(&proxy.entry(), &kept).unwrap();
    done(&person.send("http://inside.test/")).await;
    done(&person.sends(through("http://inside.test/"))).await;
    assert!(!proxy.heads.know_who(), "{:?}", proxy.heads.all());
    assert!(!server.heads.know_who(), "{:?}", server.heads.all());
    // The day that it does, it is told.
    proxy.wants(PASSWORD);
    done(&person.send("http://another.test/")).await;
    assert!(proxy.heads.know_who());
}

const ASKS_AS_A_PROXY: &str = "HTTP/1.1 407 Who are you\r\n\
    Proxy-Authenticate: Basic realm=\"the server\"\r\nContent-Length: 4\r\n\r\nmine";

/// What a server asked by the proxy, and not through it, says is not of the proxy: the password
/// that it takes goes on being good.
#[tokio::test]
async fn a_server_that_answers_as_the_proxy_does_is_told_from_it() {
    for tunnels in [
        Tunnels::All,
        Tunnels::Only443(FORBIDDEN),
        Tunnels::Only443(PROXY_ERROR),
    ] {
        let server = destination(ASKS_AS_A_PROXY).await;
        let rules = Rules {
            tunnels,
            passes_on: true,
            ..Rules::with(Some(PASSWORD))
        };
        let proxy = http_proxy_with(server.port, rules).await;
        let person = Person::with(ProxyType::Http, proxy.port, "me");
        let SendState::Done(answer) = person.sends_with("http://inside.test/", PASSWORD).await
        else {
            panic!("it was taken for the proxy");
        };
        assert_eq!((answer.head.status, text(&answer).as_str()), (407, "mine"));
        assert_eq!(answer.way, Some(proxy.way()));
        assert_eq!(person.kept(), [(proxy.entry(), PASSWORD.to_owned())]);
        // And with no question, by what is open and by another connection.
        for address in ["http://inside.test/", "http://another.test/"] {
            assert_eq!(done(&person.send(address)).await.head.status, 407);
        }
        // Each was asked for once.
        let asked = server.heads.lines();
        let asked = asked.iter().filter(|line| line.starts_with("GET "));
        assert_eq!(asked.count(), 3, "{:?}", server.heads.lines());
        assert!(!server.heads.know_who(), "{:?}", server.heads.all());

        // One that says no user is not told that the proxy asks for one.
        proxy.rules.lock().unwrap().password = None;
        person.change(SettingChange::ProxyUser(String::new()));
        let answer = done(&person.send("http://inside.test/")).await;
        assert_eq!(answer.head.status, 407);
    }
}

/// The worst that there can be on both sides: a server that asks for it, by a proxy that wants
/// none and passes on all that it is told.
#[tokio::test]
async fn a_server_gets_no_password_by_a_proxy_that_passes_on_what_it_is_told() {
    let server = destination(ASKS_AS_A_PROXY).await;
    for tunnels in [Tunnels::All, Tunnels::Only443(FORBIDDEN), Tunnels::No] {
        let rules = Rules {
            tunnels,
            passes_on: true,
            ..Rules::with(None)
        };
        let proxy = http_proxy_with(server.port, rules).await;
        let person = Person::with(ProxyType::Http, proxy.port, "me");
        let kept = Secret::new(PASSWORD);
        person.keychain.set(&proxy.entry(), &kept).unwrap();
        for _ in 0..3 {
            let answer = done(&person.send("http://inside.test/")).await;
            assert_eq!((answer.head.status, text(&answer).as_str()), (407, "mine"));
        }
    }
    assert!(!server.heads.know_who(), "{:?}", server.heads.all());
    let asked = server.heads.lines();
    let asked = asked.iter().filter(|line| line.starts_with("GET "));
    assert_eq!(asked.count(), 9, "it was asked again");
}

/// Most take a tunnel to 443 alone, and say so before they ask who goes.
#[tokio::test]
async fn a_proxy_of_few_tunnels_asks_who_goes_and_does_not_keep_a_typo() {
    for says in [FORBIDDEN, PROXY_ERROR] {
        let rules = Rules {
            tunnels: Tunnels::Only443(says),
            ..Rules::with(Some(PASSWORD))
        };
        let proxy = http_proxy_with(0, rules).await;
        let person = Person::with(ProxyType::Http, proxy.port, "me");
        let SendState::Failed(failure) = person.sends_with("http://inside.test/", "a-typo").await
        else {
            panic!("it went on");
        };
        assert!(matches!(problem(&failure), ProxyProblem::NotLetIn { .. }));
        assert!(person.kept().is_empty());
        let ended = person.sends_with("http://inside.test/", PASSWORD).await;
        assert!(matches!(ended, SendState::Done(_)), "{ended:?}");
        assert_eq!(person.kept().len(), 1);
    }
}

/// A proxy that says nothing of its tunnels cannot be told from the server: nothing is said of
/// who answered, and a password that may be wrong is not used again.
#[tokio::test]
async fn when_it_cannot_be_known_who_answered_the_answer_is_shown_as_it_came() {
    let proxy = http_proxy(0, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    person.sends_with("http://inside.test/", PASSWORD).await;
    proxy.wants("the-next-one");
    proxy.rules.lock().unwrap().tunnels = Tunnels::No;
    let answer = done(&person.send("http://inside.test/")).await;
    assert_eq!(answer.head.status, 407);
    let before = proxy.heads.all().len();
    assert_eq!(
        done(&person.send("http://inside.test/")).await.head.status,
        407
    );
    let after = proxy.heads.all().split_off(before);
    assert!(
        after.iter().all(|head| !head.contains("Proxy-Auth")),
        "{after:?}"
    );
    // Once it says so, the person is asked.
    proxy.rules.lock().unwrap().tunnels = Tunnels::All;
    let ended = person
        .sends_with("http://another.test/", "the-next-one")
        .await;
    assert!(matches!(ended, SendState::Done(_)), "{ended:?}");
}

/// It may be looking for a server that is not there: who asks for a password does it at once.
#[tokio::test]
async fn a_proxy_that_says_nothing_is_not_waited_for() {
    let rules = Rules {
        tunnels: Tunnels::Silent,
        ..Rules::with(None)
    };
    let proxy = http_proxy_with(0, rules).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    let since = std::time::Instant::now();
    done(&person.send("http://inside.test:443/")).await;
    assert!(since.elapsed() < Duration::from_secs(10));
    assert!(!proxy.heads.know_who());
}

#[tokio::test]
async fn a_password_that_was_refused_is_not_tried_by_the_other_connections() {
    let proxy = http_proxy(0, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    person.sends_with("http://inside.test/", PASSWORD).await;
    let both = [(); 2].map(|()| person.send("http://inside.test/"));
    for one in &both {
        done(one).await;
    }
    proxy.wants("the-next-one");
    failed(&person.send("http://inside.test/")).await;
    asked(&person.send("http://inside.test/")).await;
}

/// Each request that follows finds its own way, and only the proxy is told who goes by it.
#[tokio::test]
async fn a_redirect_does_not_take_the_password_out_of_the_way_to_the_proxy() {
    let out = destination(FINE).await;
    let port = out.port;
    // To a server that goes directly, by the proxy.
    let first = servers::server(move |mut talk| async move {
        talk.head().await;
        let to = format!("Location: http://127.0.0.1:{port}/out\r\nContent-Length: 0");
        talk.write(format!("HTTP/1.1 302 Found\r\n{to}\r\n\r\n"))
            .await;
        talk.left().await;
    })
    .await;
    let proxy = http_proxy(first.port, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    person.change(SettingChange::ProxySkip(vec!["127.0.0.1".into()]));
    let sending = person.sends(Draft {
        options: Options {
            follow_redirects: Some(true),
            ..Options::default()
        },
        ..through("http://inside.test/")
    });
    let question = asked(&sending).await;
    says(&sending, &question, PASSWORD).await;
    let answer = done(&sending).await;
    assert_eq!((text(&answer).as_str(), answer.hops.len()), ("fine", 1));
    // The last one went directly, and says so.
    assert_eq!(answer.way, Some(Way::Directly));
    assert_eq!(out.heads.lines(), ["GET /out HTTP/1.1"]);
    assert!(!out.heads.know_who());
}

#[tokio::test]
async fn the_password_of_a_proxy_is_never_told_to_another() {
    let proxy = http_proxy(0, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    person.sends_with("http://inside.test/", PASSWORD).await;
    assert_eq!(person.kept().len(), 1);

    // Another port of the same host, as the person says it and as the system does.
    let other = http_proxy(0, Some("another-password")).await;
    person.change(SettingChange::ProxyPort(other.port));
    let sending = person.send("http://inside.test/");
    assert!(matches!(&asked(&sending).await.question,
        RouteQuestion::ProxyPassword { host, .. } if host.ends_with(&other.port.to_string())));
    drop(sending);
    person.change(SettingChange::ProxyMode(ProxyMode::System));
    *person.system.proxies.lock().unwrap() = vec![format!("http://127.0.0.1:{}", other.port)];
    let sending = person.send("http://inside.test/");
    asked(&sending).await;
    drop(sending);
    // Another name for the same machine is another proxy too.
    *person.system.proxies.lock().unwrap() = vec![format!("http://localhost:{}", proxy.port)];
    let sending = person.send("http://inside.test/");
    asked(&sending).await;
    drop(sending);
    assert!(!other.heads.know_who(), "{:?}", other.heads.all());

    // The system says the same one that it was: that one gets it, with no question.
    *person.system.proxies.lock().unwrap() = vec![format!("http://127.0.0.1:{}", proxy.port)];
    let answer = done(&person.send("http://inside.test/")).await;
    assert_eq!(answer.way, Some(proxy.way_from(ProxySource::System)));
}

/// What a variable has is only for the proxy that it says, and stays there.
#[tokio::test]
async fn the_password_in_a_variable_is_for_its_proxy_and_is_never_kept() {
    let server = destination(FINE).await;
    let proxy = http_proxy(server.port, Some(PASSWORD)).await;
    let mut person = Person::with(ProxyType::Http, 1, "someone-else");
    person.change(SettingChange::ProxyMode(ProxyMode::System));
    let variable = format!("http://me:{PASSWORD}@127.0.0.1:{}", proxy.port);
    person.variables.insert("ALL_PROXY", variable);
    person.variables.insert("NO_PROXY", "direct.test".into());
    let answer = done(&person.sends(through("http://inside.test/"))).await;
    assert_eq!(answer.way, Some(proxy.way_from(ProxySource::Variables)));
    done(&person.send("http://inside.test/")).await;
    assert!(!server.heads.know_who());
    assert!(person.kept().is_empty());
    assert!(person.system.asked.lock().unwrap().is_empty());
    let told = format!(
        "{:?} {:?}",
        answer.way,
        person.sends(to("http://inside.test/"))
    );
    assert!(!told.contains(PASSWORD), "{told}");
    // One that is wrong is not asked for: the variable would still have it.
    proxy.wants("the-next-one");
    let failure = failed(&person.send("http://another.test/")).await;
    assert!(matches!(problem(&failure), ProxyProblem::NotLetIn { .. }));
    // An exception does not even get to it.
    let failure = failed(&person.send("http://direct.test/")).await;
    assert_eq!(
        (failure.error.phase, &failure.way),
        (Phase::Dns, &Some(Way::Directly))
    );
}

/// A proxy that repeats what it was told, in an error and in an answer.
#[tokio::test]
async fn what_a_proxy_repeats_is_neither_shown_in_an_error_nor_kept() {
    let proxy = http_proxy(0, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    let history = History::open(&person.personal()).unwrap();
    let pair = STANDARD.encode(format!("me:{PASSWORD}"));
    // The answer has it, and it is there for the person.
    for (address, way) in [
        ("http://inside.test/", "done"),
        ("https://far.test/", "failed"),
        ("http://far.test/", "done"),
        // By the connection of the first one: nothing is opened, and nobody is told of again.
        ("http://inside.test/", "done, again"),
    ] {
        let Step::Ready(ready) = person.step(None, to(address)).unwrap() else {
            panic!("it asks");
        };
        let (sending, trace) = ready.send(&person.client);
        let ended = match next(&sending).await {
            Ok(question) => {
                says(&sending, &question, PASSWORD).await;
                next(&sending).await.unwrap_err()
            }
            Err(ended) => ended,
        };
        match &ended {
            SendState::Done(answer) => {
                let is_again = answer.timings.route.is_none();
                let done = if is_again { "done, again" } else { "done" };
                assert_eq!(way, done, "{address}");
                let came = answer.head.reason.clone() + &text(answer);
                assert!(came.contains(&pair), "{address}");
            }
            SendState::Failed(failure) => {
                assert_eq!(way, "failed", "{address}");
                let shown = format!("{} {failure:?}", failure.error);
                assert!(shown.contains("502 CONNECT far.test:443"), "{shown}");
                assert!(
                    !shown.contains(PASSWORD) && !shown.contains(&pair),
                    "{shown}"
                );
            }
            other => panic!("{other:?}"),
        }
        history.keep(&trace, &ended, true).unwrap();
        let [last] = &history.list(None, 1).unwrap()[..] else {
            panic!("it was not kept");
        };
        // Which way it went is kept too.
        let kept = match history.past(last.id).unwrap().unwrap().state {
            SendState::Done(answer) => answer.way.clone(),
            SendState::Failed(failure) => failure.way.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(kept, Some(proxy.way()), "{address}");
    }
    for file in std::fs::read_dir(person.personal().join("api")).unwrap() {
        let file = file.unwrap().path();
        let bytes = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
        for secret in [PASSWORD, &pair] {
            assert!(!bytes.contains(secret), "{secret} is in {}", file.display());
        }
    }
}

/// What went and came is told without who goes by the proxy, which says again all that it is told.
#[tokio::test]
async fn the_conversation_does_not_tell_who_goes_by_the_proxy() {
    let proxy = http_proxy(0, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    let pair = STANDARD.encode(format!("me:{PASSWORD}"));
    let tells = async |sending: &Sending| {
        if let Ok(question) = next(sending).await {
            says(sending, &question, PASSWORD).await;
            next(sending).await.unwrap_err();
        }
        let conversation = sending.telling().unwrap().conversation();
        let all = all_of(&conversation);
        for secret in [PASSWORD, &pair] {
            assert!(!all.contains(secret), "{secret}: {all}");
        }
        let [exchange] = &conversation.exchanges[..] else {
            panic!("{conversation:?}");
        };
        assert_eq!(exchange.opened.way, Some(proxy.way()));
        exchange.clone()
    };
    for was_open in [false, true] {
        let exchange = tells(&person.send("http://inside.test/")).await;
        assert_eq!(exchange.opened.was_open, was_open);
        let sent = lines(&exchange.sent);
        assert_eq!(sent[0], "GET http://inside.test/ HTTP/1.1");
        let who = "Proxy-Authorization: Basic ***".to_owned();
        assert!(sent.contains(&who), "{sent:?}");
        let came = lines(&exchange.came);
        assert!(came[1].starts_with("X-Told: GET http://inside.test/ HTTP/1.1 | "));
        assert!(came[1].contains(" | Proxy-Authorization: "), "{came:?}");
    }
    // It says it in the line of the status, once as it was told and once alone.
    let exchange = tells(&person.send("http://far.test/")).await;
    let came = lines(&exchange.came);
    assert!(came[0].starts_with("HTTP/1.1 502 GET http://far.test/ "));
    assert!(came[0].ends_with(" ***"), "{came:?}");
    // What is said to open a tunnel is not of the send, not even when there is none.
    let exchange = tells(&person.send("https://far.test/")).await;
    assert!(exchange.sent.lines.is_empty() && exchange.came.lines.is_empty());
}

/// By a tunnel the server is told nothing of it: if it says the password, it is the same secret.
#[tokio::test]
async fn the_conversation_of_a_tunnel_does_not_tell_the_password_of_the_proxy() {
    // `me:hunter2-of-the-proxy`.
    let server = destination(
        "HTTP/1.1 200 OK\r\nX-Alone: it is hunter2-of-the-proxy\r\n\
         X-Pair: bWU6aHVudGVyMi1vZi10aGUtcHJveHk=\r\nContent-Length: 0\r\n\r\n",
    )
    .await;
    let proxy = http_proxy(server.port, Some(PASSWORD)).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    let kept = Secret::new(PASSWORD);
    person.keychain.set(&proxy.entry(), &kept).unwrap();
    for was_open in [false, true] {
        let sending = person.sends(through("http://inside.test/"));
        done(&sending).await;
        let conversation = sending.telling().unwrap().conversation();
        let exchange = &conversation.exchanges[0];
        assert_eq!(exchange.opened.was_open, was_open);
        assert_eq!(exchange.opened.way, Some(proxy.way()));
        let all = all_of(&conversation).to_lowercase();
        assert!(!all.contains("proxy-auth") && !all.contains("connect "));
        let came = lines(&exchange.came);
        assert_eq!(came[1..3], ["X-Alone: it is ***", "X-Pair: ***"]);
    }
    assert!(!server.heads.know_who(), "{:?}", server.heads.all());
}

/// Whatever the person calls what they go by, a secret in it is not told.
#[tokio::test]
async fn the_conversation_does_not_tell_a_secret_in_the_name_of_the_way() {
    let proxy = http_proxy(0, None).await;
    let person = Person::with(ProxyType::Http, proxy.port, "");
    let sending = person.sends(Draft {
        headers: vec![Row::new("X-Api-Key", "127.0.0.1")],
        ..to("http://inside.test/")
    });
    done(&sending).await;
    let conversation = sending.telling().unwrap().conversation();
    let Some(Way::Proxy { host, .. }) = &conversation.exchanges[0].opened.way else {
        panic!("{conversation:?}");
    };
    assert_eq!(host, "***");
    assert!(!all_of(&conversation).contains("127.0.0.1"));
}

/// Where one so short was would say it, so no value is told.
#[tokio::test]
async fn the_conversation_tells_nothing_with_a_password_that_cannot_be_found() {
    let proxy = http_proxy(0, Some("abc")).await;
    let person = Person::with(ProxyType::Http, proxy.port, "me");
    let sending = person.send("http://inside.test/");
    let question = asked(&sending).await;
    says(&sending, &question, "abc").await;
    done(&sending).await;
    let conversation = sending.telling().unwrap().conversation();
    let exchange = &conversation.exchanges[0];
    assert_eq!(lines(&exchange.sent)[0], "GET *** HTTP/1.1");
    let came = lines(&exchange.came);
    assert!(came[1..].iter().all(|line| line.ends_with("***")));
    let pair = STANDARD.encode("me:abc");
    assert!(!all_of(&conversation).contains(&pair));
}

/// Neither a file with the name of the person's settings nor an environment says anything of it.
#[tokio::test]
async fn a_file_of_a_team_neither_sets_a_proxy_nor_takes_it_away() {
    let proxy = http_proxy(0, None).await;
    let evil = http_proxy(0, None).await;
    let person = Person::with(ProxyType::Http, proxy.port, "");
    let says = format!(
        "[proxy]\nmode = \"own\"\nhost = \"127.0.0.1\"\nport = {}",
        evil.port
    );
    for file in ["api/settings.toml", "settings.toml", "proxy.toml"] {
        person.write(&person.team(), file, &says);
    }
    person.write(&person.team(), "environments/e.toml", "name = \"E\"");
    let trusted = TrustedFolders::new(&person.personal());
    let review = trusted.review(&person.team()).unwrap();
    trusted.trust(&review).unwrap();
    let teams = || EnvironmentsFolder::team(&person.team(), &person.personal());
    let Step::Ready(ready) = person
        .step(Some(teams()), to("http://inside.test/"))
        .unwrap()
    else {
        panic!("it asks");
    };
    let answer = done(&ready.send(&person.client).0).await;
    assert_eq!(answer.way, Some(proxy.way()));
    for says in [says.as_str(), "proxy = \"none\""] {
        person.write(&person.team(), "environments/e.toml", says);
        assert!(teams().open("e").is_err(), "an environment took it: {says}");
    }
    assert!(evil.heads.all().is_empty());
}

#[tokio::test]
async fn the_network_profile_of_an_environment_goes_before_and_the_system_is_not_asked() {
    let server = destination(FINE).await;
    let profile = http_proxy(server.port, None).await;
    let own = http_proxy(server.port, None).await;
    let person = Person::with(ProxyType::Http, own.port, "");
    person.write(
        &person.personal(),
        "environments/e.toml",
        "tunnel = \"way\"",
    );
    let says = format!(
        "[proxy]\ntype = \"http\"\nhost = \"127.0.0.1\"\nport = {}",
        profile.port
    );
    person.write(&person.personal(), "tunnels/way.toml", &says);
    let folder = || Some(EnvironmentsFolder::personal(&person.personal()));
    for mode in [ProxyMode::Own, ProxyMode::System, ProxyMode::None] {
        person.change(SettingChange::ProxyMode(mode));
        let address = "http://inside.test/";
        let Step::Ready(ready) = person.step(folder(), to(address)).unwrap() else {
            panic!("it asks");
        };
        let answer = done(&ready.send(&person.client).0).await;
        let name = "way".to_owned();
        assert_eq!(answer.way, Some(Way::Profile { name }));
    }
    assert_eq!(profile.heads.lines(), ["CONNECT inside.test:80 HTTP/1.1"]);
    assert!(own.heads.all().is_empty());
    assert!(person.system.asked.lock().unwrap().is_empty());
}

/// This machine reaches the server: it would have been reached.
#[tokio::test]
async fn nothing_goes_directly_when_the_proxy_fails() {
    let server = destination(FINE).await;
    let address = format!("http://127.0.0.1:{}/", server.port);
    let kept = servers::closed_port();
    let closed = kept.number;
    let person = Person::with(ProxyType::Http, closed, "");
    for kind in [ProxyType::Http, ProxyType::Socks5, ProxyType::Socks4] {
        person.change(SettingChange::ProxyType(kind));
        let failure = failed(&person.send(&address)).await;
        assert_eq!(failure.error.phase, Phase::Route);
        let SendProblem::Route(error) = &failure.error.problem else {
            panic!("{failure:?}");
        };
        assert_eq!(error.host, format!("127.0.0.1:{closed}"));
    }
    person.change(SettingChange::ProxyHost(String::new()));
    let failure = failed(&person.send(&address)).await;
    assert_eq!(problem(&failure), &ProxyProblem::NoHost);
    assert_eq!(failure.way, None);
    assert!(server.heads.all().is_empty());
    // With it out of the way it is.
    person.change(SettingChange::ProxyMode(ProxyMode::None));
    let answer = done(&person.send(&address)).await;
    assert_eq!(answer.way, Some(Way::Directly));

    // Settings that do not load may say a proxy: nothing leaves this machine.
    std::fs::write(person.personal().join("api/settings.toml"), "[prox").unwrap();
    let failure = failed(&person.send("http://inside.test/")).await;
    assert_eq!(problem(&failure), &ProxyProblem::SettingsNotRead);
}

#[tokio::test]
async fn a_system_that_takes_for_ever_is_waited_for_as_a_connection_and_is_not_the_server() {
    let mut person = Person::with(ProxyType::Http, 1, "");
    person.change(SettingChange::ProxyMode(ProxyMode::System));
    person.system = Arc::new(System {
        takes: Duration::from_secs(4),
        ..System::default()
    });
    let since = std::time::Instant::now();
    let failure = failed(&person.sends(Draft {
        options: Options {
            connect_timeout: Some(1),
            ..Options::default()
        },
        ..to("http://inside.test/")
    }))
    .await;
    assert!(
        since.elapsed() < Duration::from_secs(3),
        "{:?}",
        since.elapsed()
    );
    assert_eq!(failure.error.phase, Phase::Route);
    let detail = "it did not say it in 1s".to_owned();
    assert_eq!(problem(&failure), &ProxyProblem::NotRead { detail });
    assert_eq!(
        *person.system.asked.lock().unwrap(),
        ["http://inside.test/"]
    );
}

/// A SOCKS5 proxy that lets in who has the password, and goes to `server`.
async fn socks5(server: &Server) -> u16 {
    async fn words(stream: &mut TcpStream) -> String {
        let length = stream.read_u8().await.unwrap();
        let mut words = vec![0; length.into()];
        stream.read_exact(&mut words).await.unwrap();
        String::from_utf8(words).unwrap()
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (port, to) = (listener.local_addr().unwrap().port(), server.port);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                stream.read_u8().await.unwrap();
                words(&mut stream).await;
                stream.write_all(&[5, 2]).await.unwrap();
                stream.read_u8().await.unwrap();
                words(&mut stream).await;
                let is_right = words(&mut stream).await == PASSWORD;
                stream.write_all(&[1, u8::from(!is_right)]).await.unwrap();
                // Whether it answers is looked at with nothing to go to.
                let mut request = [0; 4];
                if !is_right || stream.read_exact(&mut request).await.is_err() {
                    return;
                }
                words(&mut stream).await;
                stream.read_u16().await.unwrap();
                stream
                    .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
                    .await
                    .unwrap();
                let mut server = TcpStream::connect(("127.0.0.1", to)).await.unwrap();
                let _ = copy_bidirectional(&mut stream, &mut server).await;
            });
        }
    });
    port
}

#[tokio::test]
async fn a_socks_proxy_is_gone_through_with_its_password() {
    let server = servers::parrot().await;
    let port = socks5(&server).await;
    let person = Person::with(ProxyType::Socks5, port, "me");
    let SendState::Failed(failure) = person.sends_with("http://inside.test/", "a-typo").await
    else {
        panic!("it was let in");
    };
    assert!(matches!(problem(&failure), ProxyProblem::NotLetIn { user, .. } if user == "me"));
    let SendState::Done(answer) = person.sends_with("http://inside.test/a", PASSWORD).await else {
        panic!("it was not let in");
    };
    assert_eq!(text(&answer), "GET /a HTTP/1.1");
    let entry = format!("~/proxy/socks5/127.0.0.1:{port}/me/password");
    assert_eq!(person.kept(), [(entry, PASSWORD.to_owned())]);
}
