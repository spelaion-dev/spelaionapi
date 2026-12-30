//! Sending to the servers of `testing/docker`: another program, on its own network stack, that
//! says what reached it. They are ignored unless they are asked for, since they need it running:
//!
//! ```sh
//! docker compose -f testing/docker/compose.yaml up -d --build --wait
//! cargo test -p spelaionapi-core --test send_docker -- --ignored
//! ```

mod servers;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::pem::PemObject;
use serde_json::{Value, json};
use servers::{end, fetch, get, text, until};
use spelaion_files::Secret;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::collections::{Body, GraphQl, GraphQlDocument};
use spelaionapi_core::environments::{
    EnvironmentsFolder, NotSent, RequestOf, Step, TlsFileProblem, TypedSecret, Unsent,
};
use spelaionapi_core::proxy::PersonsProxy;
use spelaionapi_core::send::{
    Answer, Arrival, CertificateDer, Client, ClientIdentity, Draft, Failure, HttpVersion, Outgoing,
    Phase, PrivateKeyDer, SendProblem, SendState, Terms, TlsProblem, TlsSettings,
};

const CLEAR: &str = "http://127.0.0.1:24401";
const SECURE: &str = "https://127.0.0.1:24402";
const SECURE_OLD: &str = "https://127.0.0.1:24403";

fn keys() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testing/docker/keys")
}

fn trusted() -> Terms {
    let keys = keys();
    let authority = CertificateDer::from_pem_file(keys.join("ca.pem"))
        .expect("testing/docker/keys/ca.pem: start testing/docker first");
    Terms {
        tls: TlsSettings {
            authorities: vec![authority],
            ..TlsSettings::default()
        },
        ..Terms::default()
    }
}

async fn answer(client: &Client, address: &str) -> Arc<Answer> {
    match fetch(client, address, trusted()).await {
        SendState::Done(answer) => answer,
        other => panic!("{address}: {other:?}"),
    }
}

async fn failure(client: &Client, address: &str) -> Arc<Failure> {
    match fetch(client, address, trusted()).await {
        SendState::Failed(failure) => failure,
        other => panic!("{address}: {other:?}"),
    }
}

/// How many requests with `?id=NAME` have reached the server.
async fn seen(server: &str, name: &str) -> u64 {
    let answer = answer(&Client::new(), &format!("{server}/seen/{name}")).await;
    let text = text(&answer);
    let number: String = text.chars().filter(char::is_ascii_digit).collect();
    number.parse().unwrap_or_else(|_| panic!("{text}"))
}

/// A name no other run has used: the servers count for as long as they are up.
fn unique(name: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    format!("{name}-{}", now.as_nanos())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn the_server_reads_what_was_sent_by_each_version() {
    let client = Client::new();
    for (server, version, protocol) in [
        (CLEAR, HttpVersion::Http1_1, "HTTP/1.1"),
        (SECURE, HttpVersion::Http2, "HTTP/2.0"),
        (SECURE_OLD, HttpVersion::Http1_1, "HTTP/1.1"),
    ] {
        let rows = [("X-Ñ".replace('Ñ', "a"), "ñ".to_owned())];
        let address = format!("{server}/echo?q=a b");
        let body = vec![b'a'; 3_000_000];
        let outgoing = Outgoing::new("PUT", &address, &rows, body).unwrap();
        let state = end(&mut client.send(outgoing, trusted())).await;
        let SendState::Done(answer) = state else {
            panic!("{state:?}");
        };
        assert_eq!(answer.head.version, version);
        let read: Value = serde_json::from_str(&text(&answer)).unwrap();
        assert_eq!(read["protocol"], protocol);
        assert_eq!(read["method"], "PUT");
        assert_eq!(read["url"], "/echo?q=a%20b");
        assert_eq!(read["body_bytes"], 3_000_000);
        assert_eq!(read["headers"]["X-A"][0], "ñ");
        assert_eq!(read["host"], server.split_once("//").unwrap().1);
    }
}

/// API-73's "done when": a query and a mutation, with variables.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_graphql_server_answers_what_it_is_asked() {
    let client = Client::new();
    let ask = async |method: &str, query: &str, variables: Value, operation: Option<&str>| {
        let draft = Draft {
            method: method.into(),
            address: format!("{SECURE}/graphql"),
            body: Some(Body::Graphql(GraphQl {
                document: GraphQlDocument::Query {
                    query: query.into(),
                },
                query_variables: Some(variables.to_string()),
                operation: operation.map(str::to_owned),
                variables: true,
            })),
            ..Draft::default()
        };
        let outgoing = draft.outgoing().unwrap();
        let state = end(&mut client.send(outgoing, trusted())).await;
        let SendState::Done(answer) = state else {
            panic!("{state:?}");
        };
        let said = text(&answer);
        let read = serde_json::from_str::<Value>(&said);
        (answer.head.status, read.unwrap_or(Value::String(said)))
    };
    let two = "query One($id: ID!) { order(id: $id) { customer units } }\n\
               query All { orders(status: SENT) { id } }";
    for method in ["GET", "POST"] {
        let (status, said) = ask(method, two, json!({ "id": "1" }), Some("One")).await;
        assert_eq!(status, 200, "{method} {said}");
        let ada = json!({ "data": { "order": { "customer": "Ada", "units": 2 } } });
        assert_eq!(said, ada, "{method}");
    }
    let add = "mutation Add($order: NewOrder!) { addOrder(order: $order) { id units } }";
    let customer = "Zoë \"the {{first}}\"";
    let order = json!({ "order": { "customer": customer, "units": 4 } });
    // Its braces are no variable of an environment: said so, they go as they are.
    let mut draft = Draft {
        method: "POST".into(),
        address: format!("{CLEAR}/graphql"),
        ..Draft::default()
    };
    draft.body = Some(Body::Graphql(GraphQl {
        document: GraphQlDocument::Query { query: add.into() },
        query_variables: Some(order.to_string()),
        operation: None,
        variables: false,
    }));
    let state = end(&mut client.send(draft.outgoing().unwrap(), trusted())).await;
    let SendState::Done(answer) = state else {
        panic!("{state:?}");
    };
    let said: Value = serde_json::from_str(&text(&answer)).unwrap();
    assert_eq!(said["data"]["addOrder"]["units"], 4, "{said}");
    let id = &said["data"]["addOrder"]["id"];
    let one = "query($id: ID!) { order(id: $id) { customer } }";
    let (_, said) = ask("POST", one, json!({ "id": id }), None).await;
    assert_eq!(said["data"]["order"]["customer"], customer, "{said}");
    let (status, _) = ask("GET", add, json!({ "order": { "customer": "x" } }), None).await;
    assert_eq!(status, 405, "by GET, the server runs no mutation");
}

/// API-7's "done when": exactly once, when the connection it goes by dies.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_request_arrives_once_when_its_kept_connection_dies() {
    for server in [CLEAR, SECURE, SECURE_OLD] {
        let client = Client::new();
        let name = unique("reused");
        let address = format!("{server}/cut/reused?id={name}");
        answer(&client, &address).await;
        let failure = failure(&client, &address).await;
        assert_eq!(failure.error.phase, Phase::Wait);
        assert_eq!(failure.error.arrival, Arrival::Maybe);
        assert!(failure.timings.tcp.is_none(), "it went by the kept one");
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(seen(server, &name).await, 2, "{server}");

        for path in ["connection", "stream"] {
            let name = unique(path);
            let address = format!("{server}/cut/{path}?id={name}");
            let failure = self::failure(&client, &address).await;
            assert_eq!(failure.error.arrival, Arrival::Maybe);
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!(seen(server, &name).await, 1, "{server}/cut/{path}");
        }

        // One that closes while nobody uses it is not used, and the request arrives once too.
        let name = unique("afterwards");
        let address = format!("{server}/cut/afterwards?id={name}");
        answer(&client, &address).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        answer(&client, &address).await;
        assert_eq!(seen(server, &name).await, 2, "{server}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn slowness_is_told_by_part_and_a_cut_by_its_phase() {
    for server in [CLEAR, SECURE, SECURE_OLD] {
        let client = Client::new();
        let times = answer(&client, &format!("{server}/slow/headers?ms=500"))
            .await
            .timings;
        assert!(times.wait.unwrap() >= Duration::from_millis(480));
        assert!(times.download.unwrap() < Duration::from_millis(300));
        let times = answer(&client, &format!("{server}/slow/body?ms=100"))
            .await
            .timings;
        assert!(times.download.unwrap() >= Duration::from_millis(380));
        assert!(times.wait.unwrap() < Duration::from_millis(300));
        for path in ["body", "chunked"] {
            let failure = failure(&client, &format!("{server}/cut/{path}")).await;
            assert_eq!(failure.error.phase, Phase::Download);
            assert_eq!(failure.error.arrival, Arrival::Yes);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_server_that_asks_for_a_client_certificate_says_so() {
    // Many times: how the server closes races with what it says.
    for _ in 0..20 {
        let failure = failure(&Client::new(), "https://127.0.0.1:24404/echo").await;
        assert!(
            matches!(
                failure.error.problem,
                SendProblem::Tls {
                    reason: TlsProblem::ClientCertificate,
                    ..
                }
            ),
            "{failure:?}"
        );
        assert_eq!(failure.error.phase, Phase::Tls);
        assert_eq!(failure.error.arrival, Arrival::No);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_client_certificate_opens_a_server_that_asks_for_it() {
    let chain = vec![CertificateDer::from_pem_file(keys().join("client.pem")).unwrap()];
    let key = PrivateKeyDer::from_pem_file(keys().join("client-key.pem")).unwrap();
    let mut terms = trusted();
    terms.tls.identity = Some(ClientIdentity::new(chain, key).unwrap());
    match fetch(&Client::new(), "https://127.0.0.1:24404/echo", terms).await {
        SendState::Done(answer) => assert_eq!(answer.head.status, 200),
        other => panic!("{other:?}"),
    }
}

/// As a person has it: their environment names the files, and they type the password.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_client_certificate_with_a_password_opens_a_server_that_asks_for_it() {
    let personal = tempfile::tempdir().unwrap();
    let environments = personal.path().join("environments");
    std::fs::create_dir(&environments).unwrap();
    let at = |file: &str| keys().join(file).display().to_string();
    for (certificate, key) in [
        ("client.pfx", "client.pfx"),
        ("client.pem", "client-locked.pem"),
    ] {
        let says = format!(
            "schema_version = 1\n[tls]\nauthorities = ['{}']\nclient_certificate = '{}'\n\
             client_key = '{}'",
            at("ca.pem"),
            at(certificate),
            at(key),
        );
        std::fs::write(environments.join("e.toml"), says).unwrap();
        let unsent = || Unsent {
            draft: Draft {
                method: "GET".into(),
                address: "https://127.0.0.1:24404/echo".into(),
                ..Draft::default()
            },
            given: None,
            environment: Some(
                EnvironmentsFolder::personal(personal.path())
                    .open("e")
                    .unwrap(),
            ),
            request: RequestOf::New,
            proxy: PersonsProxy::directly(),
            trusted: None,
        };
        let typed = |password: &str| {
            let sources = SecretSources::system();
            let Step::AskSecrets(asked) = unsent().prepare(&sources).unwrap() else {
                panic!("{key} has a password");
            };
            let secret = TypedSecret {
                name: asked.asked()[0].name.clone(),
                secret: Secret::new(password),
                keep: false,
            };
            asked.typed(vec![secret], &sources)
        };
        let wrong = typed("hunter3");
        assert!(
            matches!(
                wrong,
                Err(NotSent::TlsFile {
                    problem: TlsFileProblem::WrongPassword,
                    ..
                })
            ),
            "{wrong:?}"
        );
        let Step::Ready(ready) = typed("hunter2").unwrap() else {
            panic!("nothing else is asked");
        };
        let (mut sending, _) = ready.send(&Client::new());
        match end(&mut sending).await {
            SendState::Done(answer) => {
                let said: Value = serde_json::from_str(&text(&answer)).unwrap();
                assert_eq!(said["client_certificate"], "SpelaionAPI test client");
            }
            other => panic!("{certificate}: {other:?}"),
        }
    }
}

/// Its authority is nobody's: only who says that it is not verified gets to it.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_server_of_nobody_is_reached_only_without_verifying_it() {
    let address = format!("{SECURE}/echo");
    let state = fetch(&Client::new(), &address, Terms::default()).await;
    assert!(matches!(state, SendState::Failed(_)), "{state:?}");
    let mut terms = Terms::default();
    terms.tls.unverified = true;
    let state = fetch(&Client::new(), &address, terms).await;
    assert!(matches!(state, SendState::Done(_)), "{state:?}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_server_that_never_says_anything_runs_out_of_time() {
    let mut terms = trusted();
    terms.limits.connect = Duration::from_millis(400);
    let state = fetch(&Client::new(), "https://127.0.0.1:24405/", terms).await;
    assert!(
        matches!(&state, SendState::Failed(failure)
            if failure.error.phase == Phase::Tls
                && matches!(failure.error.problem, SendProblem::TimedOut { .. })),
        "{state:?}"
    );
}

/// By HTTP/2 only that send ends: the next one goes by the same connection.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn cancelling_leaves_an_http2_connection_open() {
    let client = Client::new();
    answer(&client, &format!("{SECURE}/echo")).await;
    let name = unique("cancelled");
    let address = format!("{SECURE}/slow/headers?ms=20000&id={name}");
    let mut sending = client.send(get(&address), trusted());
    until("it is waiting", || {
        matches!(sending.state(), SendState::Waiting)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    sending.cancel();
    assert!(matches!(end(&mut sending).await, SendState::Cancelled));
    let times = answer(&client, &format!("{SECURE}/echo")).await.timings;
    assert_eq!((times.tcp, times.tls), (None, None));
    assert_eq!(seen(SECURE, &name).await, 1);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_body_is_read_out_of_its_encoding() {
    let client = Client::new();
    let plain = answer(&client, &format!("{SECURE}/compressed/identity")).await;
    for encoding in ["gzip", "br", "zstd"] {
        let encoded = answer(&client, &format!("{SECURE}/compressed/{encoding}")).await;
        assert_eq!(text(&encoded), text(&plain), "{encoding}");
        assert_ne!(encoded.received, encoded.body.len(), "{encoding}");
    }
}
