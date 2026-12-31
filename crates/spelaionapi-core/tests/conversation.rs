//! What went and came by the network, as it is told: what a server saw and said, how far a send
//! that failed got, and what tries to get a secret out of it, from each place where one can be.

mod servers;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use hyper::Response;
use hyper::header::HeaderValue;
use servers::*;
use sha2::{Digest as _, Sha256};
use spelaion_files::FileOf;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::collections::{
    ApiKeyPlace, Auth, Body, CollectionsFolder, Content, Options, Part, Row,
};
use spelaionapi_core::conversation::{Conversation, Exchange, Head, Piece, Text};
use spelaionapi_core::environments::{EnvironmentsFolder, RequestOf, Step, Unsent};
use spelaionapi_core::proxy::PersonsProxy;
use spelaionapi_core::send::{
    Client, Draft, Limit, Outgoing, Payload, SendProblem, SendState, Terms, TlsSettings,
};

/// From the environment. With all that is written another way in an address, a JSON and an HTML.
const KEPT: &str = "kept&s3cr+t/\"<'=é";
/// The same, that can be in a name.
const PLAIN: &str = "plain-in-the-file";
/// What a variable has that nothing says to be a secret, but for where it is used.
const USED: &str = "us3d&as-a-s3cret";
/// The same, that is too short to be looked for.
const BRIEF: &str = "~7";
/// Two lines, as a program of Windows writes them.
const LINES: &str = "l1ne-one of it\r\nl1ne-two of it\r\n";

/// Longer than what is kept of a body, and longer still as a form writes it.
fn long() -> String {
    (0..12_000).map(|at| format!("k{at:05}&é\"")).collect()
}

/// The same with each of its secrets, asked for one by one.
fn whole(conversation: &Conversation, text: &Text) -> String {
    let one = |piece: &Piece| match piece {
        Piece::Said(said) => said.clone(),
        Piece::Hidden { id, .. } => conversation.secret(*id).unwrap().to_owned(),
        Piece::File { bytes } => format!("[{bytes}]"),
    };
    text.iter().map(one).collect()
}

fn whole_lines(conversation: &Conversation, head: &Head) -> Vec<String> {
    let lines = head.lines.iter();
    lines.map(|line| whole(conversation, line)).collect()
}

fn body(exchange: &Exchange) -> String {
    let body = exchange.body.as_ref().expect("it had a body");
    told(body.text.as_ref().expect("it is text"))
}

/// As `openssl x509 -fingerprint -sha256` writes it.
fn fingerprint(certificate: &[u8]) -> String {
    let bytes = Sha256::digest(certificate);
    let bytes: Vec<String> = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
    bytes.join(":")
}

fn in_json(text: &str) -> String {
    let whole = serde_json::to_string(text).unwrap();
    whole[1..whole.len() - 1].to_owned()
}

/// Each way to write a secret.
fn ways(secret: &str) -> Vec<String> {
    let encoded: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
    let html = secret
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;");
    vec![
        secret.to_owned(),
        in_json(secret),
        in_json(&in_json(secret)),
        encoded.replace('+', "%20"),
        encoded,
        html,
        STANDARD.encode(secret),
        URL_SAFE_NO_PAD.encode(secret),
    ]
}

fn has_none(conversation: &Conversation, secrets: &[&str]) {
    let all = all_of(conversation).to_lowercase();
    for secret in secrets {
        for way in ways(secret) {
            assert!(!all.contains(&way.to_lowercase()), "{way} is in\n{all}");
        }
    }
}

/// The lines of each request that a server got, and its body.
type Got = Arc<Mutex<Vec<(Vec<String>, String)>>>;

/// A server that notes what it gets, and answers what `says` of it: all but the end of its head,
/// and its body.
async fn noting(
    says: impl Fn(&[String], &str) -> (String, String) + Clone + Send + Sync + 'static,
) -> (Server, Got) {
    let got = Got::default();
    let ours = got.clone();
    let server = server(move |mut talk| {
        let (says, ours) = (says.clone(), ours.clone());
        async move {
            while let Some(head) = talk.head().await {
                let length = head.iter().find_map(|line| {
                    let (name, value) = line.split_once(": ")?;
                    let is_it = name.eq_ignore_ascii_case("content-length");
                    is_it.then(|| value.parse().unwrap())
                });
                let body = talk.body(length.unwrap_or(0)).await;
                let body = String::from_utf8_lossy(&body).into_owned();
                let (head_of_it, says) = says(&head, &body);
                ours.lock().unwrap().push((head, body));
                let length = says.len();
                talk.write(format!(
                    "{head_of_it}\r\nContent-Length: {length}\r\n\r\n{says}"
                ))
                .await;
            }
        }
    })
    .await;
    (server, got)
}

fn ok(head: &[String], _: &str) -> (String, String) {
    ("HTTP/1.1 200 OK".to_owned(), head[0].clone())
}

/// Says all that it is sent, as it came and decoded, in each place of its answer.
fn telltale(head: &[String], body: &str) -> (String, String) {
    let asked = head[0].split(' ').nth(1).unwrap();
    let query = asked.split_once('?').map_or("", |(_, query)| query);
    let decoded: Vec<_> = url::form_urlencoded::parse(query.as_bytes()).collect();
    let basic = head.iter().find_map(|line| {
        let encoded = line.split_once("Basic ")?.1;
        Some(String::from_utf8(STANDARD.decode(encoded).unwrap()).unwrap())
    });
    let said =
        serde_json::json!({ "head": head, "body": body, "decoded": decoded, "basic": basic });
    let one_line = body.replace(['\r', '\n'], " ");
    let head = format!(
        "HTTP/1.1 200 {asked}\r\nX-Echo: {}\r\nX-Json: {said}\r\nX-Body: {one_line}\r\nSet-Cookie: s=minted-cookie; Path=/\r\n\
         Location: https://a.test/minted-path?code=minted-in-location#minted-after\r\nX-Token: minted-token\r\nX-{PLAIN}: 1",
        head.join("; "),
    );
    (head, String::new())
}

struct Person {
    dir: tempfile::TempDir,
    client: Client,
}

impl Person {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let person = Self {
            dir,
            client: Client::new(),
        };
        person.write(
            "environments/e.toml",
            &format!(
                "name = \"Testing\"\n[variables]\nkept = {{ secret = \"env:KEPT\" }}\n\
                 pin = {{ secret = \"env:PIN\" }}\nplain = {{ secret = \"env:PLAIN\" }}\nteam = \"{PLAIN}\"\n\
                 lines = {{ secret = \"env:LINES\" }}\nlong = {{ secret = \"env:LONG\" }}\n\
                 used = \"{USED}\"\nbrief = \"{BRIEF}\""
            ),
        );
        person.write("apis/c/_folder.toml", "");
        person
    }

    /// One with more variables that nothing says to be a secret: who goes to it, and `password`, and
    /// what is none.
    fn with_a_database(password: &str) -> Self {
        let person = Self::new();
        let file = person.dir.path().join("environments/e.toml");
        let mut environment = std::fs::read_to_string(&file).unwrap();
        environment += &format!(
            "\ndb = \"{}\"\nwho = \"app\"\nhost = \"api.b.test\"\nregion = \"eu-west-1\"\n\
             page = \"20\"\npages = \"20, 30\"\nquoted = '\"limit\"'\nfields = '\"limit\": 20, \"a\": [{{}}]'\n\
             more = ', \"limit\": 20'",
            in_json(password)
        );
        std::fs::write(&file, environment).unwrap();
        person
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.dir.path().join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, format!("schema_version = 1\n{text}")).unwrap();
    }

    fn unsent(&self, draft: Draft) -> Unsent {
        let files = CollectionsFolder::new(self.dir.path(), FileOf::Person);
        let environment = EnvironmentsFolder::personal(self.dir.path())
            .open("e")
            .unwrap();
        Unsent {
            draft,
            given: Some(files.given_in("c").unwrap()),
            environment: Some(environment),
            request: RequestOf::New,
            proxy: PersonsProxy::directly(),
            trusted: None,
        }
    }

    /// All that is shown of `draft` before it is sent.
    fn seen(&self, draft: Draft) -> String {
        let sources = SecretSources {
            environment: Arc::new(|name| panic!("{name} was read")),
            ..SecretSources::system()
        };
        let seen = self.unsent(draft).preview(&self.client, &sources);
        format!("{:?}", seen.unwrap())
    }

    /// Sends `draft` as the app does, and waits for what was said.
    async fn send(&self, draft: Draft) -> Arc<Conversation> {
        self.ends(draft).await.1
    }

    /// The same, and how it ended.
    async fn ends(&self, draft: Draft) -> (SendState, Arc<Conversation>) {
        let sources = SecretSources {
            environment: Arc::new(|name| match name {
                "KEPT" => Some(KEPT.to_owned()),
                "PIN" => Some("042".to_owned()),
                "PLAIN" => Some(PLAIN.to_owned()),
                "LINES" => Some(LINES.to_owned()),
                "LONG" => Some(long()),
                _ => None,
            }),
            ..SecretSources::system()
        };
        let Step::Ready(ready) = self.unsent(draft).prepare(&sources).unwrap() else {
            panic!("it asks");
        };
        let (mut sending, _) = ready.send(&self.client);
        let state = end(&mut sending).await;
        (state, sending.telling().unwrap().conversation())
    }
}

fn to(server: &Server, rest: &str) -> Draft {
    Draft {
        method: "POST".into(),
        address: format!("http://127.0.0.1:{}{rest}", server.port),
        ..Draft::default()
    }
}

fn text(text: impl Into<String>) -> Content {
    Content::Text {
        text: text.into(),
        variables: true,
    }
}

async fn said(client: &Client, outgoing: Outgoing, terms: Terms) -> (SendState, Arc<Conversation>) {
    let mut sending = client.send(outgoing, terms);
    let state = end(&mut sending).await;
    (state, sending.telling().unwrap().conversation())
}

#[tokio::test]
async fn what_is_told_is_what_the_server_got_and_said_letter_by_letter() {
    const SAID: &str = "HTTP/1.1 103 Early Hints\r\nlink: </a.css>\r\n\r\n\
        HTTP/1.1 201 Made it\r\nServer: a test\r\nX-ONE: 1\r\nx-two:2\r\nx-one: 3";
    let (server, got) = noting(|_, _| (SAID.to_owned(), "hello".to_owned())).await;
    let headers = [
        ("X-First", "1"),
        ("accept", "text/plain; q=0.5"),
        ("X-First", "2"),
        ("X-Ñ-not", "ñandú"),
    ];
    let headers = headers.map(|(name, value)| (name.to_owned(), value.to_owned()));
    let address = format!("http://localhost:{}/a%20b/ñ?q=1&r=a+b#here", server.port);
    let outgoing = Outgoing::new("PUT", &address, &headers[..3], "{\"a\": 1}").unwrap();
    let (_, conversation) = said(&Client::new(), outgoing, Terms::default()).await;

    let [exchange] = &conversation.exchanges[..] else {
        panic!("{conversation:?}");
    };
    let (head, sent_body) = got.lock().unwrap()[0].clone();
    assert_eq!(lines(&exchange.sent), head);
    assert!(head.contains(&"Content-Length: 8".to_owned()), "{head:?}");
    assert_eq!(body(exchange), sent_body);
    assert!(exchange.body.as_ref().unwrap().is_whole);
    let came: Vec<&str> = SAID.split("\r\n").filter(|line| !line.is_empty()).collect();
    let mut told = lines(&exchange.came);
    assert_eq!(told.pop().unwrap(), "Content-Length: 5");
    assert_eq!(told, came);

    let opened = &exchange.opened;
    assert_eq!(told_of(&opened.name), "localhost");
    let addresses: Vec<String> = opened.addresses.iter().map(super_told).collect();
    assert!(addresses.contains(&"127.0.0.1".to_owned()), "{addresses:?}");
    assert_eq!(
        told_of(&opened.connected),
        format!("127.0.0.1:{}", server.port)
    );
    assert_eq!(opened.tls, None);
    assert!(opened.certificates.is_empty());
    assert!(!opened.was_open && opened.way.is_none());
}

fn super_told(text: &Text) -> String {
    told(text)
}

fn told_of(text: &Option<Text>) -> String {
    told(text.as_ref().expect("it is told"))
}

/// Of a head of HTTP/2: what a server gets of it has no order between names.
fn sorted(mut lines: Vec<String>) -> Vec<String> {
    lines.sort();
    lines
}

#[tokio::test]
async fn by_http2_it_is_what_the_server_got_and_said_too() {
    let authority = Authority::new();
    let got = Arc::new(Mutex::new(Vec::new()));
    let ours = got.clone();
    let server = secure(&authority, &["localhost"], VALID, &["h2"], move |request| {
        let uri = request.uri();
        let mut lines = vec![
            format!(":method: {}", request.method()),
            format!(":scheme: {}", uri.scheme_str().unwrap()),
            format!(":authority: {}", uri.authority().unwrap()),
            format!(":path: {}", uri.path_and_query().unwrap()),
        ];
        let headers = request.headers().iter();
        lines.extend(headers.map(|(name, value)| format!("{name}: {}", value.to_str().unwrap())));
        ours.lock().unwrap().push(lines);
        async {
            let mut response = Response::new(Pieces::whole("hello"));
            let headers = response.headers_mut();
            headers.insert("x-one", HeaderValue::from_static("1"));
            headers.append("x-one", HeaderValue::from_static("2"));
            headers.insert("date", HeaderValue::from_static("today"));
            Ok(response)
        }
    })
    .await;
    // What is of a connection of HTTP/1.1 does not go by this one.
    let headers = [
        ("X-First", "1"),
        ("Connection", "keep-alive, X-Mine"),
        ("X-Mine", "1"),
        ("Keep-Alive", "1"),
        ("Upgrade", "x"),
        ("TE", "gzip"),
    ];
    let headers = headers.map(|(name, value)| (name.to_owned(), value.to_owned()));
    let address = format!("https://localhost:{}/a?q=1", server.port);
    let client = Client::new();
    for (method, body) in [
        ("GET", ""),
        ("DELETE", ""),
        ("OPTIONS", ""),
        ("POST", ""),
        ("POST", "abc"),
        ("GET", "abc"),
    ] {
        let outgoing = Outgoing::new(method, &address, &headers, body).unwrap();
        let (_, conversation) = said(&client, outgoing, authority.trusted()).await;
        let [exchange] = &conversation.exchanges[..] else {
            panic!("{conversation:?}");
        };
        let sent = got.lock().unwrap().pop().unwrap();
        assert_eq!(
            sorted(lines(&exchange.sent)),
            sorted(sent),
            "{method} {body}"
        );
        assert_eq!(
            sorted(lines(&exchange.came)),
            [":status: 200", "date: today", "x-one: 1", "x-one: 2"]
        );
    }
}

#[tokio::test]
async fn the_connection_and_the_certificate_are_the_ones_that_the_server_has() {
    for (only, version) in [
        (&rustls::version::TLS12, "TLS 1.2"),
        (&rustls::version::TLS13, "TLS 1.3"),
    ] {
        let mut authority = Authority::new();
        authority.only = Some(only);
        authority.shows_itself = true;
        let names = ["localhost", "*.shop.test", "127.0.0.1"];
        let hello = |_| async { Ok(Response::new(Pieces::whole("hello"))) };
        let server = secure(&authority, &names, VALID, &["http/1.1"], hello).await;
        let client = Client::new();
        let address = format!("https://localhost:{}/", server.port);
        let (state, conversation) = said(&client, get(&address), authority.trusted()).await;
        assert!(matches!(state, SendState::Done(_)), "{state:?}");
        let opened = &conversation.exchanges[0].opened;
        let tls = opened.tls.as_ref().unwrap();
        let (their_version, their_cipher) = server.seen.agreed().pop().unwrap();
        assert_eq!(tls.version, version);
        assert_eq!(tls.version, their_version.replace("v1_", " 1."));
        assert_eq!(tls.cipher, their_cipher.replace("TLS13_", "TLS_"));
        assert_eq!(tls.protocol.as_deref(), Some("http/1.1"));
        assert!(tls.is_verified);
        let theirs: Vec<String> = server.shows.iter().map(|one| fingerprint(one)).collect();
        let shown = opened.certificates.iter();
        let shown: Vec<&str> = shown.map(|one| one.fingerprint.as_str()).collect();
        assert_eq!(shown, theirs);
        let [certificate, its_issuer] = &opened.certificates[..] else {
            panic!("{opened:?}");
        };
        let its_issuer = its_issuer.says.as_ref().unwrap();
        assert_eq!(told(&its_issuer.subject), "CN=A test's CA");
        let says = certificate.says.as_ref().unwrap();
        assert_eq!(told(&says.issuer), "CN=A test's CA");
        assert_eq!(says.names.iter().map(told).collect::<Vec<_>>(), names);
        assert_eq!((says.until - says.from) / 86_400, VALID.1 - VALID.0);

        // By the same connection: how it was opened is told, and that it was before.
        let (_, again) = said(&client, get(&address), authority.trusted()).await;
        let now = &again.exchanges[0].opened;
        assert_eq!(server.seen.connections(), 1);
        assert!(now.was_open);
        assert_eq!(now.certificates, opened.certificates);
        assert_eq!(
            lines(&again.exchanges[0].sent),
            lines(&conversation.exchanges[0].sent)
        );

        // Another send, that does not look at it, says so.
        let unverified = Terms {
            tls: TlsSettings {
                unverified: true,
                ..TlsSettings::default()
            },
            ..Terms::default()
        };
        let (_, conversation) = said(&client, get(&address), unverified).await;
        let opened = &conversation.exchanges[0].opened;
        assert!(!opened.was_open);
        assert!(!opened.tls.as_ref().unwrap().is_verified);
        assert_eq!(opened.certificates[0], *certificate);
    }
}

/// What `curl -v` says of the same request, which it is given with the headers that we sent.
async fn curl(address: &str, sent: &[String], more: &[&str]) -> Vec<String> {
    let mut curl = tokio::process::Command::new("curl");
    curl.args(["-v", "-s", "--max-time", "20", "--noproxy", "*"]);
    for line in sent {
        let is_its_own = line.starts_with("Host: ") || !line.contains(": ");
        if !is_its_own {
            curl.args(["-H", line]);
        }
    }
    let said = curl.args(more).arg(address).output().await;
    let said = said.expect("this test needs curl").stderr;
    let said = String::from_utf8(said).unwrap();
    said.lines()
        .map(|line| line.trim_end().to_owned())
        .collect()
}

/// The lines of `said` that start with `mark`, without it.
fn marked(said: &[String], mark: &str) -> Vec<String> {
    let lines = said.iter().filter_map(|line| line.strip_prefix(mark));
    lines
        .map(|line| line.trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect()
}

#[tokio::test]
async fn it_is_what_curl_says_too() {
    let (server, _) = noting(|_, _| {
        let head = "HTTP/1.1 404 Not here\r\nServer: a test\r\nx-one: 1\r\nX-One: 2";
        (head.to_owned(), "hello".to_owned())
    })
    .await;
    let address = format!("http://localhost:{}/a%20b?q=1", server.port);
    let headers = [("X-First".to_owned(), "1".to_owned())];
    let outgoing = Outgoing::new("GET", &address, &headers, "").unwrap();
    let (_, conversation) = said(&Client::new(), outgoing, Terms::default()).await;
    let exchange = &conversation.exchanges[0];
    let sent = lines(&exchange.sent);
    let theirs = curl(&address, &sent, &[]).await;
    // It writes its own first ones in another order.
    assert_eq!(sorted(marked(&theirs, ">")), sorted(sent), "{theirs:?}");
    assert_eq!(marked(&theirs, "<"), lines(&exchange.came), "{theirs:?}");

    let authority = Authority::new();
    let hello = |_| async { Ok(Response::new(Pieces::whole("hello"))) };
    let server = secure(&authority, &["localhost"], VALID, &["http/1.1"], hello).await;
    let address = format!("https://localhost:{}/", server.port);
    let (_, conversation) = said(&Client::new(), get(&address), authority.trusted()).await;
    let exchange = &conversation.exchanges[0];
    let theirs = curl(&address, &lines(&exchange.sent), &["-k", "--http1.1"]).await;
    let theirs = marked(&theirs, "*");
    let agreed = theirs
        .iter()
        .find_map(|line| line.strip_prefix("SSL connection using TLSv"));
    let Some(agreed) = agreed else {
        // The one of Windows and the one of macOS say less: they are not made with OpenSSL.
        assert_ne!(std::env::consts::OS, "linux", "{theirs:?}");
        return;
    };
    let tls = exchange.opened.tls.as_ref().unwrap();
    let cipher = agreed.split(" / ").nth(1).unwrap();
    assert_eq!(format!("TLS {}", &agreed[..3]), tls.version);
    assert_eq!(cipher, tls.cipher);
    let says = exchange.opened.certificates[0].says.as_ref().unwrap();
    for line in [
        format!("issuer: {}", told(&says.issuer)),
        format!("start date: {}", as_openssl(says.from)),
        format!("expire date: {}", as_openssl(says.until)),
    ] {
        assert!(theirs.contains(&line), "{line} is not in {theirs:?}");
    }
}

/// `Jan  2 03:04:05 2026 GMT`.
fn as_openssl(at: i64) -> String {
    let at = time::OffsetDateTime::from_unix_timestamp(at).unwrap();
    let (hour, minute, second) = at.to_hms();
    format!(
        "{} {:>2} {hour:02}:{minute:02}:{second:02} {} GMT",
        &at.month().to_string()[..3],
        at.day(),
        at.year()
    )
}

#[tokio::test]
async fn a_send_that_fails_says_how_far_it_got() {
    let client = Client::new();
    let fails = async |address: String, terms: Terms| {
        let (state, conversation) = said(&client, get(&address), terms).await;
        assert!(matches!(state, SendState::Failed(_)), "{state:?}");
        let [exchange] = &conversation.exchanges[..] else {
            panic!("{conversation:?}");
        };
        exchange.clone()
    };

    // The name gave nothing.
    let exchange = fails("http://nobody.invalid/".into(), Terms::default()).await;
    assert_eq!(told_of(&exchange.opened.name), "nobody.invalid");
    assert!(exchange.opened.addresses.is_empty());
    assert!(exchange.sent.lines.is_empty());

    // Nothing listens there.
    let closed = closed_port();
    let address = format!("http://localhost:{}/", closed.number);
    let exchange = fails(address, Terms::default()).await;
    assert!(!exchange.opened.addresses.is_empty());
    assert_eq!(exchange.opened.connected, None);
    assert!(exchange.sent.lines.is_empty());

    // The system does not believe its certificate: it is the one to see.
    let authority = Authority::new();
    let hello = |_| async { Ok(Response::new(Pieces::whole("hello"))) };
    let secured = secure(&authority, &["localhost"], VALID, &["h2"], hello).await;
    let exchange = fails(
        format!("https://localhost:{}/", secured.port),
        Terms::default(),
    )
    .await;
    assert!(exchange.opened.connected.is_some());
    assert_eq!(exchange.opened.tls, None);
    let says = exchange.opened.certificates[0].says.as_ref().unwrap();
    assert_eq!(told(&says.issuer), "CN=A test's CA");
    assert!(exchange.sent.lines.is_empty() && exchange.body.is_none());

    // It got the request, and left.
    let leaves = server(|mut talk| async move {
        talk.head().await;
    })
    .await;
    let exchange = fails(
        format!("http://127.0.0.1:{}/a", leaves.port),
        Terms::default(),
    )
    .await;
    assert_eq!(exchange.opened.name, None);
    assert_eq!(lines(&exchange.sent)[0], "GET /a HTTP/1.1");
    assert!(exchange.came.lines.is_empty());

    // It said something, and nothing after it.
    let stays = server(|mut talk| async move {
        talk.head().await;
        talk.write("HTTP/1.1 200 OK\r\nX-Half: 1\r\nX-Ha").await;
        talk.left().await;
    })
    .await;
    let terms = within(1_000, Some(300));
    let exchange = fails(format!("http://127.0.0.1:{}/a", stays.port), terms).await;
    assert_eq!(
        lines(&exchange.came),
        ["HTTP/1.1 200 OK", "X-Half: 1", "***"]
    );

    // It is something else that answers.
    let other = server(|mut talk| async move {
        talk.write("SSH-2.0-OpenSSH_9.9\r\n").await;
        talk.left().await;
    })
    .await;
    let exchange = fails(
        format!("http://127.0.0.1:{}/a", other.port),
        Terms::default(),
    )
    .await;
    assert_eq!(lines(&exchange.came), ["SSH-2.0-OpenSSH_9.9"]);
}

/// What the request says that it may take ends it, and all that went and came by then is told.
#[tokio::test]
async fn a_send_that_takes_more_than_its_request_says_tells_how_far_it_got() {
    let person = Person::new();
    let ends = async |address: String, connect_timeout, timeout| {
        let draft = Draft {
            method: "GET".into(),
            address,
            options: Options {
                connect_timeout,
                timeout,
                ..Options::default()
            },
            ..Draft::default()
        };
        let start = std::time::Instant::now();
        let (state, conversation) = person.ends(draft).await;
        let SendState::Failed(failure) = state else {
            panic!("{state:?}");
        };
        let SendProblem::TimedOut { limit, after } = failure.error.problem else {
            panic!("{failure:?}");
        };
        assert_eq!(after, Duration::from_secs(1));
        assert!(start.elapsed() >= after, "{:?}", start.elapsed());
        (limit, conversation.exchanges.clone())
    };

    // It takes the connection, and says nothing in it.
    let silent = server(|mut talk| async move { talk.left().await }).await;
    let address = format!("https://127.0.0.1:{}/", silent.port);
    let (limit, exchanges) = ends(address, Some(1), None).await;
    assert_eq!((limit, exchanges.len()), (Limit::Connect, 1));
    assert!(exchanges[0].opened.connected.is_some() && exchanges[0].opened.tls.is_none());
    assert!(exchanges[0].sent.lines.is_empty() && exchanges[0].body.is_none());

    // Each of its answers takes less than that, and both take more: it is one time for all.
    let slow = server(|mut talk| async move {
        while let Some(head) = talk.head().await {
            tokio::time::sleep(Duration::from_millis(700)).await;
            if head[0].starts_with("GET /first") {
                talk.write("HTTP/1.1 302 Found\r\nLocation: /then\r\nContent-Length: 0\r\n\r\n")
                    .await;
            } else {
                talk.answer("too late").await;
            }
        }
    })
    .await;
    let address = format!("http://127.0.0.1:{}/first", slow.port);
    let (limit, exchanges) = ends(address, None, Some(1)).await;
    assert_eq!((limit, exchanges.len()), (Limit::Whole, 2));
    assert_eq!(lines(&exchanges[0].came)[0], "HTTP/1.1 302 Found");
    assert_eq!(lines(&exchanges[1].sent)[0], "GET /then HTTP/1.1");
    assert!(exchanges[1].came.lines.is_empty());
    assert_eq!(slow.seen.times("GET /then"), 1);
}

#[tokio::test]
async fn it_is_told_when_the_send_has_ended() {
    let quiet = server(|mut talk| async move {
        talk.head().await;
        talk.left().await;
    })
    .await;
    let mut sending = Client::new().send(
        get(format!("http://127.0.0.1:{}/", quiet.port)),
        Terms::default(),
    );
    until("it was asked", || quiet.seen.times("GET") == 1).await;
    assert!(sending.telling().is_none());
    sending.cancel();
    end(&mut sending).await;
    let conversation = sending.telling().unwrap().conversation();
    assert_eq!(lines(&conversation.exchanges[0].sent)[0], "GET / HTTP/1.1");
}

fn asks_as(auth: Auth) -> Draft {
    Draft {
        auth: Some(auth),
        ..Draft::default()
    }
}

/// Each place of a request, and each way to write it there. A server says it all back in its
/// status, its headers and its names; and with one that says nothing, only what was sent can say
/// that it is a secret.
#[tokio::test]
async fn no_secret_is_told_from_any_place_of_a_request_nor_of_its_answer() {
    let person = Person::new();
    let (server, got) = noting(telltale).await;
    let (quiet, _) = noting(|_, _| ("HTTP/1.1 200 OK".to_owned(), String::new())).await;
    let bearer = |token: &str| {
        asks_as(Auth::Bearer {
            token: token.into(),
        })
    };
    let basic = |username: &str, password: &str| {
        asks_as(Auth::Basic {
            username: username.into(),
            password: password.into(),
        })
    };
    // Nothing in its name says that it is one.
    let key = |value: &str, place| {
        asks_as(Auth::ApiKey {
            name: "X-Team".into(),
            value: value.into(),
            place,
        })
    };
    let with_header = |name: &str, value: &str| Draft {
        headers: vec![Row::new(name, value)],
        ..Draft::default()
    };
    let with_body = |body: Body| Draft {
        body: Some(body),
        ..Draft::default()
    };
    let part = |name: &str, value: &str| Part {
        name: name.into(),
        value: Some(value.into()),
        file: None,
        content_type: None,
        enabled: true,
        description: None,
    };
    let at = |rest: &str| Draft {
        address: rest.into(),
        ..Draft::default()
    };
    let drafts = [
        (bearer("{{kept}}"), KEPT),
        (bearer("typed-bearer"), "typed-bearer"),
        (basic("ana", "{{kept}}"), KEPT),
        (basic("ana", "typed-password"), "typed-password"),
        (basic("{{plain}}", ""), PLAIN),
        (key("{{kept}}", ApiKeyPlace::Header), KEPT),
        (key("{{kept}}", ApiKeyPlace::Query), KEPT),
        (key("typed-key", ApiKeyPlace::Header), "typed-key"),
        (key("typed-key", ApiKeyPlace::Query), "typed-key"),
        // By its name alone, however short it is.
        (with_header("X-Api-Key", "typed-header"), "typed-header"),
        (
            with_header("Authorization", "Token typed-by-hand"),
            "typed-by-hand",
        ),
        (
            with_header("Cookie", "a=typed-cookie; b={{kept}}"),
            "typed-cookie",
        ),
        // One that has no name, and one in base64, which can end as if it were a name.
        (with_header("Cookie", "typed-nameless"), "typed-nameless"),
        (
            with_header("Cookie", "a=1; dHlwZWQtc2VjcmV0LW5yMTI="),
            "dHlwZWQtc2VjcmV0LW5yMTI",
        ),
        (
            with_header("Cookie", "a=; typed-nameless"),
            "typed-nameless",
        ),
        (
            with_header("Referer", "https://a.test/?a=1&token=typed-referer"),
            "typed-referer",
        ),
        (
            with_header("X-Note", "session=typed-in-text"),
            "typed-in-text",
        ),
        // By its shape alone.
        (
            with_header("X-Note", "ghp_0123456789abcdefghij"),
            "ghp_0123456789abcdefghij",
        ),
        (
            with_header("X-Note", "https://ana:typed-user@a.test/"),
            "typed-user",
        ),
        (
            with_header("ghp_0123456789abcdefghij", "1"),
            "ghp_0123456789abcdefghij",
        ),
        // Nothing says it but that it is a secret of the environment.
        (with_header("X-Note", "a {{kept}} b"), KEPT),
        (at("/v1/{{plain}}/x"), PLAIN),
        (at("/v1;token=typed-in-path/x"), "typed-in-path"),
        (at("/v1?a={{kept}}&b=2"), KEPT),
        (at("/v1?a=1&token=typed-query&b=2"), "typed-query"),
        (at("/v1?to%6Ben=typed-query&b=2"), "typed-query"),
        // It has a `?`, or another query starts there.
        (at("/v1?password=typed?after-that&b=2"), "after-that"),
        (at("/v1?a=1?token=typed-query&b=2"), "typed-query"),
        // It has a `&` that nobody encoded.
        (at("/v1?password=typed&after-that"), "after-that"),
        (
            at("/v1?filter={\"note\":\"why?\",\"password\":\"typed-inside\"}"),
            "typed-inside",
        ),
        (
            at("/v1?{\"password\":\"typed?inside\"}&b=2"),
            "typed?inside",
        ),
        (
            at("/v1?{\"password\":\"typed=inside\"}&b=2"),
            "typed=inside",
        ),
        (at("/v1?password%3Dtyped-query"), "typed-query"),
        (
            at("/v1?filter=%7B%22password%22%3A%22typed-inside%22%7D"),
            "typed-inside",
        ),
        (
            at("/v1?ghp_0123456789abcdefghij"),
            "ghp_0123456789abcdefghij",
        ),
        (
            with_body(Body::Json(text(
                "{\"password\": \"typed-json\", \"b\": {\"a\": \"{{kept}}\"}}",
            ))),
            "typed-json",
        ),
        (
            with_body(Body::Json(text(
                "{\"inside\": \"{\\\"token\\\": \\\"typed-deeper\\\"}\"}",
            ))),
            "typed-deeper",
        ),
        (with_body(Body::Json(text("{\"a\": \"{{kept}}\"}"))), KEPT),
        (
            with_body(Body::Xml(text("<a><password>typed-xml</password></a>"))),
            "typed-xml",
        ),
        (with_body(Body::Text(text("hello {{kept}}"))), KEPT),
        (
            with_body(Body::Text(text("user=ana&secret=typed-text"))),
            "typed-text",
        ),
        (
            with_body(Body::Form {
                fields: vec![
                    Row::new("api_key", "typed-field"),
                    Row::new("a", "{{kept}}"),
                ],
            }),
            "typed-field",
        ),
        (
            with_body(Body::Multipart {
                parts: vec![part("password", "typed-part"), part("a", "{{kept}}")],
            }),
            "typed-part",
        ),
    ];
    for (mut draft, secret) in drafts {
        let rest = std::mem::take(&mut draft.address);
        let base = to(&server, if rest.is_empty() { "/a?q=1" } else { &rest });
        draft.address = base.address;
        draft.method = base.method;
        let mut alone = draft.clone();
        let there = if rest.is_empty() { "/a?q=1" } else { &rest };
        alone.address = to(&quiet, there).address;
        let conversation = person.send(alone).await;
        has_none(&conversation, &[secret]);
        draft.headers.push(Row::new("X-Used", "{{kept}} {{plain}}"));
        let conversation = person.send(draft).await;
        let (head, sent_body) = got.lock().unwrap().pop().unwrap();
        let all = format!("{}\n{sent_body}", head.join("\n"));
        assert!(
            ways(secret)
                .iter()
                .any(|way| all.to_lowercase().contains(&way.to_lowercase()))
                || all.contains("Basic "),
            "the server never had {secret}: {all}"
        );
        let minted = [
            "minted-cookie",
            "minted-in-location",
            "minted-after",
            "minted-token",
        ];
        has_none(
            &conversation,
            &[&[secret, KEPT, PLAIN][..], &minted].concat(),
        );

        // And each one is there for who asks for it: nothing else is lost.
        let exchange = &conversation.exchanges[0];
        assert_eq!(whole_lines(&conversation, &exchange.sent), head);
        if !sent_body.is_empty() {
            let told = exchange.body.as_ref().unwrap().text.as_ref().unwrap();
            assert_eq!(whole(&conversation, told), sent_body);
        }
        let (came, _) = telltale(&head, &sent_body);
        let came: Vec<&str> = came.split("\r\n").collect();
        let mut told = whole_lines(&conversation, &exchange.came);
        told.pop();
        assert_eq!(told, came);
    }
}

#[tokio::test]
async fn what_is_no_secret_stays_and_each_one_is_called_what_it_is() {
    let person = Person::new();
    let (server, _) = noting(|_, _| {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nDate: Tue, 29 Dec 2026 01:27:16 GMT\r\n\
                    Cache-Control: max-age=60, private\r\nSet-Cookie: sid=minted; Path=/";
        (head.to_owned(), "{}".to_owned())
    })
    .await;
    let draft = Draft {
        auth: Some(Auth::Bearer {
            token: "{{kept}}".into(),
        }),
        headers: vec![
            Row::new("Proxy-Authorization", "Bearer typed-by-hand"),
            Row::new("Cookie", "theme=dark-one; sid=typed"),
            Row::new("X-Page", "2"),
        ],
        body: Some(Body::Json(text("{\"name\": \"Ana\", \"pin\": 12}"))),
        ..to(&server, "/v1/people?page=2&token=typed-query")
    };
    let conversation = person.send(draft).await;
    let exchange = &conversation.exchanges[0];
    let sent = lines(&exchange.sent);
    assert_eq!(sent[0], "POST /v1/people?page=2&token=*** HTTP/1.1");
    for line in [
        "Authorization: Bearer ***",
        "Proxy-Authorization: Bearer ***",
        "Cookie: theme=***; sid=***",
        "X-Page: 2",
    ] {
        assert!(sent.contains(&line.to_owned()), "{sent:?}");
    }
    assert_eq!(body(exchange), "{\"name\": \"Ana\", \"pin\": ***}");
    assert_eq!(
        lines(&exchange.came),
        [
            "HTTP/1.1 200 OK",
            "Content-Type: application/json",
            "Date: Tue, 29 Dec 2026 01:27:16 GMT",
            "Cache-Control: max-age=60, private",
            "Set-Cookie: ***",
            "Content-Length: 2",
        ]
    );
    let names: Vec<&str> = exchange
        .sent
        .lines
        .iter()
        .flatten()
        .filter_map(|piece| match piece {
            Piece::Hidden { name, .. } => Some(name.as_str()),
            Piece::Said(_) | Piece::File { .. } => None,
        })
        .collect();
    assert_eq!(
        names,
        [
            "token",
            "Proxy-Authorization",
            "theme",
            "sid",
            "Authorization"
        ]
    );
    assert_eq!(conversation.secret(1_000), None);
}

/// It can be anywhere, and nothing would find it: no value is told, and each can be asked for.
#[tokio::test]
async fn with_a_secret_that_is_too_short_to_be_found_no_value_is_told() {
    let person = Person::new();
    let (server, got) = noting(|_, body| {
        (
            format!("HTTP/1.1 200 pin {body}\r\nX-Said: 1042\r\nX-042: 1"),
            String::new(),
        )
    })
    .await;
    let draft = Draft {
        headers: vec![Row::new("X-Note", "{{pin}}")],
        body: Some(Body::Text(text("my {{pin}}"))),
        ..to(&server, "/a/{{pin}}?q=042")
    };
    let conversation = person.send(draft).await;
    let exchange = &conversation.exchanges[0];
    let sent = lines(&exchange.sent);
    assert_eq!(sent[0], "POST *** HTTP/1.1");
    assert!(sent.contains(&"***: ***".to_owned()), "{sent:?}");
    assert_eq!(body(exchange), "***");
    // What each one is called says nothing either.
    let heads = [&exchange.sent, &exchange.came].map(|head| head.lines.iter().flatten());
    for piece in heads.into_iter().flatten() {
        if let Piece::Hidden { name, .. } = piece {
            assert!(!name.contains("042"), "{name}");
        }
    }
    assert_eq!(
        lines(&exchange.came),
        [
            "HTTP/1.1 200 ***",
            "***: ***",
            "***: ***",
            "Content-Length: ***"
        ]
    );
    let (head, _) = got.lock().unwrap().pop().unwrap();
    assert_eq!(whole_lines(&conversation, &exchange.sent), head);
}

#[tokio::test]
async fn each_redirect_is_told_and_what_a_server_says_in_it_is_no_way_out() {
    let person = Person::new();
    let (other, _) = noting(|head, _| {
        let asked = head[0].split(' ').nth(1).unwrap().to_owned();
        (
            format!("HTTP/1.1 200 OK\r\nX-Asked: {asked}"),
            String::new(),
        )
    })
    .await;
    let port = other.port;
    let (server, _) = noting(move |head, _| {
        let to = if head[0].contains("/first") {
            "/second?code=minted-code&session_state=minted-state#minted-after".to_owned()
        } else {
            format!("http://localhost:{port}/third/minted?x=minted-code&y=minted-elsewhere")
        };
        // What it gave before comes back with no name.
        let again = head.iter().find_map(|line| line.strip_prefix("Cookie: s="));
        let again = again.unwrap_or("nothing");
        let head = format!(
            "HTTP/1.1 302 Found\r\nLocation: {to}\r\nSet-Cookie: s=minted-cookie\r\nX-Said: {again}"
        );
        (head, String::new())
    })
    .await;
    let draft = Draft {
        method: "GET".into(),
        headers: vec![Row::new("X-Used", "{{kept}}")],
        options: Options {
            follow_redirects: Some(true),
            ..Options::default()
        },
        ..to(&server, "/first")
    };
    let conversation = person.send(draft).await;
    let [first, second, third] = &conversation.exchanges[..] else {
        panic!("{conversation:?}");
    };
    has_none(
        &conversation,
        &[
            KEPT,
            "minted-code",
            "minted-state",
            "minted-after",
            "minted-elsewhere",
            "minted-cookie",
        ],
    );
    assert!(
        lines(&first.came).contains(&"Location: /second?***".to_owned()),
        "{first:?}"
    );
    assert_eq!(lines(&second.sent)[0], "GET /second?*** HTTP/1.1");
    assert!(second.opened.was_open);
    let sent = lines(&second.sent);
    assert!(sent.contains(&"Cookie: s=***".to_owned()), "{sent:?}");
    // To another server went no secret, and so it says.
    assert_eq!(told(&third.to), format!("http://localhost:{port}"));
    let sent = lines(&third.sent);
    assert_eq!(sent[0], "GET /third/minted?*** HTTP/1.1");
    assert!(
        !sent.iter().any(|line| line.starts_with("X-Used")),
        "{sent:?}"
    );
    assert_eq!(
        whole_lines(&conversation, &third.sent)[0],
        "GET /third/minted?x=minted-code&y=minted-elsewhere HTTP/1.1"
    );
}

/// Of a send that came with no list of its secrets, what each thing is called says which they are.
#[tokio::test]
async fn what_is_called_as_a_secret_is_hidden_with_nobody_saying_that_it_is_one() {
    let (server, _) = noting(ok).await;
    let part = |name: &str, value: &str| {
        format!("--b\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n")
    };
    let parts = format!(
        "{}{}--b--\r\n",
        part("password", "in-a-part"),
        part("a", "told")
    );
    for (content_type, sent, secret) in [
        (
            "multipart/form-data; boundary=b",
            parts.as_str(),
            "in-a-part",
        ),
        (
            "application/x-www-form-urlencoded",
            "a=told&api_key=in-a-form",
            "in-a-form",
        ),
        (
            "application/json",
            "{\"a\": \"told\", \"token\": \"in-a-json\"}",
            "in-a-json",
        ),
        (
            "text/xml",
            "<a>told<password>in-an-xml</password></a>",
            "in-an-xml",
        ),
    ] {
        let headers = [("Content-Type", content_type), ("X-Api-Key", "in-a-header")];
        let headers = headers.map(|(name, value)| (name.to_owned(), value.to_owned()));
        let address = format!("http://127.0.0.1:{}/?token=in-a-query", server.port);
        let outgoing = Outgoing::new("POST", &address, &headers, sent.to_owned()).unwrap();
        let (_, conversation) = said(&Client::new(), outgoing, Terms::default()).await;
        has_none(&conversation, &[secret, "in-a-header", "in-a-query"]);
        let exchange = &conversation.exchanges[0];
        let shown = body(exchange);
        assert!(shown.contains("told") && shown.contains("***"), "{shown}");
        let text = exchange.body.as_ref().unwrap().text.as_ref().unwrap();
        assert_eq!(whole(&conversation, text), sent);
    }
}

/// A server can write its answer as it likes.
#[tokio::test]
async fn an_answer_that_is_badly_written_has_no_secret_either() {
    let person = Person::new();
    let long = "minted".repeat(50);
    for answer in [
        format!("HTTP/1.1 200 OK\nX-Note: a\n {KEPT}\n\n"),
        "HTTP/1.1 200 OK\r\nSet-Cookie: a=1;\r\n minted-folded\r\n\r\n".to_owned(),
        // Half of it in each line.
        format!(
            "HTTP/1.1 200 OK\r\nX-Note: {}\r\n {}\r\n\r\n",
            &PLAIN[..9],
            &PLAIN[9..]
        ),
        format!("{KEPT} is what you said\r\n\r\n"),
        format!("HTTP/1.1 {KEPT}\r\n\r\n"),
        format!("HTTP/{KEPT} 200 OK\r\n\r\n"),
        format!("hello\r\n{KEPT}: 1\r\nno colon {KEPT}\r\n"),
        format!("HTTP/1.1 200 OK\r\nX-{PLAIN}: 1\r\n{PLAIN}: 1\r\n\r\n"),
        // It goes before the end of one.
        format!("HTTP/1.1 200 OK\r\nX-Note: {}", &KEPT[..KEPT.len() - 2]),
        format!("HTTP/1.1 200 {}", &PLAIN[..PLAIN.len() - 1]),
        // A code has any name, wherever it is told to go next.
        "HTTP/1.1 200 OK\r\nRefresh: 0;url=https://a.test/cb?code=minted-code\r\n\r\n".to_owned(),
        "HTTP/1.1 200 OK\r\nContent-Location: /cb?code=minted-code\r\nX-Said: minted-code\r\n\r\n"
            .to_owned(),
        "HTTP/1.1 200 OK\r\nLink: <https://a.test/cb?a=1&code=minted-code#x>; rel=\"next\"\r\n\r\n"
            .to_owned(),
        "HTTP/1.1 302 Found\r\nLocation : /cb?code=minted-code\r\n\r\n".to_owned(),
        "HTTP/1.1 302 /cb?code=minted-code\r\n\r\n".to_owned(),
        "HTTP/1.1 302 Found\r\nLocation /cb?code=minted-code\r\n\r\n".to_owned(),
        // What it gives is in the same answer again, with no name.
        "HTTP/1.1 200 OK\r\nX-Said: minted-code\r\nSet-Cookie: s=minted-code; Path=/\r\n\r\n"
            .to_owned(),
        "HTTP/1.1 200 OK\r\nX-Said: a minted-token\r\nX-Token: Bearer minted-token\r\n\r\n"
            .to_owned(),
        "HTTP/1.1 200 OK\r\nX-Said: minted-bare\r\nLink: </cb?minted-bare>\r\n\r\n".to_owned(),
        "HTTP/1.1 200 OK\r\nX-Info: session=minted-in-text\r\nX-Said: minted-in-text\r\n\r\n"
            .to_owned(),
        format!("HTTP/1.1 200 OK\r\nSet-Cookie: s=\"{long}\"\r\nX-Said: {long}\r\n\r\n"),
        format!("HTTP/1.1 200 OK\r\nRefresh: 0;url='/cb?code={long}'\r\nX-Said: {long}\r\n\r\n"),
        // Only a part of what it gives.
        "HTTP/1.1 200 OK\r\nSet-Cookie: s=ana%3Aminted0part\r\nX-Said: minted0part\r\n\r\n"
            .to_owned(),
        // Too short to be looked for.
        "HTTP/1.1 200 OK\r\nLink: </cb?code=z9q>\r\n\r\n".to_owned(),
        "HTTP/1.1 200 OK\r\n/cb?code=minted-name: 1\r\n\r\n".to_owned(),
    ]
    .map(String::into_bytes)
    .into_iter()
    // As headers were once written, with one byte for each letter.
    .chain([format!("HTTP/1.1 200 OK\r\nX-Note: {KEPT}\r\n\r\n")
        .chars()
        .map(|letter| u8::try_from(letter).unwrap())
        .collect()])
    {
        let written = answer.clone();
        let server = server(move |mut talk| {
            let answer = written.clone();
            async move {
                talk.head().await;
                talk.write(answer).await;
            }
        })
        .await;
        let draft = Draft {
            headers: vec![Row::new("X-Used", "{{kept}} {{plain}}")],
            ..to(&server, "/")
        };
        let conversation = person.send(draft).await;
        assert!(
            !conversation.exchanges[0].came.lines.is_empty(),
            "{answer:?}"
        );
        let minted = [
            "minted-folded",
            "minted-code",
            "minted-token",
            "minted-bare",
            "z9q",
            "minted-name",
            "minted-in-text",
            "minted0part",
            &long,
        ];
        let halves = ["kept&s3cr+t", "plain-in-the-fil", &PLAIN[..9], &PLAIN[9..]];
        has_none(
            &conversation,
            &[&[KEPT, PLAIN], &minted[..], &halves[..]].concat(),
        );
    }
}

/// It was given in another send, and comes back in this one.
#[tokio::test]
async fn a_cookie_that_was_kept_is_known_when_it_comes_back_with_no_name() {
    let person = Person::new();
    let (server, _) = noting(|head, _| {
        let kept = head.iter().find_map(|line| line.strip_prefix("Cookie: s="));
        let says = kept.map_or("Set-Cookie: s=minted-kept".to_owned(), |kept| {
            format!("X-Said: {kept}")
        });
        (format!("HTTP/1.1 200 OK\r\n{says}"), String::new())
    })
    .await;
    for says in ["Set-Cookie: ***", "X-Said: ***"] {
        let conversation = person.send(to(&server, "/")).await;
        has_none(&conversation, &["minted-kept"]);
        let came = lines(&conversation.exchanges[0].came);
        assert!(came.contains(&says.to_owned()), "{came:?}");
    }
}

/// What a redirect says is made of words that other texts have too.
#[tokio::test]
async fn an_ordinary_sign_in_is_told_with_the_names_of_its_servers() {
    let person = Person::new();
    let (other, _) = noting(|_, _| {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nServer: example\r\n\
                    X-Cache-Key: /www.example.com/index.html\r\nX-Said: a code of the profile";
        (head.to_owned(), String::new())
    })
    .await;
    let port = other.port;
    let (server, _) = noting(move |_, _| {
        let to = format!(
            "http://localhost:{port}/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A{port}%2Fcallback\
             &response_type=code&scope=profile&state=minted-state&host=localhost"
        );
        let head = format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nSet-Cookie: back=http%3A%2F%2Flocalhost");
        (head, String::new())
    })
    .await;
    let draft = Draft {
        method: "GET".into(),
        options: Options {
            follow_redirects: Some(true),
            ..Options::default()
        },
        ..to(&server, "/")
    };
    let conversation = person.send(draft).await;
    has_none(&conversation, &["minted-state"]);
    let last = &conversation.exchanges[1];
    assert_eq!(told(&last.to), format!("http://localhost:{port}"));
    let sent = lines(&last.sent);
    assert!(
        sent.contains(&format!("Host: localhost:{port}")),
        "{sent:?}"
    );
    assert_eq!(
        lines(&last.came),
        [
            "HTTP/1.1 200 OK",
            "Content-Type: text/html; charset=utf-8",
            "Server: example",
            "X-Cache-Key: ***",
            "X-Said: a code of the profile",
            "Content-Length: 0",
        ]
    );
}

/// The cookies that it gave in one answer come back in the next request, and stay for others.
#[tokio::test]
async fn a_server_cannot_keep_it_busy_with_the_cookies_that_it_gives() {
    let person = Person::new();
    for (many, tells) in [(10, true), (60, false)] {
        let (server, _) = noting(move |head, _| {
            if head[0].contains("/again") {
                let names: String = (0..6_000).map(|name| format!("\r\nn{name}:")).collect();
                return (
                    format!("HTTP/1.1 200 OK\r\nX-Said: hello{names}"),
                    String::new(),
                );
            }
            let cookie = |cookie: usize| {
                let value: String = (0..20)
                    .map(|at| format!("word{cookie:02}{at:03}."))
                    .collect();
                format!("\r\nSet-Cookie: c{cookie}={value}; Path=/")
            };
            let cookies: String = (0..many).map(cookie).collect();
            (
                format!("HTTP/1.1 302 Found\r\nLocation: /again{cookies}"),
                String::new(),
            )
        })
        .await;
        let draft = Draft {
            method: "GET".into(),
            options: Options {
                follow_redirects: Some(true),
                ..Options::default()
            },
            ..to(&server, "/")
        };
        let from = std::time::Instant::now();
        let conversation = person.send(draft).await;
        assert!(from.elapsed().as_secs() < 20, "{:?}", from.elapsed());
        let came = lines(&conversation.exchanges[1].came);
        assert_eq!(came.contains(&"X-Said: hello".to_owned()), tells);
    }
}

/// It says so much that looking for all of it in all of it would take minutes.
#[tokio::test]
async fn a_server_cannot_keep_it_busy_nor_make_a_name_of_any_length() {
    let person = Person::new();
    let words: String = (0..6_000).map(|word| format!("w{word:05}.")).collect();
    let names: String = (0..3_000).map(|name| format!("n{name}:\r\n")).collect();
    let long = "a".repeat(1_000);
    for (answer, tells) in [
        (
            format!("HTTP/1.1 302 Found\r\nLocation: /?x={words}\r\nX-Said: hello\r\n{names}\r\n"),
            true,
        ),
        (
            format!(
                "HTTP/1.1 302 Found\r\nLocation: /?{}\r\nX-Said: hello\r\n\r\n",
                words.replace('.', "=1&x")
            ),
            true,
        ),
        // More of them than what is looked for: then nothing that it says is told.
        (
            format!(
                "HTTP/1.1 302 Found\r\nLocation: /?x={}\r\nX-Said: hello\r\n\r\n",
                words.replace('.', "&x=")
            ),
            false,
        ),
        (
            format!(
                "HTTP/1.1 200 OK\r\nX: {{\"token{long}\": [{}1]}}\r\nX-Said: hello\r\n\r\n",
                "1,".repeat(500)
            ),
            true,
        ),
    ] {
        let server = server(move |mut talk| {
            let answer = answer.clone();
            async move {
                talk.head().await;
                talk.write(answer).await;
            }
        })
        .await;
        let draft = Draft {
            method: "GET".into(),
            headers: vec![Row::new("X-Used", "{{kept}}")],
            ..to(&server, "/")
        };
        let from = std::time::Instant::now();
        let conversation = person.send(draft).await;
        // A build with no optimizing, in a computer that does other things.
        assert!(from.elapsed().as_secs() < 20, "{:?}", from.elapsed());
        let came = &conversation.exchanges[0].came;
        assert!(lines(came).len() > 1);
        assert_eq!(lines(came).contains(&"X-Said: hello".to_owned()), tells);
        for piece in came.lines.iter().flatten() {
            if let Piece::Hidden { name, .. } = piece {
                assert!(name.len() <= 100, "{}", name.len());
            }
        }
    }
}

/// What a certificate says was written by who made it, and shown to who asks.
#[tokio::test]
async fn a_certificate_that_says_a_secret_does_not_tell_it() {
    let authority = Authority::new();
    let hello = |_| async { Ok(Response::new(Pieces::whole("hello"))) };
    let name = "ghp-0123.localhost";
    let server = secure(
        &authority,
        &["localhost", name, "ghp_0123456789abcdefghij.test"],
        VALID,
        &["h2"],
        hello,
    )
    .await;
    let address = format!("https://localhost:{}/", server.port);
    let (_, conversation) = said(&Client::new(), get(address), authority.trusted()).await;
    let says = conversation.exchanges[0].opened.certificates[0]
        .says
        .as_ref()
        .unwrap();
    assert_eq!(
        says.names.iter().map(told).collect::<Vec<_>>(),
        ["localhost", name, "***.test"]
    );
}

/// They are told before anything is sent, and one that the send has can be there too.
#[tokio::test]
async fn a_known_secret_in_the_name_of_a_server_or_in_its_certificate_is_hidden() {
    let with = |address: String, secrets: &[&str]| Draft {
        method: "GET".into(),
        address,
        headers: secrets.iter().map(|one| row("X-Api-Key", one)).collect(),
        ..Draft::default()
    };
    let person = Person::new();
    for secret in ["{{plain}}", PLAIN] {
        let address = format!("http://{PLAIN}.invalid/");
        let conversation = person.send(with(address, &[secret])).await;
        let [exchange] = &conversation.exchanges[..] else {
            panic!("{conversation:?}");
        };
        assert_eq!(told(&exchange.to), "http://***.invalid");
        assert_eq!(told_of(&exchange.opened.name), "***.invalid");
        has_none(&conversation, &[PLAIN]);
    }

    let authority = Authority::new();
    let hello = |_| async { Ok(Response::new(Pieces::whole("hello"))) };
    let names = ["localhost", &format!("{PLAIN}.a.test")];
    let server = secure(&authority, &names, VALID, &["h2"], hello).await;
    let certificate = async |secrets: &[&str]| {
        let address = format!("https://localhost:{}/", server.port);
        let conversation = person.send(with(address, secrets)).await;
        let shown = &conversation.exchanges[0].opened.certificates[0];
        let says = shown.says.clone().unwrap();
        let names: Vec<String> = says.names.iter().map(told).collect();
        (told(&says.subject), told(&says.issuer), names)
    };
    let (subject, issuer, names) = certificate(&["{{plain}}"]).await;
    assert_eq!(names, ["localhost", "***.a.test"]);
    let secrets = [&subject, &issuer].map(|name| name.strip_prefix("CN=").unwrap());
    let (subject, issuer, _) = certificate(&secrets).await;
    assert_eq!([subject, issuer], ["CN=***", "CN=***"]);
}

#[tokio::test]
async fn of_a_long_body_or_one_with_files_only_what_can_be_read_is_told() {
    let (server, _) = noting(ok).await;
    let address = format!("http://127.0.0.1:{}/", server.port);
    let client = Client::new();
    let sends = async |body: Payload| {
        let outgoing = Outgoing::new("POST", &address, &[], body).unwrap();
        let (_, conversation) = said(&client, outgoing, Terms::default()).await;
        conversation.exchanges[0].body.clone()
    };
    assert_eq!(sends("".into()).await, None);
    let long = "ñ".repeat(100_000);
    let told_long = sends(long.clone().into()).await.unwrap();
    assert!(told_long.is_cut && told_long.is_whole);
    assert_eq!(told_long.len, 200_000);
    let shown = told(&told_long.text.unwrap());
    assert!(
        long.starts_with(&shown) && shown.len() == 64 * 1024,
        "{}",
        shown.len()
    );
    // One that starts before the end of what is shown is known for one all the same.
    let secret = format!(
        "{}ghp_{}",
        "a ".repeat(32 * 1024 - 5),
        "0123456789".repeat(1_000)
    );
    let told_of_it = told(&sends(secret.into()).await.unwrap().text.unwrap());
    assert!(
        told_of_it.ends_with("a ***"),
        "{}",
        &told_of_it[told_of_it.len() - 20..]
    );
    // Neither is text, and a secret there would not be found.
    for bytes in [vec![0xFF, 0xFE, 0x41, 0x00], b"a\0b".to_vec()] {
        let told = sends(bytes.into()).await.unwrap();
        assert_eq!((told.text, told.is_cut), (None, false));
    }

    let person = Person::new();
    std::fs::write(person.dir.path().join("apis/c/key.pem"), "of-the-file").unwrap();
    let file = Part {
        name: "file".into(),
        value: None,
        file: Some("key.pem".into()),
        content_type: None,
        enabled: true,
        description: None,
    };
    let draft = Draft {
        body: Some(Body::Multipart { parts: vec![file] }),
        ..to(&server, "/")
    };
    let conversation = person.send(draft).await;
    let shown = body(&conversation.exchanges[0]);
    assert!(shown.contains("filename=\"key.pem\""), "{shown}");
    assert!(shown.contains("\r\n\r\n[11]\r\n--"), "{shown}");
    has_none(&conversation, &["of-the-file"]);
    let draft = Draft {
        body: Some(Body::File {
            file: "key.pem".into(),
        }),
        ..to(&server, "/")
    };
    let conversation = person.send(draft).await;
    assert_eq!(body(&conversation.exchanges[0]), "[11]");
    assert!(Path::new(person.dir.path()).exists());
}

fn row(name: &str, value: &str) -> Row {
    Row::new(name, value)
}

/// `value` in each kind of body, and in the address.
fn everywhere(server: &Server, value: &str) -> Vec<Draft> {
    let part = Part {
        name: "a".into(),
        value: Some(value.into()),
        file: None,
        content_type: None,
        enabled: true,
        description: None,
    };
    let of_body = |body| Draft {
        body: Some(body),
        ..to(server, "/")
    };
    vec![
        of_body(Body::Text(text(value))),
        of_body(Body::Text(text(format!("before\r\n{value}\r\nafter")))),
        of_body(Body::Json(text(format!("{{\"a\": \"{value}\"}}")))),
        of_body(Body::Xml(text(format!("<a>{value}</a>")))),
        of_body(Body::Form {
            fields: vec![row("a", value)],
        }),
        of_body(Body::Multipart { parts: vec![part] }),
    ]
}

/// Its line ends change on the way, and a server can write them in another way too.
#[tokio::test]
async fn a_secret_of_several_lines_is_hidden_however_they_end() {
    let person = Person::new();
    for ends in ["\n", "\r\n"] {
        let (server, got) = noting(move |head, body| {
            let body = body.replace("\r\n", "\n").replace('\n', ends);
            let said = serde_json::json!({ "head": head, "body": body });
            let encoded = STANDARD.encode(LINES.replace("\r\n", ends));
            let head = format!("HTTP/1.1 200 OK\r\nX-Json: {said}\r\nX-Encoded: {encoded}");
            (head, String::new())
        })
        .await;
        let mut drafts = everywhere(&server, "{{lines}}");
        drafts.push(to(&server, "/a?a={{lines}}"));
        for draft in drafts {
            let conversation = person.send(draft).await;
            let (head, sent) = got.lock().unwrap().pop().unwrap();
            let sent = format!("{}{sent}", head[0]).replace(['+', ' '], "%20");
            assert!(
                sent.contains("l1ne-two%20of%20it"),
                "it was not sent: {sent}"
            );
            has_none(&conversation, &["l1ne-one of it", "l1ne-two of it"]);
            for encoded in [LINES.to_owned(), LINES.replace("\r\n", "\n")] {
                has_none(&conversation, &[&encoded]);
            }
        }
    }
}

/// Only the start of a body is kept, and with it only the start of the secret.
#[tokio::test]
async fn a_secret_that_goes_past_what_is_kept_of_a_body_shows_none_of_it() {
    let person = Person::new();
    // What ends as a secret starts is one only where something was cut.
    let (server, _) = noting(|_, _| {
        let head = "HTTP/1.1 200 OK\r\nX-End: as k0".to_owned();
        (head, String::new())
    })
    .await;
    let before = "ordinary ".repeat(7_000);
    let drafts = everywhere(&server, "{{long}}");
    for draft in drafts
        .into_iter()
        .chain(everywhere(&server, &format!("{before}{{{{long}}}}")))
    {
        let conversation = person.send(draft).await;
        let shown = conversation.exchanges[0].body.clone().unwrap();
        assert!(shown.is_cut, "all of it was kept");
        let all = all_of(&conversation);
        for part in ["k00000", "k00001", "k08999"] {
            assert!(!all.contains(part), "{part} is told");
        }
        let came = lines(&conversation.exchanges[0].came);
        assert!(came.contains(&"X-End: as k0".to_owned()), "{came:?}");
        // And it says that there was one.
        let shown = shown.text.unwrap();
        assert!(matches!(shown.last(), Some(Piece::Hidden { name, .. }) if name == "long"));
    }
    // The same, typed: its name says that it is one.
    let typed = format!(
        "{{\"user\": \"ana\", \"password\": \"{}\"}}",
        "typed-0ne ".repeat(12_000)
    );
    let draft = Draft {
        body: Some(Body::Json(text(typed))),
        ..to(&server, "/")
    };
    let conversation = person.send(draft).await;
    assert!(body(&conversation.exchanges[0]).contains("\"ana\""));
    has_none(&conversation, &["typed-0ne"]);
}

/// Ten answers as long as they can be, with as much to look for as there can be. One text after
/// another, it took more than 10 GB of memory.
#[tokio::test]
async fn a_server_cannot_keep_it_busy_with_what_it_writes() {
    const NESTED: &str = "%25252561 \\\\\\\\n &amp;amp;amp; %255c%2526amp; ";
    type Word = fn(usize, usize) -> String;
    let other: Word = |at, word| format!("w{at}{word:03}x{word:03}");
    // Each one is the start of the next one.
    let longer: Word = |at, word| "a1".repeat(4 + at * 14 + word);
    // A `;` would end it.
    const AGAIN: &str = "%25252561\\\\\\\\n%255c%2526";
    let longest: Word = |at, word| match word {
        0 => format!("{at}{}", AGAIN.repeat(2_000)),
        _ => format!("w{at}{word:03}"),
    };
    let the_same: Word = |at, word| match word {
        0 => AGAIN.repeat(2_000),
        _ => format!("w{at}{word:03}"),
    };
    let all = "a1".repeat(200);
    let names = |at: usize| format!("\r\nx{at:05}-a1a1a:");
    let long_body = format!("{all}{NESTED}").repeat(300);
    let the_same_body = AGAIN.repeat(5_000);
    for (what, word, filler, body, is_told) in [
        ("a long body", other, "a ".to_owned(), &*long_body, true),
        ("read in every way", other, NESTED.repeat(20), "", true),
        (
            "one inside another",
            longer,
            format!("{all}{NESTED}"),
            "",
            false,
        ),
        (
            "in many names",
            longer,
            (0..100).map(names).collect(),
            "",
            true,
        ),
        ("as long as an answer", longest, "a ".to_owned(), "", true),
        (
            "a body that is cut",
            longest,
            "a ".to_owned(),
            &*long_body,
            true,
        ),
        (
            "the same again",
            the_same,
            "a ".to_owned(),
            &*the_same_body,
            false,
        ),
    ] {
        let (server, _) = noting(move |head, _| {
            let at: usize = head[0].split(['/', ' ']).nth(2).unwrap().parse().unwrap();
            let given: String = (0..14)
                .map(|one| format!("\r\nSet-Cookie: c{at}x{one}={}", word(at, one)))
                .collect();
            let filled = filler.repeat((60 * 1024 - given.len()) / filler.len());
            let next = at + 1;
            let says =
                format!("HTTP/1.1 307 Again\r\nLocation: /{next}{given}\r\nX-Said: {filled}\r\nX-Last: hello");
            (says, String::new())
        })
        .await;
        let draft = Draft {
            options: Options {
                follow_redirects: Some(true),
                ..Options::default()
            },
            body: Some(Body::Text(text(body))),
            ..to(&server, "/0")
        };
        let person = Person::new();
        let from = std::time::Instant::now();
        let conversation = person.send(draft).await;
        println!("{what}: {:?}", from.elapsed());
        assert!(conversation.exchanges.len() > 10, "{what}");
        // What it makes to take long is hidden, and all that comes after it.
        let last = lines(&conversation.exchanges[10].came);
        assert_eq!(
            last.contains(&"X-Last: hello".to_owned()),
            is_told,
            "{what}"
        );
        assert!(
            from.elapsed().as_secs() < 60,
            "{what}: {:?}",
            from.elapsed()
        );
    }
}

/// `value` in each place that says that it is a secret, by its name or by what it is for.
fn used_as_one(server: &Server, value: &str) -> Vec<(&'static str, Draft)> {
    let basic = |username: &str, password: &str| Auth::Basic {
        username: username.into(),
        password: password.into(),
    };
    let key = |place| Auth::ApiKey {
        name: "k".into(),
        value: value.into(),
        place,
    };
    let with = |body: Body| Draft {
        body: Some(body),
        ..to(server, "/")
    };
    let headers = |name: &str, value: String| Draft {
        headers: vec![row(name, &value)],
        ..to(server, "/")
    };
    let asks = |auth: Auth| Draft {
        auth: Some(auth),
        ..to(server, "/")
    };
    let part = Part {
        name: "password".into(),
        value: Some(value.into()),
        file: None,
        content_type: None,
        enabled: true,
        description: None,
    };
    vec![
        (
            "the path",
            Draft {
                path: [("token".to_owned(), value.to_owned())].into(),
                ..to(server, "/a/{token}/b")
            },
        ),
        (
            "the query",
            to(
                server,
                &format!("/?token={}&b=1", value.replace('&', "%26")),
            ),
        ),
        ("a header", headers("X-Api-Key", value.to_owned())),
        ("a part of one", headers("X-Api-Key", format!("v1 {value}"))),
        (
            "Authorization",
            headers("Authorization", format!("Bearer {value}")),
        ),
        ("a cookie", headers("Cookie", format!("sid={value}; b=2"))),
        ("a user", asks(basic(value, ""))),
        ("a password", asks(basic("ada", value))),
        (
            "a token",
            asks(Auth::Bearer {
                token: value.into(),
            }),
        ),
        ("a key in a header", asks(key(ApiKeyPlace::Header))),
        ("a key in the query", asks(key(ApiKeyPlace::Query))),
        (
            "a JSON",
            with(Body::Json(text(format!("{{\"password\": \"{value}\"}}")))),
        ),
        (
            "a form",
            with(Body::Form {
                fields: vec![row("pin", value)],
            }),
        ),
        ("a part", with(Body::Multipart { parts: vec![part] })),
    ]
}

/// What is hidden of a request before it is sent is not told once it went, nor when the server says
/// it again: neither what is written there nor what a variable has.
#[tokio::test]
async fn what_is_hidden_before_it_is_sent_is_hidden_after_too() {
    let (all_of_it, _) = noting(telltale).await;
    // With nothing around it that says what it is.
    let (alone, _) = noting(|_, _| {
        let head = format!("HTTP/1.1 200 {USED}\r\nX-Alone: it is {USED}");
        (head, String::new())
    })
    .await;
    let mut told = Vec::new();
    for (says, server) in [("all of it", &all_of_it), ("it alone", &alone)] {
        for written in ["{{used}}", USED] {
            for (place, draft) in used_as_one(server, written) {
                let person = Person::new();
                let before = person.seen(draft.clone());
                assert!(!before.contains(USED), "{written} in {place}: {before}");
                let all = all_of(&*person.send(draft).await).to_lowercase();
                let mut ways = ways(USED);
                ways.extend(USED.split('&').map(str::to_owned));
                if ways.iter().any(|way| all.contains(&way.to_lowercase())) {
                    told.push(format!("{written} in {place}, and the server says {says}"));
                }
            }
        }
    }
    assert!(told.is_empty(), "{told:#?}");

    // Where nothing says that it is one, both tell it.
    let person = Person::new();
    let draft = Draft {
        path: [("id".to_owned(), "{{used}}".to_owned())].into(),
        ..to(&all_of_it, "/a/{id}/b")
    };
    let encoded = USED.replace('&', "%26");
    assert!(person.seen(draft.clone()).contains(&encoded));
    let conversation = person.send(draft).await;
    let sent = lines(&conversation.exchanges[0].sent);
    assert_eq!(sent[0], format!("POST /a/{encoded}/b HTTP/1.1"));
}

/// Who sends an address that is inside something else, which has a plain name: its user and its
/// password are not for whoever that is said to.
#[tokio::test]
async fn who_sends_an_address_inside_of_a_request_is_hidden_after_too() {
    const INSIDE: &str = "https://ana:my hunter2@a.test/x";
    const ESCAPED: &str = r#"{"next": "https:\/\/ana:my hunter2@a.test\/x"}"#;
    let with = |server: &Server, body: Body| Draft {
        body: Some(body),
        ..to(server, "/")
    };
    let (all_of_it, _) = noting(telltale).await;
    let (alone, _) = noting(|_, _| {
        let head = "HTTP/1.1 200 OK\r\nX-Alone: it is my hunter2".to_owned();
        (head, String::new())
    })
    .await;
    let mut told = Vec::new();
    for (says, server) in [("all of it", &all_of_it), ("it alone", &alone)] {
        let field = || vec![row("next", INSIDE)];
        let in_query: String = url::form_urlencoded::byte_serialize(INSIDE.as_bytes()).collect();
        for (place, draft) in [
            (
                "the query",
                to(
                    server,
                    &format!("/?next={}&b=1", INSIDE.replace(' ', "%20")),
                ),
            ),
            (
                "an encoded query",
                to(server, &format!("/?next={in_query}&b=1")),
            ),
            (
                "a header",
                Draft {
                    headers: vec![row("X-Next", INSIDE)],
                    ..to(server, "/")
                },
            ),
            ("a body", with(server, Body::Text(text(INSIDE.to_owned())))),
            (
                "a JSON",
                with(
                    server,
                    Body::Json(text(format!("{{\"next\": \"{INSIDE}\"}}"))),
                ),
            ),
            (
                "a JSON with its slashes escaped",
                with(server, Body::Json(text(ESCAPED))),
            ),
            (
                "a line of a log",
                with(
                    server,
                    Body::Text(text(format!("10:30 sent {ESCAPED} ok").replace("my ", ""))),
                ),
            ),
            (
                "a XML",
                with(server, Body::Xml(text(format!("<next>{INSIDE}</next>")))),
            ),
            ("a form", with(server, Body::Form { fields: field() })),
            (
                "a part",
                with(
                    server,
                    Body::Multipart {
                        parts: vec![Part {
                            name: "next".into(),
                            value: Some(INSIDE.into()),
                            file: None,
                            content_type: None,
                            enabled: true,
                            description: None,
                        }],
                    },
                ),
            ),
        ] {
            let person = Person::new();
            let before = person.seen(draft.clone());
            let is_hidden = !before.contains("hunter2");
            let all = all_of(&*person.send(draft).await);
            told.extend(
                (all.contains("hunter2") || !is_hidden)
                    .then(|| format!("{place}, and the server says {says} (before: {is_hidden})")),
            );
        }
    }
    assert!(told.is_empty(), "{told:#?}");
}

/// `value` in each place that can have an address, which has a user and a password.
fn as_an_address(server: &Server, value: &str) -> Vec<(&'static str, Draft)> {
    let with = |body: Body| Draft {
        body: Some(body),
        ..to(server, "/")
    };
    let part = Part {
        name: "dsn".into(),
        value: Some(value.into()),
        file: None,
        content_type: None,
        enabled: true,
        description: None,
    };
    let escaped = value.replace('/', "\\/");
    vec![
        ("the query", to(server, &format!("/?dsn={value}&b=1"))),
        (
            "a header",
            Draft {
                headers: vec![row("X-Dsn", value)],
                ..to(server, "/")
            },
        ),
        ("a body", with(Body::Text(text(value)))),
        (
            "a line of a body",
            with(Body::Text(text(format!("10:30 goes to {value} now")))),
        ),
        (
            "a log",
            with(Body::Text(text(format!("[10:30] goes to {value} now")))),
        ),
        (
            "a JSON",
            with(Body::Json(text(format!("{{\"dsn\": \"{value}\"}}")))),
        ),
        (
            "a JSON with its slashes escaped",
            with(Body::Json(text(format!("{{\"dsn\": \"{escaped}\"}}")))),
        ),
        (
            "a XML",
            with(Body::Xml(text(format!("<dsn>{value}</dsn>")))),
        ),
        (
            "a form",
            with(Body::Form {
                fields: vec![row("dsn", value)],
            }),
        ),
        ("a part", with(Body::Multipart { parts: vec![part] })),
    ]
}

/// What is around a variable says that it is a secret, whatever signs there are in what it is
/// worth: a password in base64 usually has a `/`, and an address has none before its `@`.
#[tokio::test]
async fn what_a_variable_has_where_a_secret_goes_is_hidden_whatever_its_signs() {
    const START: &str = "st4rt-of-it";
    const END: &str = "3nd-of-it";
    let (all_of_it, _) = noting(telltale).await;
    let mut found = Vec::new();
    for sign in ["/", "?", "#", "&", "\"", "<", " ", "\\", "/?#&"] {
        let value = format!("{START}{sign}{END}");
        let said = value.clone();
        let (alone, _) = noting(move |_, _| {
            let head = format!("HTTP/1.1 200 OK\r\nX-Alone: it is {said}");
            (head, String::new())
        })
        .await;
        for (says, server) in [("all of it", &all_of_it), ("it alone", &alone)] {
            let mut all = used_as_one(server, "{{db}}");
            all.extend(as_an_address(server, "postgres://app:{{db}}@h/x"));
            let is_seen = all.len();
            all.extend(as_an_address(server, "postgres://{{who}}:{{db}}@h/x"));
            for (at, (place, draft)) in all.into_iter().enumerate() {
                let person = Person::with_a_database(&value);
                if at < is_seen {
                    let before = person.seen(draft.clone());
                    let is_told = before.contains(START) || before.contains(END);
                    assert!(!is_told, "{value} in {place}: {before}");
                }
                let all = all_of(&*person.send(draft).await);
                let is_told = |way: &String| all.contains(way);
                if all.contains(START) || all.contains(END) || ways(&value).iter().any(is_told) {
                    found.push(format!("{value} in {place}, and the server says {says}"));
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// Not even the part of it that is too short to be looked for. And what it has inside is no
/// secret of its own: the names of a JSON are in any text.
#[tokio::test]
async fn what_a_variable_has_where_a_secret_goes_is_one_secret() {
    for (value, body, told) in [
        (
            "q7&st4rt/3nd",
            "{\"dsn\": \"postgres://app:{{db}}@h/x\"}",
            "X-Alone: it is ***",
        ),
        (
            r#"{"user": "ana1", "scope": "a/b"}"#,
            "{\"session\": {{db}}}",
            "X-Alone: it is the user, with its scope",
        ),
    ] {
        let says = match told.contains("***") {
            true => told.replace("***", value),
            false => told.to_owned(),
        };
        let (server, _) =
            noting(move |_, _| (format!("HTTP/1.1 200 OK\r\n{says}"), String::new())).await;
        let draft = Draft {
            body: Some(Body::Json(text(body))),
            ..to(&server, "/")
        };
        let conversation = Person::with_a_database(value).send(draft).await;
        let came = lines(&conversation.exchanges[0].came);
        assert!(came.contains(&told.to_owned()), "{value}: {came:?}");
    }
}

/// JSONs of one line with a secret, a variable that no string has, and what is no secret after it.
/// The second one of each says whether it is a value.
fn with_no_quotes() -> Vec<(&'static str, bool, String)> {
    let with = |says: &str| {
        format!(
            "{{\"token\": \"{{{{db}}}}\", {says}, \"server\": \"{{{{host}}}}\", \
             \"to\": \"https://{{{{host}}}}/?region={{{{region}}}}\"}}"
        )
    };
    vec![
        ("a number", true, with("\"limit\": {{page}}")),
        ("a list", true, with("\"limit\": [{{pages}}]")),
        ("a text", true, with("\"limit\": {{quoted}}")),
        ("two of them", false, with("\"limit\": -{{page}}{{page}}.5")),
        ("a name", false, with("{{quoted}}: 1")),
        ("several names", false, with("{{fields}}")),
        ("what goes after", false, with("\"a\": \"b\"{{more}}")),
    ]
}

/// `json` in each place that can have one.
fn as_a_json(server: &Server, json: &str) -> Vec<(&'static str, Draft)> {
    let with = |body: Body| Draft {
        body: Some(body),
        ..to(server, "/")
    };
    let part = Part {
        name: "filter".into(),
        value: Some(json.into()),
        file: None,
        content_type: None,
        enabled: true,
        description: None,
    };
    let asks = "mutation { login(token: \"{{db}}\", limit: {{page}}, to: \"{{host}}\") { id } }";
    let asks = in_json(asks);
    let mut places = vec![
        ("a JSON", with(Body::Json(text(json)))),
        ("a text", with(Body::Text(text(json)))),
        (
            "a GraphQL",
            with(Body::Json(text(format!(
                "{{\"query\": \"{asks}\", \"variables\": {json}}}"
            )))),
        ),
        (
            "a form",
            with(Body::Form {
                fields: vec![row("filter", json)],
            }),
        ),
        ("a part", with(Body::Multipart { parts: vec![part] })),
        (
            "a header",
            Draft {
                headers: vec![row("X-Filter", json)],
                ..to(server, "/")
            },
        ),
        ("the query", to(server, &format!("/?filter={json}&b=1"))),
    ];
    // What a variable has goes there as it is: its quotes would end the text that has it.
    let has_quotes = ["{{quoted}}", "{{fields}}", "{{more}}"];
    if !has_quotes.iter().any(|name| json.contains(name)) {
        let inside = in_json(json);
        let another = Body::Json(text(format!("{{\"filter\": \"{inside}\"}}")));
        places.push(("a JSON in another", with(another)));
    }
    places
}

/// A variable that no string of a JSON has, as a number, changes nothing of how the rest is read:
/// what is after a secret is none, and the server that says it again is told.
#[tokio::test]
async fn what_is_beside_a_secret_in_a_json_is_none_whatever_has_no_quotes() {
    const NAMES: &str = "X-Names: the token and the limit of a server, to a region";
    let mut found = Vec::new();
    for value in ["q7-st4rt-of-it", "q7/st4rt+of=it"] {
        let (server, _) = noting(move |_, _| {
            let says = format!("X-Alone: api.b.test and eu-west-1, not {value}");
            (
                format!("HTTP/1.1 200 OK\r\n{says}\r\n{NAMES}"),
                String::new(),
            )
        })
        .await;
        for (what, is_a_value, json) in with_no_quotes() {
            for (place, draft) in as_a_json(&server, &json) {
                let person = Person::with_a_database(value);
                let conversation = person.send(draft).await;
                let came = lines(&conversation.exchanges[0].came);
                let is_told = came[1] == "X-Alone: api.b.test and eu-west-1, not ***"
                    && (came[2] == NAMES || !is_a_value);
                if !is_told {
                    found.push(format!("{what} in {place}, {value}: {came:?}"));
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// Nor does it stop a redirect whose address has it. One that has the secret stops there.
#[tokio::test]
async fn a_redirect_with_what_is_beside_a_secret_in_a_json_is_followed() {
    const VALUE: &str = "q7/st4rt+of=it";
    let (other, _) = noting(ok).await;
    let port = other.port;
    for (says, is_followed) in [("eu-west-1", true), (VALUE, false)] {
        let (server, _) = noting(move |_, _| {
            let to = format!("Location: http://127.0.0.1:{port}/{says}/users");
            (format!("HTTP/1.1 303 See Other\r\n{to}"), String::new())
        })
        .await;
        for (what, _, json) in with_no_quotes() {
            for (place, mut draft) in as_a_json(&server, &json) {
                draft.options.follow_redirects = Some(true);
                let (state, _) = Person::with_a_database(VALUE).ends(draft).await;
                let SendState::Done(answer) = state else {
                    panic!("{what} in {place}: {state:?}");
                };
                let status = if is_followed { 200 } else { 303 };
                assert_eq!(answer.head.status, status, "{what} in {place}, to {says}");
            }
        }
    }
}

/// One that is too short to be looked for is not told where it went. In a path nothing says its
/// name, so none of the path is told.
#[tokio::test]
async fn one_that_is_too_short_to_be_found_is_hidden_where_it_was_written() {
    let (server, got) = noting(ok).await;
    for written in ["{{brief}}", BRIEF] {
        for (place, draft) in used_as_one(&server, written) {
            let person = Person::new();
            let before = person.seen(draft.clone());
            assert!(!before.contains(BRIEF), "{written} in {place}: {before}");
            let conversation = person.send(draft).await;
            let all = all_of(&conversation);
            assert!(!all.contains(BRIEF), "{written} in {place}: {all}");
            let (head, _) = got.lock().unwrap().pop().unwrap();
            let sent = &conversation.exchanges[0].sent;
            assert_eq!(
                whole_lines(&conversation, sent),
                head,
                "{written} in {place}"
            );
        }
    }

    // The usual answer to a path that lacks its last `/`.
    let (server, _) = noting(|head, body| {
        let asked = head[0].split(' ').nth(1).unwrap();
        if asked.ends_with('/') {
            return ok(head, body);
        }
        let again = format!("HTTP/1.1 301 Moved Permanently\r\nLocation: {asked}/");
        (again, String::new())
    })
    .await;
    let draft = Draft {
        method: "GET".into(),
        path: [("token".to_owned(), "{{brief}}".to_owned())].into(),
        options: Options {
            follow_redirects: Some(true),
            ..Options::default()
        },
        ..to(&server, "/a/{token}?b=1")
    };
    let conversation = Person::new().send(draft).await;
    assert_eq!(conversation.exchanges.len(), 2);
    let all = all_of(&conversation);
    assert!(!all.contains(BRIEF), "{all}");
    let sent = lines(&conversation.exchanges[0].sent);
    assert_eq!(sent[0], "GET ***?b=1 HTTP/1.1");
}
