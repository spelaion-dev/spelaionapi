//! What is asked of the server of tokens, and what it answers. It is a request as any other, by
//! the same way, but nothing of the environment goes with it: no cookie, and no connection that
//! was open. An answer that points somewhere else is followed never: it would take the client's
//! secret, the code or the token that renews others.

use std::sync::Arc;
use std::time::Duration;

use hyper::Response;
use hyper::body::Incoming;
use serde_json::{Map, Value};
use spelaion_files::{Secret, is_hidden_char};
use url::form_urlencoded;

use super::kept::Given;
use super::needed::NeededToken;
use super::problem::TokenProblem;
use super::{AskedToken, AskedWith};
use crate::known_secrets::KnownSecrets;
use crate::send::auth_secret::basic;
use crate::send::error::{SendProblem, chain};
use crate::send::idle::Key;
use crate::send::lifecycle::{Lifecycle, Phase};
use crate::send::outgoing::Outgoing;
use crate::send::receive::next;
use crate::send::sent_secrets::SentSecrets;
use crate::send::{Deadline, NotAnswered, Shared, Terms, ask, connect};

/// The most that an answer with a token is.
const MOST: usize = 256 * 1024;

/// The most that is told of what a server says of an error, in letters.
const MOST_TOLD: usize = 300;

/// A token that says that it lasts longer lasts this.
const LONGEST: Duration = Duration::from_secs(10 * 365 * 24 * 60 * 60);

/// Whoever asks: the send, with what it goes by.
#[derive(Clone, Copy)]
pub(super) struct Asker<'a> {
    pub shared: &'a Shared,
    pub needed: &'a NeededToken,
    pub terms: &'a Terms,
    pub whole: Option<Deadline>,
    pub sent: &'a SentSecrets,
    pub lifecycle: &'a Arc<Lifecycle>,
}

/// What a token is asked for with.
pub(super) enum With<'a> {
    Client,
    Refresh(&'a Secret),
    Code {
        code: &'a str,
        verifier: &'a str,
        /// Where the browser came back, letter by letter.
        redirect: &'a str,
    },
}

impl Asker<'_> {
    /// What a server said, as it can be shown: without what it was sent, which some repeat, and
    /// with nothing that draws.
    pub fn told(&self, said: &str) -> String {
        let mut known = KnownSecrets::default();
        self.sent.add_to(&mut known);
        let said = known.out_of(said);
        let plain = |c: char| if is_hidden_char(c) { ' ' } else { c };
        let mut told: String = said.chars().take(MOST_TOLD).map(plain).collect();
        if said.chars().nth(MOST_TOLD).is_some() {
            told.push('…');
        }
        told.trim().to_owned()
    }
}

/// As a form has it: so are the client's name and secret before they are joined (RFC 6749,
/// 2.3.1).
fn in_form(text: &str) -> String {
    form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

/// Asks for a token, once.
pub(super) async fn ask_for(asker: &Asker<'_>, with: With<'_>) -> Result<Given, TokenProblem> {
    let (outgoing, asked_with) = request(asker, with)?;
    let (status, body) = answer_to(asker, &outgoing).await.map_err(not_asked)?;
    let given = read(asker, status, &body);
    asker.lifecycle.asked_token(AskedToken {
        to: asker.needed.to(),
        with: asked_with,
        given: given.is_ok(),
    });
    given
}

/// What is sent to the server of tokens (RFC 6749, 4.1.3, 4.4.2 and 6).
fn request(asker: &Asker<'_>, with: With<'_>) -> Result<(Outgoing, AskedWith), TokenProblem> {
    let Asker { needed, sent, .. } = *asker;
    let mut form = form_urlencoded::Serializer::new(String::new());
    let asked_with = match with {
        With::Client => {
            form.append_pair("grant_type", "client_credentials");
            if let Some(scope) = &needed.scope {
                form.append_pair("scope", scope);
            }
            AskedWith::Client
        }
        // Without a scope, it is the same as before.
        With::Refresh(token) => {
            sent.note_whole(token.expose());
            form.append_pair("grant_type", "refresh_token");
            form.append_pair("refresh_token", token.expose());
            AskedWith::Refresh
        }
        // The scope was said when the browser was opened.
        With::Code {
            code,
            verifier,
            redirect,
        } => {
            sent.note_whole(code);
            sent.note_whole(verifier);
            form.append_pair("grant_type", "authorization_code");
            form.append_pair("code", code);
            form.append_pair("redirect_uri", redirect);
            form.append_pair("code_verifier", verifier);
            AskedWith::Code
        }
    };
    let own = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    let mut headers = vec![
        own("Content-Type", "application/x-www-form-urlencoded"),
        own("Accept", "application/json"),
        own("Accept-Encoding", "identity"),
    ];
    match &needed.client_secret {
        Some(secret) => {
            let who = basic(&in_form(&needed.client_id), &in_form(secret.expose()));
            sent.note_whole(secret.expose());
            sent.note_whole(who.trim_start_matches("Basic "));
            headers.push(("Authorization".to_owned(), who));
        }
        None => {
            form.append_pair("client_id", &needed.client_id);
        }
    }
    let outgoing = Outgoing::new("POST", needed.address(), &headers, form.finish())
        .map_err(|_| not_asked(SendProblem::Internal))?;
    Ok((outgoing, asked_with))
}

fn not_asked(problem: SendProblem) -> TokenProblem {
    TokenProblem::NotAsked(Box::new(problem))
}

/// Its status and its body, by a connection that is opened for it.
async fn answer_to(asker: &Asker<'_>, outgoing: &Outgoing) -> Result<(u16, Vec<u8>), SendProblem> {
    let Asker {
        shared,
        needed,
        terms,
        whole,
        lifecycle,
        ..
    } = *asker;
    let key = Key {
        environment: terms.environment.clone(),
        route: terms.route.clone(),
        server: outgoing.server.clone(),
        tls: needed.tls.clone(),
    };
    let mut connection = connect(shared, &key, terms.limits.connect, whole, lifecycle)
        .await
        .map_err(|error| error.problem)?;
    let (response, _) = ask(&mut connection, outgoing, None, whole, lifecycle)
        .await
        .map_err(|error| match error {
            NotAnswered::GivenBack(error) | NotAnswered::Failed(error) => error.problem,
        })?;
    let status = response.status().as_u16();
    let read = Deadline::hold(whole, lifecycle, body_of(response)).await;
    let body = read.map_err(|passed| passed.error(Phase::Token).problem)??;
    Ok((status, body))
}

/// A body that is longer than any with a token is cut, and then it says none.
async fn body_of(response: Response<Incoming>) -> Result<Vec<u8>, SendProblem> {
    let mut incoming = response.into_body();
    let mut body = Vec::new();
    while let Some(piece) = next(&mut incoming).await {
        let piece = piece.map_err(|error| SendProblem::Lost {
            detail: chain(&error),
        })?;
        body.extend_from_slice(&piece);
        if body.len() > MOST {
            body.clear();
            break;
        }
    }
    Ok(body)
}

/// Whether a token can be sent as it is, in a header (RFC 6750, 2.1).
fn can_be_sent(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_graphic())
}

/// What the server of tokens says (RFC 6749, 5). Some say an error with a 200.
fn read(asker: &Asker<'_>, status: u16, body: &[u8]) -> Result<Given, TokenProblem> {
    let not_one = TokenProblem::NotAnAnswer { status };
    let Ok(says) = serde_json::from_slice::<Map<String, Value>>(body) else {
        return Err(not_one);
    };
    let text = |name: &str| says.get(name).and_then(Value::as_str);
    // Before anything that it says is told: it may repeat them, and so may what it is asked next.
    let tokens = [text("access_token"), text("refresh_token")];
    for token in tokens.into_iter().flatten() {
        asker.sent.note_whole(token);
    }
    if let Some(error) = text("error").filter(|error| !error.is_empty()) {
        return Err(TokenProblem::Refused {
            error: asker.told(error),
            description: asker.told(text("error_description").unwrap_or_default()),
        });
    }
    if !(200..300).contains(&status) {
        return Err(not_one);
    }
    let Some(access) = text("access_token").filter(|token| can_be_sent(token)) else {
        return Err(not_one);
    };
    if let Some(kind) = text("token_type")
        && !kind.eq_ignore_ascii_case("bearer")
    {
        let kind = asker.told(kind);
        return Err(TokenProblem::NotBearer { kind });
    }
    let seconds = says.get("expires_in").and_then(|lasts| match lasts {
        Value::Number(seconds) => seconds.as_f64(),
        // Some write it so.
        Value::String(seconds) => seconds.trim().parse().ok(),
        Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => None,
    });
    let lasts = seconds.map(|seconds| {
        let seconds = seconds.clamp(0.0, LONGEST.as_secs_f64());
        Duration::try_from_secs_f64(seconds).unwrap_or_default()
    });
    Ok(Given {
        access: Secret::new(access),
        refresh: text("refresh_token")
            .filter(|token| !token.is_empty())
            .map(Secret::new),
        lasts,
        is_renewed: false,
    })
}
