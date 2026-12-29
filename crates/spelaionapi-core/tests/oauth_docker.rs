//! OAuth 2.0 against the server of `testing/docker`, which is not ours (Ory Hydra): it checks the
//! code, PKCE, the redirect and who the client is by its own reading of the RFCs. No browser is
//! opened: what a person would do there is done here. They are ignored unless they are asked for:
//!
//! ```sh
//! docker compose -f testing/docker/compose.yaml up -d --build --wait
//! cargo test -p spelaionapi-core --test oauth_docker -- --ignored
//! ```

mod servers;

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use servers::{end, text};
use spelaionapi_core::collections::{Auth, Body, Content, Oauth2, Row};
use spelaionapi_core::send::{
    Answer, AskedWith, Browser, Client, Draft, SendProblem, SendState, TokenProblem,
};
use url::Url;

const PUBLIC: &str = "http://127.0.0.1:24431";
const ADMIN: &str = "http://127.0.0.1:24432";
/// Says what reached it.
const API: &str = "http://127.0.0.1:24401/echo";
/// With what a form writes in another way.
const SECRET: &str = "s3cr3t of the:client/+&=";

async fn done(client: &Client, draft: Draft) -> Arc<Answer> {
    match sent(client, draft).await {
        SendState::Done(answer) => answer,
        other => panic!("{other:?}"),
    }
}

async fn sent(client: &Client, draft: Draft) -> SendState {
    let mut sending = client.send(draft.outgoing().unwrap(), Default::default());
    end(&mut sending).await
}

/// Asks who administers the server.
async fn admin(method: &str, path: &str, body: Option<Body>) -> Value {
    let draft = Draft {
        method: method.into(),
        address: format!("{ADMIN}{path}"),
        body,
        ..Draft::default()
    };
    let answer = done(&Client::new(), draft).await;
    let said = text(&answer);
    assert!(
        matches!(answer.head.status, 200 | 201),
        "{method} {path}: {} {said}",
        answer.head.status
    );
    serde_json::from_str(&said).unwrap()
}

fn as_json(value: &Value) -> Option<Body> {
    Some(Body::Json(Content::Text {
        text: value.to_string(),
        variables: false,
    }))
}

/// A client of its own, whose tokens are good for so many seconds. Without a secret it is a
/// public one. The server says what it is known by.
async fn a_client(secret: Option<&str>, seconds: u32) -> String {
    let method = if secret.is_some() {
        "client_secret_basic"
    } else {
        "none"
    };
    let mut says = json!({
        "grant_types": ["client_credentials", "authorization_code", "refresh_token"],
        "response_types": ["code"],
        "scope": "orders:read offline_access",
        // With no port: any is good (RFC 8252, 7.3).
        "redirect_uris": ["http://127.0.0.1/callback"],
        "token_endpoint_auth_method": method,
    });
    if let Some(secret) = secret {
        says["client_secret"] = secret.into();
    }
    let made = admin("POST", "/admin/clients", as_json(&says)).await;
    let id = made["client_id"].as_str().unwrap().to_owned();
    let last = format!("{seconds}s");
    let lifespans = json!({
        "client_credentials_grant_access_token_lifespan": last,
        "authorization_code_grant_access_token_lifespan": last,
        "refresh_token_grant_access_token_lifespan": last,
    });
    let path = format!("/admin/clients/{id}/lifespans");
    admin("PUT", &path, as_json(&lifespans)).await;
    id
}

/// The token that the API was sent, once its server says that it is good, and for this client.
async fn token_in(answer: &Answer, client: &str) -> String {
    let said: Value = serde_json::from_str(&text(answer)).unwrap();
    let header = &said["headers"]["Authorization"];
    let sent = header[0].as_str().unwrap_or_else(|| panic!("{said}"));
    assert_eq!(header.as_array().unwrap().len(), 1, "{said}");
    let token = sent.strip_prefix("Bearer ").unwrap().to_owned();
    let form = Body::Form {
        fields: vec![Row::new("token", token.clone())],
    };
    let known = admin("POST", "/admin/oauth2/introspect", Some(form)).await;
    assert_eq!(known["active"], true, "{known}");
    assert_eq!(known["client_id"], client, "{known}");
    token
}

fn asks(oauth: Oauth2) -> Draft {
    Draft {
        method: "GET".into(),
        address: API.into(),
        auth: Some(Auth::Oauth2(oauth)),
        ..Draft::default()
    }
}

fn of_a_program(id: &str, secret: &str) -> Draft {
    asks(Oauth2::ClientCredentials {
        token_url: format!("{PUBLIC}/oauth2/token"),
        client_id: id.into(),
        client_secret: secret.into(),
        scope: Some("orders:read".into()),
    })
}

fn of_a_person(id: &str, secret: Option<&str>) -> Draft {
    asks(Oauth2::AuthorizationCode {
        authorization_url: format!("{PUBLIC}/oauth2/auth"),
        token_url: format!("{PUBLIC}/oauth2/token"),
        client_id: id.into(),
        client_secret: secret.map(Into::into),
        scope: Some("orders:read offline_access".into()),
        redirect_url: None,
    })
}

/// What a person does in the browser, which is not opened.
#[derive(Clone, Copy)]
enum Does {
    SaysYes,
    SaysNo,
    /// Something changes the page that is opened: PKCE is taken out of it.
    LosesTheProof,
}

struct Person {
    does: Does,
    opened: Arc<AtomicUsize>,
    /// The page that they end in, by its status.
    ends: Arc<Mutex<Vec<u16>>>,
}

impl Person {
    fn who(does: Does) -> Arc<Self> {
        Arc::new(Self {
            does,
            opened: Arc::default(),
            ends: Arc::default(),
        })
    }

    fn times(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }
}

impl Browser for Person {
    fn open(&self, address: &str) -> io::Result<()> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        let (does, ends) = (self.does, self.ends.clone());
        let mut address = Url::parse(address).unwrap();
        if matches!(does, Does::LosesTheProof) {
            let kept: Vec<(String, String)> = address
                .query_pairs()
                .filter(|(name, _)| !name.starts_with("code_challenge"))
                .map(|(name, value)| (name.into_owned(), value.into_owned()))
                .collect();
            address.query_pairs_mut().clear().extend_pairs(kept);
        }
        tokio::spawn(async move {
            let status = visit(address, does).await;
            ends.lock().unwrap().push(status);
        });
        Ok(())
    }
}

/// Goes from page to page as a browser does, with its cookies, up to one that is not a redirect.
async fn visit(first: Url, does: Does) -> u16 {
    let mut cookies: Vec<(String, String)> = Vec::new();
    let mut address = first;
    for _ in 0..12 {
        // The two pages that this server has not: it is asked for the person's word on each.
        let page = ["login", "consent"]
            .into_iter()
            .find(|page| address.as_str().starts_with(&format!("{ADMIN}/{page}?")));
        if let Some(page) = page {
            address = answered(page, &address, does).await;
            continue;
        }
        let written: Vec<String> = cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        let mut draft = Draft {
            method: "GET".into(),
            address: address.to_string(),
            ..Draft::default()
        };
        if !written.is_empty() {
            draft.headers = vec![Row::new("Cookie", written.join("; "))];
        }
        draft.options.follow_redirects = Some(false);
        let answer = done(&Client::new(), draft).await;
        let mut to = None;
        for (name, value) in &answer.head.headers {
            if name.eq_ignore_ascii_case("location") {
                to = Some(address.join(value).unwrap());
            } else if name.eq_ignore_ascii_case("set-cookie") {
                let pair = value.split(';').next().unwrap();
                let (name, value) = pair.split_once('=').unwrap();
                cookies.retain(|(own, _)| own != name);
                cookies.push((name.to_owned(), value.to_owned()));
            }
        }
        match to {
            Some(to) => address = to,
            None => return answer.head.status,
        }
    }
    panic!("it goes on and on: {address}");
}

/// What the person says in `page`, and where they are sent then.
async fn answered(page: &str, address: &Url, does: Does) -> Url {
    let name = format!("{page}_challenge");
    let challenge = address.query_pairs().find(|(own, _)| *own == name);
    let (_, challenge) = challenge.unwrap_or_else(|| panic!("{address}"));
    let (verb, says) = match (does, page) {
        (Does::SaysNo, _) => (
            "reject",
            json!({"error": "access_denied", "error_description": "They said no"}),
        ),
        (Does::SaysYes | Does::LosesTheProof, "login") => ("accept", json!({"subject": "ana"})),
        (Does::SaysYes | Does::LosesTheProof, _) => (
            "accept",
            json!({"grant_scope": ["orders:read", "offline_access"]}),
        ),
    };
    let mut path = Url::parse(ADMIN).unwrap();
    path.set_path(&format!("/admin/oauth2/auth/requests/{page}/{verb}"));
    path.query_pairs_mut().append_pair(&name, &challenge);
    let path = path.as_str().strip_prefix(ADMIN).unwrap().to_owned();
    let said = admin("PUT", &path, as_json(&says)).await;
    Url::parse(said["redirect_to"].as_str().unwrap()).unwrap()
}

fn problem(state: SendState) -> TokenProblem {
    match state {
        SendState::Failed(failure) => match &failure.error.problem {
            SendProblem::Token { problem, .. } => problem.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_program_gets_a_token_that_its_server_knows() {
    let id = a_client(Some(SECRET), 3600).await;
    let client = Client::new();
    let first = done(&client, of_a_program(&id, SECRET)).await;
    assert_eq!(first.tokens.len(), 1);
    assert_eq!(
        (first.tokens[0].with, first.tokens[0].given),
        (AskedWith::Client, true)
    );
    let token = token_in(&first, &id).await;

    let second = done(&client, of_a_program(&id, SECRET)).await;
    assert!(second.tokens.is_empty(), "{:?}", second.tokens);
    assert_eq!(token_in(&second, &id).await, token);

    let refused = problem(sent(&client, of_a_program(&id, "another")).await);
    assert!(
        matches!(&refused, TokenProblem::Refused { error, .. } if error == "invalid_client"),
        "{refused:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn a_person_says_yes_once_and_their_token_is_renewed() {
    for secret in [None, Some(SECRET)] {
        // It is over before the next send: a token is not used in its last seconds.
        let id = a_client(secret, 8).await;
        let person = Person::who(Does::SaysYes);
        let client = Client::with_browser(person.clone());
        let first = done(&client, of_a_person(&id, secret)).await;
        assert_eq!(first.tokens.len(), 1);
        assert_eq!(
            (first.tokens[0].with, first.tokens[0].given),
            (AskedWith::Code, true)
        );
        let before = token_in(&first, &id).await;

        let mut last = before.clone();
        for _ in 0..2 {
            // What renews the token is good once: each time it is the one that came last.
            let next = done(&client, of_a_person(&id, secret)).await;
            let with: Vec<_> = next
                .tokens
                .iter()
                .map(|one| (one.with, one.given))
                .collect();
            assert_eq!(with, [(AskedWith::Refresh, true)]);
            let token = token_in(&next, &id).await;
            assert_ne!(token, last);
            last = token;
        }
        assert_eq!(person.times(), 1, "they were asked again");
        servers::until("the page that the browser ends in", || {
            person.ends.lock().unwrap().as_slice() == [200]
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/docker"]
async fn no_token_comes_of_a_no_nor_of_a_page_without_its_proof() {
    let id = a_client(None, 3600).await;
    for (does, said) in [
        (Does::SaysNo, "access_denied"),
        (Does::LosesTheProof, "invalid_request"),
    ] {
        let client = Client::with_browser(Person::who(does));
        let state = tokio::time::timeout(
            Duration::from_secs(60),
            sent(&client, of_a_person(&id, None)),
        );
        let refused = problem(state.await.expect("it waits for ever"));
        assert!(
            matches!(&refused, TokenProblem::Denied { error, .. } if error == said),
            "{refused:?}"
        );
    }
}
