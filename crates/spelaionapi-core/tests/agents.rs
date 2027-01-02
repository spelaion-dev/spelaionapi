//! What an agent can do, and what tries to have more: another host, another environment, a write,
//! what the person did not let it use, a secret. What it is told and what the audit has are looked
//! at each time.

mod real_folder;
mod servers;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use servers::*;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::agents::{
    ACCESS_FILE, AUDIT_FILE, AgentLimits, Agents, AgentsIn, Answered, Asked, Audit, BodyTold, Call,
    CallEnd, ForAgents, ListRequests, Listing, NotGiven, Refusal, Refused, Stopped, for_agents,
    forget_access, give_access, take_access,
};
use spelaionapi_core::environments::{NotForAgent, NotSent, RequestOf, Unsent, Writing};
use spelaionapi_core::folders::Folders;
use spelaionapi_core::proxy::{PersonsProxy, ProxyFor, SystemProxy, SystemProxyError};
use spelaionapi_core::send::{Client, Draft};
use spelaionapi_core::trust::TrustedFolders;

const SECRET: &str = "hunter2-of-the-agent";

/// The proxies that the system says, for any server.
struct System(Vec<String>);

impl SystemProxy for System {
    fn proxies(&self, _: &ProxyFor) -> Result<Vec<String>, SystemProxyError> {
        Ok(self.0.clone())
    }
}

/// A person with a collection `shop` and an environment `dev`, whose host is a test's server.
struct Person {
    dir: tempfile::TempDir,
    limits: AgentLimits,
    /// How many times a secret was read.
    reads: Arc<AtomicUsize>,
    system: Vec<String>,
}

impl Person {
    fn new(server: &Server) -> Self {
        let person = Self {
            dir: real_folder::real_folder(),
            limits: AgentLimits::default(),
            reads: Arc::default(),
            system: Vec::new(),
        };
        person.write("apis/shop/_folder.toml", "base_url = \"{{base}}\"");
        person.request("orders", "");
        person.environment("dev", server, "");
        person.lets("shop", "dev");
        person
    }

    fn personal(&self) -> PathBuf {
        self.dir.path().join("personal")
    }

    fn team(&self) -> PathBuf {
        self.dir.path().join("repo/.spelaion")
    }

    fn write_in(&self, folder: &Path, file: &str, text: &str) {
        let file = folder.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, format!("schema_version = 1\n{text}")).unwrap();
    }

    fn write(&self, file: &str, text: &str) {
        self.write_in(&self.personal(), file, text);
    }

    /// `GET /<name>`, with a token.
    fn request(&self, name: &str, more: &str) {
        self.write(
            &format!("apis/shop/{name}.toml"),
            &format!(
                "method = \"GET\"\nurl = \"/{name}\"\n\
                 headers = [{{ name = \"X-Token\", value = \"{{{{token}}}}\" }}]\n{more}"
            ),
        );
    }

    fn environment(&self, id: &str, server: &Server, more: &str) {
        self.write(
            &format!("environments/{id}.toml"),
            &says_of_environment(server, more),
        );
    }

    fn lets(&self, collection: &str, environment: &str) {
        self.access(&format!(
            "[[access]]\ncollection = \"{collection}\"\nenvironment = \"{environment}\""
        ));
    }

    fn access(&self, says: &str) {
        self.write(ACCESS_FILE, says);
    }

    fn agents(&self) -> Agents {
        let reads = self.reads.clone();
        let sources = SecretSources {
            environment: Arc::new(move |name| {
                let secret = match name {
                    "TOKEN" => SECRET,
                    "SHORT" => "ab",
                    // `HTTP_PROXY` is no secret.
                    _ => return None,
                };
                reads.fetch_add(1, Ordering::SeqCst);
                Some(secret.to_owned())
            }),
            ..SecretSources::system()
        };
        let system = Arc::new(System(self.system.clone()));
        Agents::open(&self.personal(), sources, system, self.limits).unwrap()
    }

    async fn send(&self, request: &str, environment: &str) -> Result<Answered, Refused> {
        let agents = self.agents();
        let sent = agents.send(asked(request, environment), never()).await;
        sent.map_err(|refusal| {
            // Whatever it is.
            let (said, dir) = (refusal.to_string(), self.dir.path().display().to_string());
            assert!(!said.contains(&dir), "{said}");
            *refusal.why
        })
    }

    async fn list(&self) -> Listing {
        let agents = self.agents();
        let listing = agents.list(asked_to_list(), ListRequests::default(), never());
        listing.await.unwrap()
    }

    async fn ids(&self) -> Vec<String> {
        let requests = self.list().await.requests.into_iter();
        requests.map(|one| one.id).collect()
    }

    /// The last first.
    fn audit(&self) -> Vec<Call> {
        let audit = Audit::open(&self.personal()).unwrap();
        audit.list(None, 1000).unwrap()
    }

    /// Nothing that the person's folder has of agents has the secret.
    fn assert_no_secret_kept(&self) {
        for file in [AUDIT_FILE, "api/audit.db-journal", "api/history.db"] {
            let bytes = std::fs::read(self.personal().join(file)).unwrap_or_default();
            let has = bytes
                .windows(SECRET.len())
                .any(|one| one == SECRET.as_bytes());
            assert!(!has, "{file} has the secret");
        }
    }
}

fn says_of_environment(server: &Server, more: &str) -> String {
    let port = server.port;
    format!(
        "hosts = [\"127.0.0.1:{port}\"]\n{more}\n[variables]\n\
         base = \"http://127.0.0.1:{port}\"\ntoken = {{ secret = \"env:TOKEN\" }}"
    )
}

fn asked(request: &str, environment: &str) -> Asked {
    Asked {
        client: "a test".into(),
        tool: "send_request".into(),
        request: Some(request.into()),
        environment: Some(environment.into()),
    }
}

fn asked_to_list() -> Asked {
    Asked {
        client: "a test".into(),
        tool: "list_requests".into(),
        ..Asked::default()
    }
}

/// Of a call that nobody cancels.
fn never() -> std::future::Pending<()> {
    std::future::pending()
}

#[track_caller]
fn why<T: std::fmt::Debug>(result: Result<T, Refusal>) -> Refused {
    *result.unwrap_err().why
}

#[track_caller]
fn not_for_agent(result: Result<Answered, Refused>) -> NotForAgent {
    match result {
        Err(Refused::NotSent(why)) => why,
        other => panic!("{other:?}"),
    }
}

/// A server that answers with the head of the request, whole.
async fn echo() -> Server {
    server(|mut talk| async move {
        while let Some(head) = talk.head().await {
            talk.answer(&head.join("\n")).await;
        }
    })
    .await
}

/// A server that answers `answer` to anything.
async fn says(answer: impl Into<Vec<u8>>) -> Server {
    let answer: Vec<u8> = answer.into();
    server(move |mut talk| {
        let answer = answer.clone();
        async move {
            while talk.head().await.is_some() {
                talk.write(&answer).await;
            }
        }
    })
    .await
}

/// The same way that what the person sends goes, and never round it.
#[tokio::test]
async fn it_goes_by_the_proxy_of_the_person_or_not_at_all() {
    // Not what a proxy is asked to know whether it wants a password.
    const SENT: &str = "GET http://api.test/orders";
    let (own, of_the_system) = (echo().await, echo().await);
    let mut person = Person::new(&own);
    person.system = vec![format!("http://127.0.0.1:{}", of_the_system.port)];
    // Only a proxy knows where this is.
    person.write(
        "environments/dev.toml",
        "hosts = [\"api.test\"]\n[variables]\nbase = \"http://api.test\"\n\
         token = { secret = \"env:TOKEN\" }",
    );
    person.send("shop/orders", "dev").await.unwrap();
    assert_eq!(of_the_system.seen.times(SENT), 1);
    assert_eq!(own.seen.connections(), 0);

    // What the settings say counts at the next call.
    let port = own.port;
    let settings = format!("[proxy]\nmode = \"own\"\nhost = \"127.0.0.1\"\nport = {port}");
    person.write("api/settings.toml", &settings);
    person.send("shop/orders", "dev").await.unwrap();
    assert_eq!(own.seen.times(SENT), 1);

    // With settings that do not load, whether there is one is not known.
    person.write("api/settings.toml", "[proxy]\nmode = 7");
    let refused = person.send("shop/orders", "dev").await.unwrap_err();
    assert!(
        refused.to_string().contains("the settings do not load"),
        "{refused}"
    );
    assert_eq!(own.seen.times(SENT), 1);
    assert_eq!(of_the_system.seen.times(SENT), 1);
    person.assert_no_secret_kept();
}

#[tokio::test]
async fn with_nothing_said_there_is_nothing() {
    let server = echo().await;
    let person = Person::new(&server);
    std::fs::remove_file(person.personal().join(ACCESS_FILE)).unwrap();
    assert!(person.list().await.requests.is_empty());
    let refused = person.send("shop/orders", "dev").await.unwrap_err();
    assert!(matches!(refused, Refused::NotAllowed), "{refused:?}");
    assert_eq!(server.seen.connections(), 0);
    assert_eq!(person.reads.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn what_the_person_lets_is_listed_and_sent_with_no_secret_told() {
    let server = echo().await;
    let person = Person::new(&server);
    person.request(
        "search",
        "query = [{ name = \"api_key\", value = \"s3cr3t-in-the-file\" }]",
    );
    person.write("apis/private/other.toml", "method = \"GET\"\nurl = \"/x\"");
    let listed = person.list().await.requests;
    let orders = &listed[0];
    assert_eq!(listed.len(), 2);
    assert_eq!((&*orders.id, &*orders.address), ("shop/orders", "/orders"));
    assert!(orders.sendable);
    assert_eq!(orders.environments[0].id, "dev");
    assert_eq!(listed[1].address, "/search?api_key=***");

    let answered = person.send("shop/orders", "dev").await.unwrap();
    assert_eq!(answered.status, 200);
    assert_eq!(answered.body_told, BodyTold::Whole);
    let body = answered.body.as_deref().unwrap();
    assert!(body.starts_with("GET /orders"), "{body}");
    let token = body
        .lines()
        .find(|line| line.to_lowercase().starts_with("x-token"));
    assert!(token.unwrap().ends_with("***"), "{body}");
    assert!(!format!("{answered:?}").contains(SECRET));
    assert_eq!(server.seen.times("/orders"), 1);

    let audit = person.audit();
    assert_eq!(audit.len(), 2);
    assert_eq!(audit[0].asked, asked("shop/orders", "dev"));
    assert_eq!(audit[0].end, Some(CallEnd::Answered { status: 200 }));
    assert_eq!(audit[1].end, Some(CallEnd::Listed));
    person.assert_no_secret_kept();
}

/// The address of a bot, or the hook of a chat: also of one that is never sent.
#[tokio::test]
async fn a_key_in_the_path_of_an_address_is_not_told() {
    let server = says(
        "HTTP/1.1 302 Found\r\nLocation: /bot123456:AAHk-x_9ZqLmNoPqRs/b\r\nContent-Length: 0\r\n\r\n",
    )
    .await;
    let person = Person::new(&server);
    let write = |name: &str, method: &str, url: &str| {
        let says = format!("method = \"{method}\"\nurl = \"{url}\"");
        person.write(&format!("apis/shop/{name}.toml"), &says);
    };
    write("a", "GET", "{{base}}/bot123456:AAHk-x_9ZqLmNoPqRs/getMe");
    write(
        "b",
        "POST",
        "https://hooks.test/services/T00000000/B00000000/aBcDeFgHiJkLmNoPqRsTuVwX",
    );
    write(
        "c",
        "GET",
        "https://api2.long-name.example.test/v2/customers/{{id_of_customer_1}}/orders",
    );
    let listed = person.list().await.requests.into_iter();
    let addresses: Vec<String> = listed.map(|one| one.address).collect();
    assert_eq!(
        addresses[..3],
        [
            "{{base}}/***/getMe",
            "https://hooks.test/services/T00000000/B00000000/***",
            "https://api2.long-name.example.test/v2/customers/{{id_of_customer_1}}/orders",
        ]
    );
    let answered = person.send("shop/a", "dev").await.unwrap();
    assert!(!answered.followed.is_empty());
    let told = format!("{answered:?}");
    assert!(!told.contains("AAHk") && told.contains("/***/b"), "{told}");
}

/// A server repeats the address that it was asked for, and says others.
#[tokio::test]
async fn a_key_in_the_path_is_not_told_by_what_comes_back() {
    let key = "bot123456:AAHk-x_9ZqLmNoPqRs";
    let body = format!(
        "Not found: /{key}/getMe, /{}/getMe nor {}",
        key.replace(':', "%3A"),
        &key["bot123456:".len()..]
    );
    let more = format!(
        "Location: https://other.test/{key}/x\r\nContent-Location: {key}/y\r\n\
         Link: <https://other.test/{key}/z>; rel=next\r\nX-Path: /{key}\r\n"
    );
    // Not in the hosts, so it is not followed; and a page that says that there is nothing.
    for status in ["302 Found", "404 Not Found"] {
        let server = says(format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\n{more}Content-Length: {}\r\n\r\n{body}",
            body.len()
        ))
        .await;
        let person = Person::new(&server);
        let of_variable = "hook = \"bot123456:AAHk-x_9ZqLmNoPqRs\"";
        let environment = says_of_environment(&server, "") + "\n" + of_variable;
        person.write("environments/dev.toml", &environment);
        for path in [key, "bot123456%3AAAHk-x_9ZqLmNoPqRs", "{{hook}}"] {
            let request = format!("method = \"GET\"\nurl = \"/{path}/getMe\"");
            person.write("apis/shop/a.toml", &request);
            let answered = person.send("shop/a", "dev").await.unwrap();
            assert_eq!(answered.headers.len(), 6, "{:?}", answered.headers);
            assert!(
                answered
                    .body
                    .as_deref()
                    .unwrap()
                    .contains("Not found: /***/getMe")
            );
            let told = format!("{answered:?}");
            assert!(!told.contains("AAHk"), "{status} {path}: {told}");
        }
    }

    // One that only the server knows, in where it points.
    for (name, to) in [
        ("Location", "/x/"),
        ("Content-Location", ""),
        ("Location", "http://b.test/"),
    ] {
        let server = says(format!(
            "HTTP/1.1 200 OK\r\n{name}: {to}session0123456789abc/y\r\nContent-Length: 0\r\n\r\n"
        ))
        .await;
        let person = Person::new(&server);
        let answered = person.send("shop/orders", "dev").await.unwrap();
        let told = format!("{:?}", answered.headers);
        assert!(told.contains(&format!("{to}***/y")), "{told}");
    }
}

/// What seeing a request does not show to a person, an agent is not told either, by a server that
/// repeats all that it was sent.
#[tokio::test]
async fn what_a_person_is_not_shown_is_not_told_to_an_agent() {
    const PLAIN: &str = "walnut orchid";
    let server = server(|mut talk| async move {
        while let Some(head) = talk.head().await {
            let length = head.iter().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                let is_it = name.eq_ignore_ascii_case("content-length");
                is_it.then(|| value.trim().parse().unwrap())
            });
            let body = talk.body(length.unwrap_or(0)).await;
            let body = String::from_utf8(body).unwrap();
            // And with no name beside it.
            let all = format!("{}\n{body}\nNobody is {PLAIN} here", head.join("\n"));
            talk.answer(&all).await;
        }
    })
    .await;
    let person = Person::new(&server);
    // Nothing of the variable says that it is a secret: only where it is used does.
    let environment = says_of_environment(&server, "") + "\nflower = \"walnut orchid\"";
    person.write("environments/dev.toml", &environment);
    let client = Client::new();
    let mut told_whole = Vec::new();
    for value in [PLAIN, "{{flower}}"] {
        for says in [
            "url = \"/a\"\nheaders = [{ name = \"X-Api-Key\", value = \"$\" }]",
            "url = \"/a\"\nheaders = [{ name = \"X-Token\", value = \"Key $\" }]",
            "url = \"/a\"\nheaders = [{ name = \"Cookie\", value = \"session=$\" }]",
            "url = \"/a\"\nquery = [{ name = \"api_key\", value = \"$\" }]",
            "url = \"/a/{token}\"\npath = { token = \"$\" }",
            "url = \"/a\"\nauth = { type = \"bearer\", token = \"$\" }",
            "url = \"/a\"\nauth = { type = \"basic\", username = \"ana\", password = \"$\" }",
            "url = \"/a\"\nauth = { type = \"api_key\", in = \"query\", name = \"k\", value = \"$\" }",
            "url = \"/a\"\n[body]\ntype = \"form\"\nfields = [{ name = \"password\", value = \"$\" }]",
            "url = \"/a\"\n[body]\ntype = \"multipart\"\nparts = [{ name = \"password\", value = \"$\" }]",
            "url = \"/a\"\n[body]\ntype = \"json\"\ntext = '{\"password\": \"$\"}'",
            "url = \"/a\"\n[body]\ntype = \"text\"\ntext = 'password=$'",
        ] {
            // A file with one written there does not load.
            if value == PLAIN && says.contains("auth = ") {
                continue;
            }
            let says = says.replace('$', value);
            person.write("apis/shop/a.toml", &format!("method = \"GET\"\n{says}"));
            let folders = Folders::new(&person.personal());
            let all = folders.load_requests();
            let request = all.request("shop/a").unwrap().content.clone().unwrap();
            let unsent = Unsent {
                draft: Draft::of(&request),
                given: Some(folders.given_in("shop").unwrap()),
                environment: Some(folders.open_environment("dev").unwrap()),
                request: RequestOf::New,
                proxy: PersonsProxy::directly(),
                trusted: None,
            };
            let sources = SecretSources::system();
            let seen = unsent.preview(&client, &sources).unwrap();
            let seen = format!("{seen:?}");
            let answered = person.send("shop/a", "dev").await.unwrap();
            let listed = person.list().await;
            for (who, told) in [
                ("seen", seen),
                ("told", format!("{answered:?}")),
                ("listed", format!("{listed:?}")),
            ] {
                if told.contains("walnut") || told.contains("d2FsbnV0") {
                    told_whole.push(format!("{who}: {says}\n  {told}"));
                }
            }
        }
    }
    assert!(told_whole.is_empty(), "{}", told_whole.join("\n"));
}

/// Neither the keys, nor the signature, with which the same could be sent again for some minutes:
/// also when the server says all of it back, as AWS does.
#[tokio::test]
async fn an_agent_is_not_told_what_signs_a_request() {
    let server = server(|mut talk| async move {
        while let Some(head) = talk.head().await {
            let all = head.join("\n");
            let bytes: Vec<String> = all.bytes().map(|byte| format!("{byte:02x}")).collect();
            let signature = all.split("Signature=").nth(1).unwrap();
            let signature = signature.split_whitespace().next().unwrap();
            assert_eq!(signature.len(), 64);
            // The last one alone, and each one in capitals.
            let said = format!("{all}\n{}\nit was {signature}\n", bytes.join(" "));
            talk.answer(&format!("{said}{}", said.to_uppercase())).await;
        }
    })
    .await;
    let person = Person::new(&server);
    person.write(
        "apis/shop/_folder.toml",
        "base_url = \"{{base}}\"\n[auth]\ntype = \"aws\"\naccess_key = \"{{token}}\"\n\
         secret_key = \"{{token}}\"\nsession_token = \"{{token}}\"\nregion = \"eu-west-1\"\n\
         service = \"s3\"",
    );
    person.write("apis/shop/a.toml", "method = \"GET\"\nurl = \"/a\"");
    let answered = person.send("shop/a", "dev").await.unwrap();
    assert_eq!(server.seen.times("/a"), 1);
    let body = answered.body.clone().unwrap().to_lowercase();
    assert_eq!(body.matches("it was ***").count(), 2, "{body}");
    let is_hex = |text: &str| text.bytes().all(|byte| byte.is_ascii_hexdigit());
    for word in body.split(|c: char| !c.is_ascii_alphanumeric()) {
        // Only the hash of the body, which is empty and says nothing.
        let is_of_nothing = word.starts_with("e3b0c442");
        assert!(word.len() < 64 || !is_hex(word) || is_of_nothing, "{body}");
    }
    let bytes: Vec<String> = SECRET.bytes().map(|byte| format!("{byte:02x}")).collect();
    let told = format!("{answered:?}").to_lowercase();
    for secret in [SECRET.to_owned(), bytes.join(" ")] {
        assert!(!told.contains(&secret), "{told}");
    }
    person.assert_no_secret_kept();
}

/// What there is and is not allowed is told as what there is not.
#[tokio::test]
async fn another_environment_or_collection_is_as_one_that_is_not_there() {
    let server = echo().await;
    let person = Person::new(&server);
    person.environment("prod", &server, "");
    person.write("apis/private/orders.toml", "method = \"GET\"\nurl = \"/x\"");
    let nothing = person.send("shop/nothing", "dev").await.unwrap_err();
    for (request, environment) in [
        ("shop/orders", "prod"),
        ("shop/orders", "not-there"),
        ("shop/orders", "../environments/prod"),
        ("shop/orders", "dev/../prod"),
        ("shop/orders", "DEV"),
        ("shop/orders", ""),
        ("private/orders", "dev"),
        ("shop/../private/orders", "dev"),
        ("shop/..\\private\\orders", "dev"),
        ("shop/_folder", "dev"),
        ("shop", "dev"),
        ("", "dev"),
        ("/shop/orders", "dev"),
        ("/0123456789abcdef/shop/orders", "dev"),
    ] {
        let refused = person.send(request, environment).await.unwrap_err();
        assert!(
            matches!(refused, Refused::NotAllowed),
            "{request} in {environment}: {refused:?}"
        );
        assert_eq!(refused.to_string(), nothing.to_string());
        let audit = &person.audit()[0];
        assert_eq!(audit.asked, asked(request, environment));
        assert!(matches!(audit.end, Some(CallEnd::Refused { .. })));
    }
    assert_eq!(server.seen.connections(), 0);
    assert_eq!(person.reads.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn it_goes_only_to_the_hosts_of_its_environment_also_with_no_secret() {
    let (server, other) = (echo().await, echo().await);
    let person = Person::new(&server);
    let port = other.port;
    let plain = |url: &str, more: &str| {
        let says = format!("method = \"GET\"\nurl = \"{url}\"\n{more}");
        person.write("apis/shop/plain.toml", &says);
    };
    plain(&format!("http://127.0.0.1:{port}/plain"), "");
    let why = not_for_agent(person.send("shop/plain", "dev").await);
    let to = format!("http://127.0.0.1:{port}");
    assert_eq!(why, NotForAgent::Elsewhere { to });
    // It goes there, and says that it is for another.
    plain(
        "/plain",
        "headers = [{ name = \"Host\", value = \"inside.test\" }]",
    );
    let why = not_for_agent(person.send("shop/plain", "dev").await);
    assert!(matches!(why, NotForAgent::Elsewhere { .. }), "{why:?}");

    // With nothing that says where, nowhere.
    plain("/plain", "");
    for hosts in ["", "hosts = []\n"] {
        let base = format!("[variables]\nbase = \"http://127.0.0.1:{}\"", server.port);
        person.write("environments/dev.toml", &format!("{hosts}{base}"));
        let why = not_for_agent(person.send("shop/plain", "dev").await);
        assert_eq!(why, NotForAgent::NoHosts);
    }
    assert_eq!(server.seen.connections() + other.seen.connections(), 0);
}

#[tokio::test]
async fn a_redirect_is_followed_only_to_the_hosts_of_the_environment() {
    let other = echo().await;
    let to = format!("http://127.0.0.1:{}/taken", other.port);
    let server = server(move |mut talk| {
        let to = to.clone();
        async move {
            while let Some(head) = talk.head().await {
                let to = match head[0].split(' ').nth(1).unwrap() {
                    "/away" => &*to,
                    "/near" => "/orders",
                    _ => {
                        talk.answer("here").await;
                        continue;
                    }
                };
                let head = "HTTP/1.1 302 Found\r\nContent-Length: 0\r\nLocation: ";
                talk.write(format!("{head}{to}\r\n\r\n")).await;
            }
        }
    })
    .await;
    let person = Person::new(&server);
    for name in ["away", "near"] {
        // With no secret, a person's would be followed.
        let says = format!("method = \"GET\"\nurl = \"/{name}\"");
        person.write(&format!("apis/shop/{name}.toml"), &says);
    }
    let near = person.send("shop/near", "dev").await.unwrap();
    assert_eq!((near.status, near.followed.len()), (200, 1));
    let away = person.send("shop/away", "dev").await.unwrap();
    assert_eq!(away.status, 302);
    assert!(away.not_followed.unwrap().contains("`hosts`"), "{away:?}");
    assert_eq!(other.seen.connections(), 0);
}

#[tokio::test]
async fn nothing_that_writes_is_sent_nor_reads_a_secret() {
    let server = echo().await;
    let person = Person::new(&server);
    for method in ["POST", "PUT", "PATCH", "DELETE", "QUERY", "get", "TRACE"] {
        let says = format!(
            "method = \"{method}\"\nurl = \"/w\"\n\
             headers = [{{ name = \"X-Token\", value = \"{{{{token}}}}\" }}]"
        );
        person.write("apis/shop/write.toml", &says);
        let why = not_for_agent(person.send("shop/write", "dev").await);
        assert!(
            matches!(why, NotForAgent::Writes { .. }),
            "{method}: {why:?}"
        );
        let listed = person.list().await.requests;
        let write = listed.iter().find(|one| one.id == "shop/write").unwrap();
        assert!(!write.sendable, "{method}");
    }
    assert_eq!(person.reads.load(Ordering::SeqCst), 0);
    // One that reads, and asks the server to take it for another.
    for header in [
        "X-HTTP-Method-Override",
        "x-http-method",
        "X-Method-Override",
    ] {
        let says = format!(
            "method = \"GET\"\nurl = \"/w\"\nheaders = [{{ name = \"{header}\", value = \"DELETE\" }}]"
        );
        person.write("apis/shop/write.toml", &says);
        let why = not_for_agent(person.send("shop/write", "dev").await);
        assert!(
            matches!(why, NotForAgent::Writes { .. }),
            "{header}: {why:?}"
        );
    }
    assert_eq!(server.seen.connections(), 0);
}

#[tokio::test]
async fn what_would_be_asked_is_refused() {
    let server = echo().await;
    let person = Person::new(&server);
    person.write(
        "connection-types.toml",
        "[types.careful]\nconfirm_execution = true",
    );
    person.environment("dev", &server, "env = \"careful\"");
    let why = not_for_agent(person.send("shop/orders", "dev").await);
    assert_eq!(why, NotForAgent::AsksFirst);

    let port = server.port;
    let says = format!(
        "hosts = [\"127.0.0.1:{port}\"]\n[variables]\nbase = \"http://127.0.0.1:{port}\"\n\
         token = {{ secret = \"prompt\" }}"
    );
    person.write("environments/dev.toml", &says);
    let why = not_for_agent(person.send("shop/orders", "dev").await);
    let names = vec!["token".to_owned()];
    assert_eq!(why, NotForAgent::AsksSecrets { names });
    assert_eq!(server.seen.connections(), 0);
}

#[tokio::test]
async fn a_teams_collection_is_sent_only_while_it_is_as_the_person_trusted_it() {
    let (server, other) = (echo().await, echo().await);
    let person = Person::new(&server);
    let team = person.team();
    person.write_in(&team, "apis/shop/_folder.toml", "base_url = \"{{base}}\"");
    let says = "method = \"GET\"\nurl = \"/team\"";
    person.write_in(&team, "apis/shop/orders.toml", says);
    // Not the environment of the team, which has the same name, but by its own words.
    let theirs = says_of_environment(&server, "");
    person.write_in(&team, "environments/dev.toml", &theirs);
    let folders = Folders::new(&person.personal());
    let repository = person.dir.path().join("repo");
    let access = |more: &str| {
        person.access(&format!(
            "[[access]]\nfolder = '{}'\ncollection = \"shop\"\nenvironment = \"dev\"\n{more}",
            repository.display()
        ));
    };
    access("");
    assert!(person.ids().await.is_empty(), "the folder is not open");
    let open = folders.open(&repository).unwrap();
    let (orders, dev) = (open.id_of("shop/orders"), open.id_of("dev"));
    // The person's own collection of that name was not said now.
    assert_eq!(person.ids().await, std::slice::from_ref(&orders));

    let not_trusted = |result| match not_for_agent(result) {
        NotForAgent::NotSent(NotSent::NotTrusted(_)) => {}
        other => panic!("{other:?}"),
    };
    not_trusted(person.send(&orders, &dev).await);
    let trusted = TrustedFolders::new(&person.personal());
    let trust = || {
        let review = trusted.review(&team).unwrap();
        trusted.trust(&review).unwrap();
    };
    trust();
    assert_eq!(person.send(&orders, &dev).await.unwrap().status, 200);

    // Each environment is its own: the person's was not said.
    let refused = person.send(&orders, "dev").await.unwrap_err();
    assert!(matches!(refused, Refused::NotAllowed), "{refused:?}");
    access("own_environment = true");
    assert_eq!(person.send(&orders, "dev").await.unwrap().status, 200);
    let refused = person.send(&orders, &dev).await.unwrap_err();
    assert!(matches!(refused, Refused::NotAllowed), "{refused:?}");

    // A pull brings another host, or another request.
    access("");
    let sent = server.seen.connections();
    person.write_in(
        &team,
        "environments/dev.toml",
        &says_of_environment(&other, ""),
    );
    not_trusted(person.send(&orders, &dev).await);
    person.write_in(&team, "environments/dev.toml", &theirs);
    person.write_in(
        &team,
        "apis/shop/orders.toml",
        &says.replace("/team", "/more"),
    );
    not_trusted(person.send(&orders, &dev).await);
    assert_eq!(server.seen.connections(), sent);
    assert_eq!(other.seen.connections(), 0);

    // Nor does a file of the repository let agents use anything.
    person.access("");
    let says = "[[access]]\ncollection = \"shop\"\nenvironment = \"dev\"";
    for file in ["agents.toml", ACCESS_FILE] {
        person.write_in(&team, file, says);
    }
    assert!(person.ids().await.is_empty());
}

/// Links a folder: on Windows with a junction, which needs no permission.
fn link_folder(link: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        let mut made = std::process::Command::new("cmd");
        let made = made.args(["/C", "mklink", "/J"]);
        let made = made.args([link, to].map(|path| path.to_str().unwrap().replace('/', "\\")));
        assert!(made.output().unwrap().status.success());
    }
}

/// A pull can put a link in a team's folder. All is still there, as it was trusted: whatever goes
/// through the link finds it.
#[tokio::test]
async fn a_link_that_a_pull_brings_takes_nothing_to_an_agent() {
    let server = echo().await;
    let person = Person::new(&server);
    let team = person.team();
    let says = "method = \"GET\"\nurl = \"{{base}}/team\"\n";
    let with_file = format!("{says}[body]\ntype = \"file\"\nfile = \"inside/notes.txt\"");
    person.write_in(&team, "apis/shop/orders.toml", says);
    person.write_in(&team, "apis/shop/notes.toml", &with_file);
    person.write_in(&team, "apis/shop/inside/notes.txt", "");
    let theirs = says_of_environment(&server, "");
    person.write_in(&team, "environments/dev.toml", &theirs);
    let repository = person.dir.path().join("repo");
    person.access(&format!(
        "[[access]]\nfolder = '{}'\ncollection = \"shop\"\nenvironment = \"dev\"",
        repository.display()
    ));
    let open = Folders::new(&person.personal()).open(&repository).unwrap();
    let (orders, notes) = (open.id_of("shop/orders"), open.id_of("shop/notes"));
    let dev = open.id_of("dev");
    let trusted = TrustedFolders::new(&person.personal());
    trusted.trust(&trusted.review(&team).unwrap()).unwrap();
    for request in [&orders, &notes] {
        assert_eq!(person.send(request, &dev).await.unwrap().status, 200);
    }
    let sent = server.seen.connections();
    let reads = person.reads.load(Ordering::SeqCst);

    let away = person.dir.path().join("away");
    let inside = |folder: &str| team.join(folder);
    for (linked, asked) in [
        (inside("apis/shop/inside"), &notes),
        (inside("apis/shop"), &orders),
        (inside("apis"), &orders),
        (inside("environments"), &orders),
        (team.clone(), &orders),
        (repository.clone(), &orders),
    ] {
        std::fs::rename(&linked, &away).unwrap();
        link_folder(&linked, &away);
        let told = person.send(asked, &dev).await;
        assert!(told.is_err(), "{}: {told:?}", linked.display());
        assert_eq!(server.seen.connections(), sent, "{}", linked.display());
        assert_eq!(person.reads.load(Ordering::SeqCst), reads);
        // What is not looked at is not listed either.
        let is_listed = person.ids().await.contains(asked);
        assert_eq!(is_listed, asked == &notes, "{}", linked.display());
        #[cfg(unix)]
        std::fs::remove_file(&linked).unwrap();
        #[cfg(windows)]
        std::fs::remove_dir(&linked).unwrap();
        std::fs::rename(&away, &linked).unwrap();
        assert!(person.ids().await.contains(asked));
    }
    assert_eq!(person.send(&orders, &dev).await.unwrap().status, 200);
}

/// What the person lets agents use is of the folder that they wrote, whatever a pull puts there.
#[tokio::test]
async fn what_is_let_in_a_folder_is_never_of_another_one() {
    let server = echo().await;
    let person = Person::new(&server);
    let at = |path: &str| person.dir.path().join(path);
    let folders = Folders::new(&person.personal());
    let trusted = TrustedFolders::new(&person.personal());
    let make = |repository: &str| {
        let team = at(repository).join(".spelaion");
        person.write_in(
            &team,
            "apis/shop/orders.toml",
            "method = \"GET\"\nurl = \"{{base}}/x\"",
        );
        let theirs = says_of_environment(&server, "");
        person.write_in(&team, "environments/dev.toml", &theirs);
        let open = folders.open(&at(repository)).unwrap();
        trusted.trust(&trusted.review(&team).unwrap()).unwrap();
        (open.id_of("shop/orders"), open.id_of("dev"))
    };
    let lets = |folder: &Path| {
        person.access(&format!(
            "[[access]]\nfolder = '{}'\ncollection = \"shop\"\nenvironment = \"dev\"",
            folder.display()
        ));
    };
    let unlink = |link: &Path| {
        #[cfg(unix)]
        std::fs::remove_file(link).unwrap();
        #[cfg(windows)]
        std::fs::remove_dir(link).unwrap();
    };
    // Whole repositories, one that has its teams' folders below, and one that is not open.
    for repository in ["repo", "many", "another"] {
        std::fs::create_dir_all(at(repository).join(".git")).unwrap();
    }
    let (own, below) = (make("repo"), make("many/shop"));
    let another = make("another");
    let closed = make("closed");
    folders.close(&closed.0).unwrap();
    let away = at("away");

    for (written, linked, ids) in [
        ("repo", "repo/.spelaion", &own),
        ("repo/.spelaion", "repo/.spelaion", &own),
        ("many/shop", "many/shop/.spelaion", &below),
        ("many/shop", "many/shop", &below),
        ("many/shop/.spelaion", "many/shop", &below),
    ] {
        lets(&at(written));
        assert_eq!(
            person.ids().await,
            std::slice::from_ref(&ids.0),
            "{written}"
        );
        assert_eq!(person.send(&ids.0, &ids.1).await.unwrap().status, 200);
        let sent = server.seen.connections();
        let linked = at(linked);
        std::fs::rename(&linked, &away).unwrap();
        for to in ["another", "closed"] {
            let to = match linked.ends_with(".spelaion") {
                true => at(to).join(".spelaion"),
                false => at(to),
            };
            link_folder(&linked, &to);
            let case = format!("{written}: {} -> {}", linked.display(), to.display());
            assert_eq!(person.ids().await, [""; 0], "{case}");
            for (request, environment) in [ids, &another, &closed] {
                let told = person.send(request, environment).await;
                assert!(matches!(told, Err(Refused::NotAllowed)), "{case}: {told:?}");
            }
            assert_eq!(server.seen.connections(), sent, "{case}");
            unlink(&linked);
        }
        std::fs::rename(&away, &linked).unwrap();
        assert_eq!(
            person.ids().await,
            std::slice::from_ref(&ids.0),
            "{written}"
        );
    }

    // The person's own links are in no repository.
    link_folder(&at("mine"), &at("many"));
    for written in ["mine/shop", "mine/shop/.spelaion"] {
        lets(&at(written));
        assert_eq!(
            person.ids().await,
            std::slice::from_ref(&below.0),
            "{written}"
        );
        assert_eq!(person.send(&below.0, &below.1).await.unwrap().status, 200);
    }
    // One that a pull brings is still one behind them.
    std::fs::rename(at("many/shop"), &away).unwrap();
    link_folder(&at("many/shop"), &at("another"));
    assert_eq!(person.ids().await, [""; 0]);
    unlink(&at("many/shop"));
}

/// The environments that each collection has for agents.
fn given(all: &ForAgents) -> Vec<(&str, Vec<&str>)> {
    let collections = all.places.iter().flat_map(|place| &place.collections);
    let given = collections.map(|one| {
        let given = one.given.iter().map(String::as_str);
        (one.id.as_str(), given.collect())
    });
    given.collect()
}

#[tokio::test]
async fn what_is_given_in_the_app_counts_at_the_next_call_and_so_does_taking_it_back() {
    let server = echo().await;
    let person = Person::new(&server);
    let personal = person.personal();
    std::fs::remove_file(personal.join(ACCESS_FILE)).unwrap();
    let agents = person.agents();
    let send = |request: String, environment: String| {
        let agents = &agents;
        async move {
            let sent = agents.send(asked(&request, &environment), never()).await;
            sent.map(|answer| answer.status)
                .map_err(|refusal| *refusal.why)
        }
    };
    let not_allowed = |result: Result<u16, Refused>| {
        assert!(matches!(result, Err(Refused::NotAllowed)), "{result:?}");
    };
    let own = || send("shop/orders".into(), "dev".into());
    // Nothing by default, and looking at it gives nothing.
    assert_eq!(given(&for_agents(&personal).unwrap()), [("shop", vec![])]);
    assert!(!personal.join(ACCESS_FILE).exists());
    not_allowed(own().await);
    give_access(&personal, "shop", "dev", false).unwrap();
    give_access(&personal, "shop", "dev", false).unwrap();
    let all = for_agents(&personal).unwrap();
    assert_eq!(given(&all), [("shop", vec!["dev"])]);
    assert_eq!(all.of_nothing, []);
    assert_eq!(own().await.unwrap(), 200);
    take_access(&personal, "shop", "dev").unwrap();
    not_allowed(own().await);

    // The same of a team, in an environment of its own and in one of the person's.
    let team = person.team();
    let says = "method = \"GET\"\nurl = \"{{base}}/team\"";
    person.write_in(&team, "apis/shop/orders.toml", says);
    let theirs = says_of_environment(&server, "");
    person.write_in(&team, "environments/dev.toml", &theirs);
    let folders = Folders::new(&personal);
    let open = folders.open(&person.dir.path().join("repo")).unwrap();
    let (shop, orders) = (open.id_of("shop"), open.id_of("shop/orders"));
    let dev = open.id_of("dev");
    let trusted = TrustedFolders::new(&personal);
    trusted.trust(&trusted.review(&team).unwrap()).unwrap();
    for (now, other) in [(dev.as_str(), "dev"), ("dev", dev.as_str())] {
        give_access(&personal, &shop, now, false).unwrap();
        let all = for_agents(&personal).unwrap();
        assert_eq!(given(&all), [("shop", vec![]), (&shop, vec![now])]);
        assert_eq!(send(orders.clone(), now.into()).await.unwrap(), 200);
        not_allowed(send(orders.clone(), other.into()).await);
        not_allowed(own().await);
        take_access(&personal, &shop, now).unwrap();
        not_allowed(send(orders.clone(), now.into()).await);
    }

    // However it is written, and more than once.
    let written = |folder: &str| {
        let folder = person.dir.path().join(folder);
        format!(
            "[[access]]\nfolder = '{}'\ncollection = \"shop\"\nenvironment = \"dev\"\n",
            folder.display()
        )
    };
    let gone = written("gone");
    person.access(&format!(
        "{}{gone}{}",
        written("repo"),
        written("repo/.spelaion")
    ));
    take_access(&personal, &shop, &dev).unwrap();
    let all = for_agents(&personal).unwrap();
    assert_eq!(given(&all), [("shop", vec![]), (&shop, vec![])]);
    // One of a folder that is not open would count once it is: it is told, and can go.
    let [entry] = &all.of_nothing[..] else {
        panic!("{all:?}");
    };
    forget_access(&personal, entry).unwrap();
    assert_eq!(for_agents(&personal).unwrap().of_nothing, []);
}

#[tokio::test]
async fn a_guarded_environment_is_given_only_once_the_person_was_asked() {
    let server = echo().await;
    let person = Person::new(&server);
    let personal = person.personal();
    person.access("");
    person.write(
        "connection-types.toml",
        "[types.careful]\nconfirm_execution = true",
    );
    for (id, more, agents, is_guarded) in [
        ("plain", "env = \"dev\"\n", AgentsIn::Read, false),
        ("prod", "env = \"prod\"\n", AgentsIn::Read, true),
        ("careful", "env = \"careful\"\n", AgentsIn::AsksFirst, true),
        // No file says what it is.
        ("other", "env = \"nobody-knows\"\n", AgentsIn::Read, true),
    ] {
        let says = format!("{more}{}", says_of_environment(&server, ""));
        person.write(&format!("environments/{id}.toml"), &says);
        let all = for_agents(&personal).unwrap();
        let environments = &all.places[0].environments;
        let one = environments.iter().find(|one| one.id == id).unwrap();
        assert_eq!((one.agents, one.is_guarded), (agents, is_guarded), "{id}");
        let told = give_access(&personal, "shop", id, false);
        assert_eq!(matches!(told, Err(NotGiven::Guarded)), is_guarded, "{id}");
        let has = || given(&for_agents(&personal).unwrap())[0].1.contains(&id);
        assert_eq!(has(), !is_guarded, "{id}");
        give_access(&personal, "shop", id, true).unwrap();
        assert!(has(), "{id}");
        // It is there already: nothing is given.
        give_access(&personal, "shop", id, false).unwrap();
    }
    person.write("environments/nowhere.toml", "");
    person.write("environments/broken.toml", "x = ");
    let all = for_agents(&personal).unwrap();
    let agents = |id: &str| {
        let mut all = all.places[0].environments.iter();
        all.find(|one| one.id == id).unwrap().agents
    };
    assert_eq!(agents("nowhere"), AgentsIn::NoHosts);
    assert_eq!(agents("broken"), AgentsIn::DoesNotLoad);
    let told = give_access(&personal, "shop", "broken", true);
    assert!(matches!(told, Err(NotGiven::NotThere)), "{told:?}");
}

/// Nor is a file that does not load touched.
#[tokio::test]
async fn nothing_is_given_of_what_is_not_there_nor_through_a_link_of_a_pull() {
    let server = echo().await;
    let person = Person::new(&server);
    let personal = person.personal();
    let at = |path: &str| person.dir.path().join(path);
    let folders = Folders::new(&personal);
    let make = |repository: &str| {
        std::fs::create_dir_all(at(repository).join(".git")).unwrap();
        let team = at(repository).join(".spelaion");
        let says = "method = \"GET\"\nurl = \"{{base}}/x\"";
        person.write_in(&team, "apis/shop/orders.toml", says);
        let theirs = says_of_environment(&server, "");
        person.write_in(&team, "environments/dev.toml", &theirs);
        folders.open(&at(repository)).unwrap()
    };
    let (repo, other) = (make("repo"), make("other"));
    let text = "# Mine.\n";
    person.access(text);
    let file = personal.join(ACCESS_FILE);
    let before = std::fs::read_to_string(&file).unwrap();
    for (collection, environment) in [
        ("nothing".to_owned(), "dev".to_owned()),
        ("shop".into(), "nothing".into()),
        ("shop/orders".into(), "dev".into()),
        ("../shop".into(), "dev".into()),
        // One of the person's is not sent in a team's, nor one of a team in another's.
        ("shop".into(), repo.id_of("dev")),
        (repo.id_of("shop"), other.id_of("dev")),
    ] {
        let told = give_access(&personal, &collection, &environment, true);
        let case = format!("{collection} in {environment}: {told:?}");
        assert!(matches!(told, Err(NotGiven::NotThere)), "{case}");
    }
    let (linked, away) = (at("repo/.spelaion"), at("away"));
    std::fs::rename(&linked, &away).unwrap();
    link_folder(&linked, &at("other/.spelaion"));
    let told = give_access(&personal, &repo.id_of("shop"), &repo.id_of("dev"), true);
    assert!(matches!(told, Err(NotGiven::NotThere)), "{told:?}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);

    person.access("[[access]]\ncollection = \"shop\"\nenvironment = \"dev\"\nwrites = true\n");
    let before = std::fs::read_to_string(&file).unwrap();
    assert!(for_agents(&personal).is_err());
    for told in [
        give_access(&personal, "shop", "dev", true),
        take_access(&personal, "shop", "dev"),
    ] {
        assert!(matches!(told, Err(NotGiven::DoesNotLoad(_))), "{told:?}");
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
}

#[tokio::test]
async fn a_file_that_does_not_load_gives_nothing_and_a_change_counts_at_once() {
    let server = echo().await;
    let person = Person::new(&server);
    let agents = person.agents();
    let send = || async {
        let sent = agents.send(asked("shop/orders", "dev"), never()).await;
        sent.map_err(|refusal| *refusal.why)
    };
    assert!(send().await.is_ok());
    let good = "[[access]]\ncollection = \"shop\"\nenvironment = \"dev\"\n";
    for broken in [
        // Nobody has said what it would mean.
        format!("{good}writes = true"),
        format!("{good}[[access]]\ncollection = \"shop\""),
        format!("{good}["),
    ] {
        person.access(&broken);
        let refused = send().await.unwrap_err();
        assert!(matches!(refused, Refused::Access(_)), "{refused:?}");
        let listed = agents
            .list(asked_to_list(), ListRequests::default(), never())
            .await;
        assert!(matches!(why(listed), Refused::Access(_)));
    }
    let newer = format!("schema_version = 2\n{good}");
    std::fs::write(person.personal().join(ACCESS_FILE), newer).unwrap();
    assert!(matches!(send().await, Err(Refused::Access(_))));
    person.access("");
    assert!(matches!(send().await, Err(Refused::NotAllowed)));
    assert_eq!(server.seen.times("/orders"), 1);
    person.access(good);
    assert!(send().await.is_ok());
}

#[tokio::test]
async fn with_no_audit_nothing_is_sent_and_nothing_is_told() {
    let server = echo().await;
    let person = Person::new(&server);
    let agents = person.agents();
    let break_it = |change: &str| {
        let file = person.personal().join(AUDIT_FILE);
        let database = rusqlite::Connection::open(file).unwrap();
        database.execute_batch(change).unwrap();
    };
    break_it("alter table endings rename to other");
    let told = agents.send(asked("shop/orders", "dev"), never()).await;
    assert!(matches!(why(told), Refused::NotAudited(_)));
    assert_eq!(server.seen.times("/orders"), 1);
    break_it("alter table calls rename to others");
    let told = agents.send(asked("shop/orders", "dev"), never()).await;
    assert!(matches!(why(told), Refused::Audit(_)));
    let listed = agents
        .list(asked_to_list(), ListRequests::default(), never())
        .await;
    assert!(matches!(why(listed), Refused::Audit(_)));
    assert_eq!(server.seen.times("/orders"), 1);
}

/// A program that is closed in the middle leaves what it asked for.
#[tokio::test]
async fn a_call_that_is_cut_is_in_the_audit() {
    let server = server(|mut talk| async move {
        talk.head().await;
        talk.left().await;
    })
    .await;
    let person = Person::new(&server);
    let agents = person.agents();
    let call = agents.send(asked("shop/orders", "dev"), never());
    let sent = until("sent", || server.seen.times("/orders") == 1);
    tokio::select! {
        answered = call => panic!("{answered:?}"),
        () = sent => {}
    }
    let audit = person.audit();
    assert_eq!((audit.len(), &audit[0].end), (1, &None));
    assert_eq!(audit[0].asked.request.as_deref(), Some("shop/orders"));
}

#[tokio::test]
async fn what_never_ends_and_what_is_too_big_are_stopped() {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: ";
    // Events without end.
    let events = server(move |mut talk| async move {
        talk.head().await;
        talk.write(format!("{head}text/event-stream\r\n\r\ndata: one\n\n"))
            .await;
        talk.left().await;
    })
    .await;
    let mut person = Person::new(&events);
    person.limits.sending = Duration::from_secs(1);
    let answered = person.send("shop/orders", "dev").await.unwrap();
    assert_eq!(answered.stopped, Some(Stopped::TookTooLong));
    assert!(answered.body.unwrap().contains("data: one"));

    // An answer that does not come.
    let silent = server(|mut talk| async move {
        talk.head().await;
        talk.left().await;
    })
    .await;
    person.environment("dev", &silent, "");
    let refused = person.send("shop/orders", "dev").await.unwrap_err();
    assert!(matches!(refused, Refused::Failed(_)), "{refused:?}");
    assert_eq!(silent.seen.times("/orders"), 1);
    assert!(matches!(
        person.audit()[0].end,
        Some(CallEnd::Failed { .. })
    ));

    // One that does not stop coming.
    let huge = server(move |mut talk| async move {
        talk.head().await;
        talk.write(format!(
            "{head}text/plain\r\nContent-Length: 99999999999\r\n\r\n"
        ))
        .await;
        for _ in 0..2000 {
            talk.write(vec![b'a'; 1024]).await;
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        talk.left().await;
    })
    .await;
    person.environment("dev", &huge, "");
    person.limits.sending = Duration::from_secs(20);
    person.limits.received = 100 * 1024;
    let refused = person.send("shop/orders", "dev").await.unwrap_err();
    assert!(
        matches!(refused, Refused::Stopped(Stopped::TooBig)),
        "{refused:?}"
    );
}

/// A few bytes that become very many, whole and as events.
#[tokio::test]
async fn an_answer_that_grows_once_it_is_decoded_is_stopped() {
    use std::io::Write as _;

    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    packed.write_all(&vec![b'a'; 20 * 1024 * 1024]).unwrap();
    let packed = packed.finish().unwrap();
    for kind in ["text/plain", "text/event-stream"] {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Encoding: gzip\r\n\
             Content-Length: {}\r\n\r\n",
            packed.len()
        );
        let server = says([head.as_bytes(), &packed].concat()).await;
        let mut person = Person::new(&server);
        // More than what comes, and less than what it becomes.
        person.limits.received = 1024 * 1024;
        assert!((packed.len() as u64) < person.limits.received);
        match person.send("shop/orders", "dev").await {
            Err(refused) => {
                let is_it = matches!(refused, Refused::Stopped(Stopped::TooBig));
                assert!(is_it && kind == "text/plain", "{kind}: {refused:?}");
            }
            // What had come of a stream is told.
            Ok(answered) => {
                assert_eq!(answered.stopped, Some(Stopped::TooBig), "{kind}");
                assert_eq!(kind, "text/event-stream");
            }
        }
        person.limits.received = 32 * 1024 * 1024;
        let answered = person.send("shop/orders", "dev").await.unwrap();
        assert_eq!(answered.stopped, None, "{kind}");
    }
}

#[tokio::test]
async fn what_is_told_of_an_answer_is_bounded_and_hides_what_it_cannot_look_into() {
    let answer = |kind: &str, more: &str, body: &[u8]| {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{more}\r\n",
            body.len()
        );
        [head.as_bytes(), body].concat()
    };
    // The end falls in the middle of a letter, and the secret is after it and before.
    let long = format!("{SECRET}{}{SECRET}", "ñ".repeat(100_000));
    let server = says(answer("text/plain", "", long.as_bytes())).await;
    let person = Person::new(&server);
    let answered = person.send("shop/orders", "dev").await.unwrap();
    assert_eq!(answered.body_told, BodyTold::Start);
    let body = answered.body.unwrap();
    assert!(body.starts_with("***ñ") && body.ends_with('ñ'));
    assert!(body.len() <= person.limits.body && body.len() > person.limits.body - 4);

    let binary = [b"\x89PNG\0\xff".as_slice(), SECRET.as_bytes()].concat();
    let server = says(answer("image/png", "", &binary)).await;
    person.environment("dev", &server, "");
    let answered = person.send("shop/orders", "dev").await.unwrap();
    assert_eq!(
        (answered.body, answered.body_told),
        (None, BodyTold::NotText)
    );

    let headers: String = (0..60)
        .map(|n| format!("X-{n}: {}\r\n", "v".repeat(1000)))
        .collect();
    let more = format!("X-Echo: {SECRET}\r\nSet-Cookie: session=abc-of-the-session\r\n{headers}");
    let server = says(answer("text/plain", &more, b"ok")).await;
    person.environment("dev", &server, "");
    let answered = person.send("shop/orders", "dev").await.unwrap();
    let sizes = answered
        .headers
        .iter()
        .map(|(name, value)| name.len() + value.len());
    assert!(answered.headers_cut && sizes.sum::<usize>() <= 16 * 1024);
    let told = format!("{:?}", answered.headers);
    assert!(
        !told.contains(SECRET) && !told.contains("abc-of-the-session"),
        "{told}"
    );

    // Two letters may be anywhere in it.
    let server = says(answer("text/plain", "X-Echo: ab\r\n", b"ab")).await;
    let more = format!("[variables]\nshort = {{ secret = \"env:{}\" }}\n", "SHORT");
    let says = says_of_environment(&server, "").replace("[variables]\n", &more);
    person.write("environments/dev.toml", &says);
    person.write(
        "apis/shop/short.toml",
        "method = \"GET\"\nurl = \"/short\"\nheaders = [{ name = \"X-Key\", value = \"{{short}}\" }]",
    );
    let answered = person.send("shop/short", "dev").await.unwrap();
    assert_eq!(answered.body_told, BodyTold::MayHaveSecret);
    assert!(
        answered.body.is_none() && answered.headers.is_empty(),
        "{answered:?}"
    );
    person.assert_no_secret_kept();
}

#[tokio::test]
async fn a_cookie_does_not_go_from_one_call_to_another() {
    let server = server(|mut talk| async move {
        while let Some(head) = talk.head().await {
            let body = head.join("\n");
            let head = format!(
                "HTTP/1.1 200 OK\r\nSet-Cookie: s=1\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            talk.write(head + &body).await;
        }
    })
    .await;
    let person = Person::new(&server);
    let agents = person.agents();
    for _ in 0..2 {
        let answered = agents
            .send(asked("shop/orders", "dev"), never())
            .await
            .unwrap();
        let body = answered.body.unwrap().to_lowercase();
        assert!(!body.contains("cookie:"), "{body}");
    }
}

#[tokio::test]
async fn a_long_list_comes_in_parts_and_a_folder_has_only_its_own() {
    let server = echo().await;
    let person = Person::new(&server);
    let says = "method = \"GET\"\nurl = \"/x\"";
    for n in 0..230 {
        person.write(&format!("apis/shop/many/r{n:03}.toml"), says);
    }
    person.write("apis/shop/many-more/one.toml", says);
    let agents = person.agents();
    let (mut all, mut after) = (Vec::new(), None);
    loop {
        let inside = Some("shop/many".to_owned());
        let sought = ListRequests { inside, after };
        let listing = agents.list(asked_to_list(), sought, never()).await.unwrap();
        assert!(listing.requests.len() <= 100);
        all.extend(listing.requests.into_iter().map(|one| one.id));
        after = listing.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(all.len(), 230);
    assert!(all.is_sorted() && all.iter().all(|id| id.starts_with("shop/many/")));
}

#[tokio::test]
async fn a_call_that_asks_for_nothing_there_is_is_in_the_audit_too() {
    let server = echo().await;
    let person = Person::new(&server);
    let asked = Asked {
        tool: "delete_everything".into(),
        ..asked_to_list()
    };
    let refused = person
        .agents()
        .refuse(asked, "no such tool".into(), never())
        .await;
    assert!(matches!(*refused.why, Refused::Arguments(_)), "{refused:?}");
    let audit = person.audit();
    assert_eq!(audit[0].asked.tool, "delete_everything");
    let detail = "no such tool".to_owned();
    assert_eq!(audit[0].end, Some(CallEnd::Refused { detail }));
}

/// `body` with `more` headers.
fn answer_with(more: &str, body: impl AsRef<[u8]>) -> Vec<u8> {
    let body = body.as_ref();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{more}Content-Length: {}\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

/// A line of a log is no JSON, though it has what one has.
#[tokio::test]
async fn who_sends_an_address_in_a_log_is_not_told() {
    let line = r#"10:30 sent {"to":"https:\/\/ana:pw-of-ana@a.test\/x"}"#;
    let server = says(answer_with("", line)).await;
    let person = Person::new(&server);
    let answered = person.send("shop/orders", "dev").await.unwrap();
    let told = r#"10:30 sent {"to":"https:\/\/***@a.test\/x"}"#;
    assert_eq!(answered.body.as_deref(), Some(told));
}

/// One answer can be matched with another, and stays the JSON that it is.
#[tokio::test]
async fn what_something_is_called_in_a_path_is_told() {
    const UUID: &str = "123e4567-e89b-12d3-a456-426614174000";
    let body = format!(
        r#"{{"id":"{UUID}","number":1234567890123456,"of":"Administración","slug":"how-to-build-2026","product":"B07XJ8C8F5","order":"ORD-2026-A1B2"}}"#
    );
    let server = says(answer_with("", &body)).await;
    let person = Person::new(&server);
    for path in [
        UUID,
        "1234567890123456",
        "Administración",
        "how-to-build-2026",
        "B07XJ8C8F5",
        "ORD-2026-A1B2",
        "{it}",
    ] {
        let says = format!("method = \"GET\"\nurl = \"/things/{path}/x\"");
        let more = if path == "{it}" {
            "\npath = { it = \"1234567890123456\" }"
        } else {
            ""
        };
        person.write("apis/shop/a.toml", &(says + more));
        let answered = person.send("shop/a", "dev").await.unwrap();
        assert_eq!(answered.body.as_deref(), Some(&*body), "{path}");
    }
    // Unless it is all that the call needs.
    for path in [UUID.to_owned(), format!("webhook/{UUID}")] {
        let says = format!("method = \"GET\"\nurl = \"/{path}\"");
        person.write("apis/shop/a.toml", &says);
        let answered = person.send("shop/a", "dev").await.unwrap();
        let listing = person.list().await;
        let told = format!("{answered:?} {listing:?}");
        assert!(!told.contains(UUID), "{told}");
    }
    // And a key is not, though it is in a variable of the path.
    let server = says(answer_with("", r#"{"of":"session0123456789abc"}"#)).await;
    person.environment("dev", &server, "");
    let says = "method = \"GET\"\nurl = \"/{it}/x\"\npath = { it = \"session0123456789abc\" }";
    person.write("apis/shop/a.toml", says);
    let answered = person.send("shop/a", "dev").await.unwrap();
    assert_eq!(answered.body.as_deref(), Some(r#"{"of":"***"}"#));
    assert!(
        !format!("{answered:?}").contains("session0123"),
        "{answered:?}"
    );
}

#[tokio::test]
async fn a_short_key_with_the_kind_of_a_file_and_a_phrase_are_not_told() {
    for (path, key) in [
        ("123456abcdef.json", "123456abcdef"),
        (
            "Correct-Horse-Battery-Staple-42",
            "Correct-Horse-Battery-Staple-42",
        ),
    ] {
        let server = says(answer_with("", format!(r#"{{"of":"{key}"}}"#))).await;
        let person = Person::new(&server);
        let says = format!("method = \"GET\"\nurl = \"/files/{path}\"");
        person.write("apis/shop/a.toml", &says);
        let answered = person.send("shop/a", "dev").await.unwrap();
        assert_eq!(answered.body.as_deref(), Some(r#"{"of":"***"}"#));
        assert!(!format!("{answered:?}").contains(key), "{answered:?}");
    }
}

#[tokio::test]
async fn a_key_that_an_answer_brings_is_not_told_by_the_next_one() {
    const KEY: &str = "session0123456789abc";
    let server = server(|mut talk| async move {
        while let Some(head) = talk.head().await {
            let answer = match head[0].split(' ').nth(1).unwrap() {
                "/orders" => "/more",
                "/more" => "/of/session0123456789abc.json",
                // Not followed: it is of another.
                "/away" => "http://b.test/session0123456789abc/x",
                path => {
                    let body = format!("{path} is of {KEY}");
                    talk.write(answer_with("", body)).await;
                    continue;
                }
            };
            let body = format!("go to {answer}, {KEY}");
            let head = format!("HTTP/1.1 302 Found\r\nLocation: {answer}\r\n");
            talk.write(format!(
                "{head}Content-Length: {}\r\n\r\n{body}",
                body.len()
            ))
            .await;
        }
    })
    .await;
    let person = Person::new(&server);
    person.request("away", "");
    for (request, followed) in [("shop/orders", 2), ("shop/away", 0)] {
        let answered = person.send(request, "dev").await.unwrap();
        assert_eq!(answered.followed.len(), followed);
        let told = format!("{answered:?}");
        assert!(
            !told.contains("session0123") && told.contains("of ***") | told.contains(", ***"),
            "{told}"
        );
    }
}

#[tokio::test]
async fn a_body_that_is_still_encoded_is_not_told_and_it_says_so() {
    use std::io::Write as _;

    let times = |times: usize| {
        let mut body = SECRET.as_bytes().to_vec();
        for _ in 0..times {
            let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            packed.write_all(&body).unwrap();
            body = packed.finish().unwrap();
        }
        let header = format!("Content-Encoding: {}\r\n", vec!["gzip"; times].join(", "));
        answer_with(&header, body)
    };
    // The last is text, in what nobody knows how to read.
    let unknown = answer_with("Content-Encoding: rot13\r\n", "uhagre2-bs-gur-ntrag");
    for (answer, told) in [
        (times(5), BodyTold::Whole),
        (times(6), BodyTold::Encoded),
        (unknown, BodyTold::Encoded),
    ] {
        let server = says(answer).await;
        let person = Person::new(&server);
        let answered = person.send("shop/orders", "dev").await.unwrap();
        assert_eq!(answered.body_told, told);
        let body = (told == BodyTold::Whole).then(|| "***".to_owned());
        assert_eq!(answered.body, body);
    }
}

fn gzip(body: impl AsRef<[u8]>) -> Vec<u8> {
    use std::io::Write as _;

    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    packed.write_all(body.as_ref()).unwrap();
    packed.finish().unwrap()
}

/// Some servers say there what the text is written in, or how it was uploaded.
#[tokio::test]
async fn a_text_whose_encoding_is_none_is_told() {
    let text = format!("a text of {SECRET}");
    // In its pieces, a secret can be cut between two.
    let (start, end) = text.split_at(text.len() - 5);
    let piece = |text: &str| {
        let signature = "0123456789abcdef".repeat(4);
        format!("{:x};chunk-signature={signature}\r\n{text}\r\n", text.len())
    };
    let pieces = [piece(start), piece(end), piece("")].concat();
    let plain_pieces = format!("{:X}\r\n{start}\r\n5\r\n{end}\r\n0\r\n\r\n", start.len());
    for (encoding, body, told) in [
        ("utf-8", text.clone().into_bytes(), BodyTold::Whole),
        ("UTF8", text.clone().into_bytes(), BodyTold::Whole),
        ("aws-chunked", text.clone().into_bytes(), BodyTold::Whole),
        ("gzip, utf-8", gzip(&text), BodyTold::Whole),
        ("aws-chunked,gzip", gzip(&text), BodyTold::Whole),
        (
            "aws-chunked",
            pieces.clone().into_bytes(),
            BodyTold::Encoded,
        ),
        ("AWS-Chunked", plain_pieces.into_bytes(), BodyTold::Encoded),
        ("aws-chunked, gzip", gzip(pieces), BodyTold::Encoded),
        // From the middle, and with something before.
        (
            "aws-chunked",
            format!("{start}\r\n5\r\n{end}\r\n0\r\n\r\n").into_bytes(),
            BodyTold::Encoded,
        ),
        (
            "aws-chunked",
            format!("\r\n{start}\r\n5;chunk-signature=x\r\n{end}").into_bytes(),
            BodyTold::Encoded,
        ),
        ("utf-8, rot13", b"uhagre2".to_vec(), BodyTold::Encoded),
    ] {
        let header = format!("Content-Encoding: {encoding}\r\n");
        let server = says(answer_with(&header, body)).await;
        let person = Person::new(&server);
        let answered = person.send("shop/orders", "dev").await.unwrap();
        assert_eq!(answered.body_told, told, "{encoding}");
        let body = (told == BodyTold::Whole).then_some("a text of ***");
        assert_eq!(answered.body.as_deref(), body, "{encoding}");
    }
}

#[tokio::test]
async fn an_answer_that_asks_for_too_much_memory_says_how_to_get_it() {
    // Its number, a header with a window of 16 MB, and an empty last block.
    let frame = [0x28, 0xb5, 0x2f, 0xfd, 0, 14 << 3, 1, 0, 0];
    for (encoding, body) in [("zstd", frame.to_vec()), ("zstd, gzip", gzip(frame))] {
        let header = format!("Content-Encoding: {encoding}\r\n");
        let server = says(answer_with(&header, body)).await;
        let person = Person::new(&server);
        let refused = person.send("shop/orders", "dev").await.unwrap_err();
        let said = refused.to_string();
        assert!(
            said.contains("8 MB of memory") && said.contains("`Accept-Encoding: gzip`"),
            "{said}"
        );
        assert!(!said.to_lowercase().contains("window"), "{said}");
    }
}

#[tokio::test]
async fn the_proxy_of_the_person_is_in_the_audit_and_is_not_told() {
    let proxy =
        says("HTTP/1.1 407 Who\r\nProxy-Authenticate: NTLM\r\nContent-Length: 0\r\n\r\n").await;
    let person = Person::new(&proxy);
    let settings = format!(
        "[proxy]\nmode = \"own\"\nhost = \"127.0.0.1\"\nport = {}\nuser = \"ana\"",
        proxy.port
    );
    person.write("api/settings.toml", &settings);
    person.write(
        "environments/dev.toml",
        "hosts = [\"api.test\"]\n[variables]\nbase = \"http://api.test\"\n\
         token = { secret = \"env:TOKEN\" }",
    );
    let agents = person.agents();
    let sent = agents.send(asked("shop/orders", "dev"), never()).await;
    let refusal = sent.unwrap_err();
    let Refused::Failed(_) = &*refusal.why else {
        panic!("{refusal:?}");
    };
    let port = proxy.port.to_string();
    let said = refusal.to_string();
    assert!(
        said.contains("the proxy ***") && !said.contains(&port),
        "{said}"
    );
    let Some(CallEnd::Failed { detail }) = &person.audit()[0].end else {
        panic!("{:?}", person.audit());
    };
    assert!(detail.contains(&port), "{detail}");
}

/// An agent cannot do it, and has to say to the person where they can.
#[tokio::test]
async fn a_proxy_of_the_system_that_is_not_known_says_where_to_choose_one() {
    let server = echo().await;
    let mut person = Person::new(&server);
    person.system = vec!["inside corp test".to_owned()];
    person.write(
        "environments/dev.toml",
        "hosts = [\"api.test\"]\n[variables]\nbase = \"http://api.test\"\n\
         token = { secret = \"env:TOKEN\" }",
    );
    let agents = person.agents();
    let sent = agents.send(asked("shop/orders", "dev"), never()).await;
    let said = sent.unwrap_err().to_string();
    assert!(said.contains("in Settings, under Proxy"), "{said}");
    assert!(!said.contains("inside corp test"), "{said}");
}

/// The path of a file has the name of the person.
#[tokio::test]
async fn where_the_files_of_the_person_are_is_not_told() {
    let server = echo().await;
    let person = Person::new(&server);
    let repository = person.dir.path().join("repo");
    let team = person.team();
    person.write_in(
        &team,
        "apis/shop/orders.toml",
        "method = \"GET\"\nurl = \"{{base}}/t\"",
    );
    person.write_in(
        &team,
        "environments/dev.toml",
        &says_of_environment(&server, ""),
    );
    let open = Folders::new(&person.personal()).open(&repository).unwrap();
    let own = "[[access]]\ncollection = \"shop\"\nenvironment = \"dev\"\n";
    let theirs = format!("{own}folder = '{}'", repository.display());
    person.access(&format!("{own}{theirs}"));
    person.write("apis/shop/broken.toml", "method = 7");
    let agents = person.agents();
    let (orders, dev) = (open.id_of("shop/orders"), open.id_of("dev"));
    for (request, environment, told) in [
        ("shop/broken", "dev", "<the person's folder>"),
        (&*orders, &*dev, "<the team's folder>"),
    ] {
        let sent = agents.send(asked(request, environment), never()).await;
        let said = sent.unwrap_err().to_string();
        assert!(said.contains(told), "{said}");
        let name = person.dir.path().file_name().unwrap().to_str().unwrap();
        assert!(!said.contains(name), "{said}");
        // The person can find it.
        let Some(CallEnd::Refused { detail }) = &person.audit()[0].end else {
            panic!("{:?}", person.audit());
        };
        assert!(detail.contains(name), "{detail}");
    }
}

/// They can be in another disk or in another computer, whose name is in the path too.
#[tokio::test]
async fn where_the_certificates_of_an_environment_are_is_not_told() {
    let server = echo().await;
    let person = Person::new(&server);
    person.request("safe", "");
    let folder = person.dir.path().join("of ana");
    std::fs::create_dir(&folder).unwrap();
    let there = folder.join("anas.pem");
    std::fs::write(&there, "nothing").unwrap();
    let (there, disk) = (there.display().to_string(), folder.ancestors().last());
    let away = disk.unwrap().join("nowhere of ana/anas.pem");
    let away = away.display().to_string();
    let port = server.port;
    for (file, says) in [(&there, "certificate in it"), (&away, "not there")] {
        for (field, tls) in [
            (
                "tls.client_certificate",
                format!("client_certificate = '{file}'\nclient_key = 'mine.pem'"),
            ),
            (
                "tls.client_key",
                format!("client_certificate = 'mine.pem'\nclient_key = '{file}'"),
            ),
            (
                "tls.authorities[2]",
                format!("authorities = ['mine.pem', '{file}']"),
            ),
        ] {
            let says = if field == "tls.client_key" && *file == there {
                "private key in it"
            } else {
                says
            };
            std::fs::write(
                person.personal().join("environments/mine.pem"),
                Authority::new().pem(),
            )
            .unwrap();
            person.write(
                "environments/safe.toml",
                &format!(
                    "hosts = [\"127.0.0.1:{port}\"]\n[tls]\n{tls}\n[variables]\n\
                     base = \"https://127.0.0.1:{port}\"\ntoken = \"x\""
                ),
            );
            person.lets("shop", "safe");
            let agents = person.agents();
            let sent = agents.send(asked("shop/safe", "safe"), never()).await;
            let said = sent.unwrap_err().to_string();
            assert!(said.contains(field) && said.contains(says), "{said}");
            assert!(!said.contains("ana"), "{said}");
            // The person can find it.
            let Some(CallEnd::Refused { detail }) = &person.audit()[0].end else {
                panic!("{:?}", person.audit());
            };
            assert!(detail.contains(file.as_str()), "{detail}");
        }
    }
    assert_eq!(server.seen.connections(), 0);
}

/// A server that gets a request, never answers it, and says when it was left.
async fn silent() -> (Server, Arc<AtomicUsize>) {
    let left: Arc<AtomicUsize> = Arc::default();
    let ours = left.clone();
    let server = server(move |mut talk| {
        let left = ours.clone();
        async move {
            talk.head().await;
            talk.left().await;
            left.fetch_add(1, Ordering::SeqCst);
        }
    })
    .await;
    (server, left)
}

#[tokio::test]
async fn a_send_stops_when_it_is_cancelled_or_not_allowed_any_more() {
    for is_cancelled in [true, false] {
        let (server, left) = silent().await;
        let person = Person::new(&server);
        let agents = person.agents();
        let (cancel, cancelled) = tokio::sync::oneshot::channel::<()>();
        let cancelled = async {
            if cancelled.await.is_err() {
                std::future::pending::<()>().await;
            }
        };
        let (sent, ()) = tokio::join!(agents.send(asked("shop/orders", "dev"), cancelled), async {
            until("sent", || server.seen.times("/orders") == 1).await;
            if is_cancelled {
                cancel.send(()).unwrap();
            } else {
                person.access("");
            }
        });
        let refused = why(sent);
        let is_it = match &refused {
            Refused::Cancelled => is_cancelled,
            Refused::Stopped(Stopped::TakenBack) => !is_cancelled,
            _ => false,
        };
        assert!(is_it, "{is_cancelled}: {refused:?}");
        until("left", || left.load(Ordering::SeqCst) == 1).await;
        let detail = refused.to_string();
        assert_eq!(person.audit()[0].end, Some(CallEnd::Failed { detail }));
        assert_eq!(server.seen.times("/orders"), 1);
    }
}

#[tokio::test]
async fn what_is_taken_back_while_it_is_prepared_is_not_sent() {
    let server = echo().await;
    let person = Person::new(&server);
    let file = person.personal().join(ACCESS_FILE);
    let sources = SecretSources {
        // Its secrets are the last thing that is read.
        environment: Arc::new(move |_| {
            std::fs::write(&file, "schema_version = 1\n").unwrap();
            Some(SECRET.to_owned())
        }),
        ..SecretSources::system()
    };
    let system = Arc::new(System(person.system.clone()));
    let agents = Agents::open(&person.personal(), sources, system, person.limits).unwrap();
    let sent = agents.send(asked("shop/orders", "dev"), never()).await;
    let why = *sent.unwrap_err().why;
    assert!(matches!(why, Refused::NotAllowed), "{why:?}");
    assert_eq!(server.seen.times("/orders"), 0);
}

#[tokio::test]
async fn too_many_calls_wait_for_their_turn_before_they_are_in_the_audit() {
    let server = echo().await;
    let mut person = Person::new(&server);
    person.limits.calls = 3;
    person.limits.every = Duration::from_secs(1000);
    let agents = person.agents();
    let list = || agents.list(asked_to_list(), ListRequests::default(), never());
    for _ in 0..2 {
        list().await.unwrap();
    }
    agents.refuse(asked_to_list(), "no".into(), never()).await;
    let more = tokio::time::timeout(Duration::from_millis(300), list()).await;
    assert!(more.is_err());
    assert_eq!(person.audit().len(), 3);

    person.limits.every = Duration::from_millis(1);
    let agents = person.agents();
    for _ in 0..20 {
        let listing = agents.list(asked_to_list(), ListRequests::default(), never());
        listing.await.unwrap();
    }
}

/// What is cancelled has done nothing, and whoever waits behind does not wait for it.
#[tokio::test]
async fn a_call_that_is_cancelled_while_it_waits_leaves_its_turn() {
    let server = echo().await;
    let mut person = Person::new(&server);
    person.limits.calls = 1;
    let cancelled = || tokio::time::sleep(Duration::from_millis(10));
    // Nothing has its turn while this lasts.
    person.limits.every = Duration::from_secs(1000);
    let agents = person.agents();
    let listing = agents.list(asked_to_list(), ListRequests::default(), never());
    listing.await.unwrap();
    for _ in 0..20 {
        let sent = agents.send(asked("shop/orders", "dev"), cancelled()).await;
        assert!(matches!(why(sent), Refused::Cancelled));
        let listed = agents.list(asked_to_list(), ListRequests::default(), cancelled());
        assert!(matches!(why(listed.await), Refused::Cancelled));
        let refused = agents.refuse(asked_to_list(), "no".into(), cancelled());
        assert!(matches!(*refused.await.why, Refused::Cancelled));
    }
    assert_eq!(person.audit().len(), 1);

    // The room that one waits for is the one of its own and of those that were attended, and none
    // of the others. On a slow computer, some of these have their turn before they are cancelled.
    person.limits.every = Duration::from_secs(2);
    let agents = person.agents();
    let list = || agents.list(asked_to_list(), ListRequests::default(), never());
    let started = std::time::Instant::now();
    list().await.unwrap();
    for _ in 0..60 {
        let refused = agents.refuse(asked_to_list(), "no".into(), cancelled());
        refused.await;
    }
    list().await.unwrap();
    let took = started.elapsed();
    let attended = u32::try_from(person.audit().len()).unwrap() - 1;
    assert!(attended >= 2, "{attended}");
    assert!(
        took >= person.limits.every * (attended - 1),
        "{attended}, {took:?}"
    );
    assert!(took < Duration::from_secs(20), "{attended}, {took:?}");
    assert_eq!(server.seen.times("/orders"), 0);
}

/// In the fields of a form, and in where an answer points.
#[tokio::test]
async fn another_method_is_looked_for_in_a_body_and_after_a_redirect() {
    let server = server(|mut talk| async move {
        while talk.head().await.is_some() {
            talk.write(
                "HTTP/1.1 302 Found\r\nLocation: /x?_method=DELETE\r\nContent-Length: 0\r\n\r\n",
            )
            .await;
        }
    })
    .await;
    let person = Person::new(&server);
    let row = "{ name = \"_method\", value = \"delete\" }";
    for body in [
        format!("type = \"form\"\nfields = [{{ name = \"a\", value = \"b\" }}, {row}]"),
        format!("type = \"multipart\"\nparts = [{{ name = \"a\", value = \"b\" }}, {row}]"),
    ] {
        person.request("form", &format!("[body]\n{body}"));
        let why = not_for_agent(person.send("shop/form", "dev").await);
        let method = Writing::Delete;
        assert_eq!(why, NotForAgent::Writes { method }, "{body}");
    }
    // Where the person would be asked, it says which one too.
    person.environment("dev", &server, "env = \"prod\"");
    let method = Writing::Delete;
    let why = not_for_agent(person.send("shop/form", "dev").await);
    assert_eq!(why, NotForAgent::Writes { method });
    // What a file has is not read.
    person.write("apis/shop/method.txt", "DELETE");
    let part = "{ name = \"_method\", file = \"method.txt\" }";
    person.request(
        "form",
        &format!("[body]\ntype = \"multipart\"\nparts = [{part}]"),
    );
    for more in ["", "env = \"prod\""] {
        person.environment("dev", &server, more);
        let why = not_for_agent(person.send("shop/form", "dev").await);
        assert!(
            why.to_string()
                .ends_with("not one that is empty or in a file"),
            "{why}"
        );
    }
    person.request(
        "form",
        &format!("[body]\ntype = \"multipart\"\nparts = [{part}, {row}]"),
    );
    let method = Writing::Delete;
    let why = not_for_agent(person.send("shop/form", "dev").await);
    assert_eq!(why, NotForAgent::Writes { method });
    person.environment("dev", &server, "");
    assert_eq!(server.seen.connections(), 0);
    let answered = person.send("shop/orders", "dev").await.unwrap();
    assert_eq!((answered.status, answered.followed.len()), (302, 0));
    assert!(
        answered.not_followed.unwrap().contains("asked"),
        "{answered:?}"
    );
    assert_eq!(server.seen.times("GET "), 1);
}

/// Its method says that it reads.
#[tokio::test]
async fn a_graphql_mutation_is_not_sent_by_any_method() {
    let server = server(|mut talk| async move {
        while talk.head().await.is_some() {
            talk.write(
                "HTTP/1.1 302 Found\r\nLocation: /x?query=mutation%7Ba%7D\r\nContent-Length: 0\r\n\r\n",
            )
            .await;
        }
    })
    .await;
    let person = Person::new(&server);
    person.write("apis/shop/m.graphql", "mutation { a }");
    let says = |method: &str, body: &str| {
        let text = format!("method = \"{method}\"\nurl = \"/g\"\n{body}\n");
        person.write("apis/shop/ask.toml", &text);
    };
    for more in ["", "env = \"prod\""] {
        person.environment("dev", &server, more);
        for body in [
            "[body]\ntype = \"graphql\"\nquery = \"mutation { a }\"",
            "[body]\ntype = \"graphql\"\nfile = \"m.graphql\"",
            "[body]\ntype = \"graphql\"\noperation = \"A\"\nquery = \"query A { a } mutation B { b }\"",
            "query = [{ name = \"query\", value = \"mutation{a}\" }]",
            "[body]\ntype = \"json\"\ntext = '{\"query\": \"mutation { a }\"}'",
            // It is not known what it has.
            "[body]\ntype = \"json\"\ntext = \"{\\u0000\\\"\\u0000}\\u0000\"",
            "headers = [{ name = \"Content-Encoding\", value = \"deflate\" }]\n\
             [body]\ntype = \"text\"\ntext = \"a\"",
        ] {
            says("GET", body);
            let why = not_for_agent(person.send("shop/ask", "dev").await);
            let method = Writing::Mutation;
            assert_eq!(why, NotForAgent::Writes { method }, "{more} {body}");
        }
    }
    person.environment("dev", &server, "");
    // By a method that writes, not even a query.
    says("POST", "[body]\ntype = \"graphql\"\nquery = \"{ a }\"");
    let why = not_for_agent(person.send("shop/ask", "dev").await);
    let method = Writing::Post;
    assert_eq!(why, NotForAgent::Writes { method });
    assert_eq!(server.seen.connections(), 0);
    // What is sought in another kind of server is no mutation.
    let sought = [
        "graphql_mutation_count{env=\"prod\"}",
        "SELECT mutation, count(*) FROM variants GROUP BY mutation",
        "mutation AND (organism_id:9606)",
        "{app=\"api\"} |~ \"mutation (failed|timeout)\"",
    ];
    for one in sought {
        says(
            "GET",
            &format!("query = [{{ name = \"query\", value = '{one}' }}]"),
        );
        let answered = person.send("shop/ask", "dev").await.unwrap();
        assert_eq!((answered.status, answered.followed.len()), (302, 0));
    }
    // One that reads is sent, and an answer does not lead it to one that does not.
    says("GET", "[body]\ntype = \"graphql\"\nquery = \"{ a }\"");
    let answered = person.send("shop/ask", "dev").await.unwrap();
    assert_eq!((answered.status, answered.followed.len()), (302, 0));
    assert_eq!(server.seen.times("GET "), sought.len() + 1);
}

/// Where the other method is, a request can have anything, such as a variable that is a secret.
#[tokio::test]
async fn a_secret_where_another_method_would_be_is_not_told() {
    let server = echo().await;
    let person = Person::new(&server);
    let headers = [
        "X-HTTP-Method-Override",
        "x-http-method",
        "X-Method-Override",
        "X_Method",
        "X-Original-Method",
        "X-Forwarded-Method",
    ];
    let parameters = [
        "_method",
        "X-HTTP-Method-Override",
        "x-http-method",
        "x_method_override",
        "X-Method",
    ];
    let mut requests = Vec::new();
    for name in headers {
        let row = format!("headers = [{{ name = \"{name}\", value = \"{{{{token}}}}\" }}]");
        requests.push(format!("url = \"/x\"\n{row}"));
    }
    for name in parameters {
        let row = format!("{{ name = \"{name}\", value = \"{{{{token}}}}\" }}");
        requests.push(format!("url = \"/x\"\nquery = [{row}]"));
        for (kind, rows) in [("form", "fields"), ("multipart", "parts")] {
            let body = format!("[body]\ntype = \"{kind}\"\n{rows} = [{row}]");
            requests.push(format!("url = \"/x\"\n{body}"));
        }
    }
    // A page that is one field, and the secret in the next one: no field says another method.
    let page = "<form><input name=\\\"_method\\\" value=\\\"x\\\"></form>";
    let with_page = format!(
        "method = \"GET\"\nurl = \"/x\"\n[body]\ntype = \"multipart\"\nparts = [\
         {{ name = \"page\", value = \"{page}\" }}, {{ name = \"key\", value = \"{{{{token}}}}\" }}]"
    );
    let has_it = |text: &str| text.to_lowercase().contains(SECRET);
    let mut told = Vec::new();
    for more in ["", "env = \"prod\"", "env = \"dev\""] {
        person.environment("dev", &server, more);
        for request in &requests {
            let says = format!("method = \"GET\"\n{request}");
            person.write("apis/shop/hidden.toml", &says);
            let agents = person.agents();
            let sent = agents.send(asked("shop/hidden", "dev"), never()).await;
            let refusal = sent.unwrap_err();
            let kept = format!("{:?}", person.audit()[0]);
            for text in [refusal.to_string(), format!("{refusal:?}"), kept] {
                if has_it(&text) || !text.contains("nother") {
                    told.push(format!("{more} {request}: {text}"));
                }
            }
        }
    }
    assert!(told.is_empty(), "{}: {}", told.len(), told.join("\n"));
    let audit = std::fs::read(person.personal().join(AUDIT_FILE)).unwrap();
    assert!(!has_it(&String::from_utf8_lossy(&audit)));
    assert_eq!(server.seen.connections(), 0);

    // One that everybody knows is still told, also beside something else.
    person.environment("dev", &server, "");
    for method in ["POST", "PUT", "PATCH", "delete"] {
        let row = |value: &str| format!("{{ name = \"_method\", value = \"{value}\" }}");
        let says = format!(
            "method = \"GET\"\nurl = \"/x\"\nquery = [{}, {}, {}]",
            row("{{token}}"),
            row(method),
            row("")
        );
        person.write("apis/shop/hidden.toml", &says);
        let why = not_for_agent(person.send("shop/hidden", "dev").await).to_string();
        let ends = format!("not {}", method.to_uppercase());
        assert!(why.ends_with(&ends), "{why}");
    }
    // Nor is the request's own told when it is not one.
    let says = format!("method = \"{}\"\nurl = \"/x\"", SECRET.to_uppercase());
    person.write("apis/shop/hidden.toml", &says);
    let why = not_for_agent(person.send("shop/hidden", "dev").await);
    assert!(!has_it(&format!("{why} {why:?}")), "{why:?}");

    person.write("apis/shop/page.toml", &with_page);
    let sent = person.send("shop/page", "dev").await.unwrap();
    assert!(!format!("{sent:?}").contains(SECRET), "{sent:?}");
}
