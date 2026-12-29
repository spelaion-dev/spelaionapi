//! The OAuth 2.0 token that a request goes with (docs/oauth2.md): asked for inside the send that
//! a person made, once, and kept only in memory. Kept apart so that a change here needs a person
//! (`.github/CODEOWNERS`).
//!
//! - `needed`: what a request says of its token, with nothing left to replace.
//! - `kept`: the tokens that there are, each for what it was asked for with.
//! - `asking`: what is asked of the server of tokens, and what it answers.
//! - `proof`: `state` and PKCE, which say that an answer is of this send.
//! - `login`: what the browser opens, and what it comes back with.
//! - `callback`: where it comes back to, on this computer.

mod asking;
mod callback;
mod kept;
mod login;
mod needed;
mod problem;
mod proof;

use std::sync::Arc;
use std::time::SystemTime;

use hyper::header::HeaderValue;
use serde::{Deserialize, Serialize};
use spelaion_files::Secret;

use super::error::SendError;
use super::lifecycle::Lifecycle;
use super::sent_secrets::SentSecrets;
use super::{Deadline, Shared, Terms};
use asking::{Asker, With, ask_for};
pub(super) use kept::Tokens;
use kept::{Given, Place};
pub use login::Browser;
use needed::Way;
pub(crate) use needed::{NeededToken, Who};
pub use problem::TokenProblem;

/// What is being done to get the token of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenStep {
    /// Another send is getting the same one, and this one waits for it.
    Another,
    /// The person says yes or no in their browser.
    Browser,
    /// The server of tokens is asked.
    Asking,
}

impl TokenStep {
    /// Whether it lasts as long as a person takes, which no limit counts.
    pub(super) fn is_of_the_person(self) -> bool {
        match self {
            Self::Another | Self::Browser => true,
            Self::Asking => false,
        }
    }
}

/// A token that was asked for in a send: another request, which went before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedToken {
    /// `https://login.test`.
    pub to: String,
    pub with: AskedWith,
    /// Whether the server gave one.
    pub given: bool,
}

/// What a token was asked for with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AskedWith {
    /// What the client is known by, alone.
    Client,
    /// The code that the browser came back with.
    Code,
    /// The token that renews others.
    Refresh,
}

/// The `Authorization` that a request goes with: of a token that there was, or of one that is
/// asked for now.
pub(super) async fn token_for(
    shared: &Shared,
    needed: &NeededToken,
    terms: &Terms,
    whole: Option<Deadline>,
    sent: &SentSecrets,
    lifecycle: &Arc<Lifecycle>,
) -> Result<HeaderValue, SendError> {
    let place = shared.tokens.place(&terms.environment, needed);
    if let Some(access) = place.access(SystemTime::now()) {
        return written(&place, &access, needed, sent);
    }
    let failures = place.failures();
    // One at a time: two sends would open two pages, and what renews a token is often good only
    // once.
    let _turn = match place.turn.clone().try_acquire_owned() {
        Ok(turn) => Some(turn),
        Err(_) => {
            lifecycle.authorizing(TokenStep::Another, needed.to());
            place.turn.clone().acquire_owned().await.ok()
        }
    };
    let access = match place.access(SystemTime::now()) {
        // Whoever had the turn left it.
        Some(access) => access,
        None => {
            // They were told no, or nobody came, and it was for this one too: another page that
            // opens by itself would ask the same again.
            if let Some(problem) = place.failed_since(failures) {
                return Err(needed.failed(problem));
            }
            lifecycle.authorizing(TokenStep::Asking, needed.to());
            let asker = Asker {
                shared,
                needed,
                terms,
                whole,
                sent,
                lifecycle,
            };
            let given = ask(&asker, &place).await.map_err(|problem| {
                place.fail(&problem);
                needed.failed(problem)
            })?;
            let access = given.access.clone();
            place.keep(given, SystemTime::now());
            access
        }
    };
    lifecycle.authorized();
    written(&place, &access, needed, sent)
}

/// Asks for a token: with what renews the one before, if there is, and otherwise as the first
/// time.
async fn ask(asker: &Asker<'_>, place: &Place) -> Result<Given, TokenProblem> {
    if let Some(refresh) = place.refresh() {
        match ask_for(asker, With::Refresh(&refresh)).await {
            Ok(given) => return Ok(given.renewed(refresh)),
            Err(problem) => {
                // Otherwise it would fail for ever.
                if !problem.is_for_now() {
                    place.forget();
                }
                // It is over: the person is asked again.
                if !problem.is_over() {
                    return Err(problem);
                }
            }
        }
    }
    match asker.needed.way() {
        Way::ClientCredentials => {
            let given = ask_for(asker, With::Client).await?;
            // What asks for one can ask for another: nothing else is kept (RFC 6749, 4.4.3).
            Ok(Given {
                refresh: None,
                ..given
            })
        }
        Way::AuthorizationCode {
            address,
            by,
            redirect,
        } => login::with_browser(asker, address, by, redirect).await,
    }
}

fn written(
    place: &Place,
    access: &Secret,
    needed: &NeededToken,
    sent: &SentSecrets,
) -> Result<HeaderValue, SendError> {
    sent.note_whole(access.expose());
    // It does not go with it, but who gave them can be the one that answers, and say both.
    if let Some(refresh) = place.refresh() {
        sent.note_whole(refresh.expose());
    }
    let mut value = HeaderValue::from_str(&format!("Bearer {}", access.expose()))
        .map_err(|_| needed.failed(TokenProblem::NotAnAnswer { status: 200 }))?;
    // By HTTP/2 it is not kept in what both sides remember of the headers.
    value.set_sensitive(true);
    Ok(value)
}
