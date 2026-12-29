//! The person says yes in their browser (RFC 6749, 4.1, and RFC 8252): it is opened because they
//! sent a request that needs it, and what it comes back with is worth a token only with what is
//! known here.

use std::io;
use std::time::Duration;

use url::Url;

use super::asking::{Asker, With, ask_for};
use super::callback::{Callback, NoCode};
use super::kept::Given;
use super::needed::Who;
use super::problem::TokenProblem;
use super::proof::Proof;
use super::{Lifecycle, TokenStep};
use crate::collections::RedirectUrl;
use crate::send::error::SendProblem;

/// How long a person has to come back from the browser. What is open for them is closed then.
const TO_COME_BACK: Duration = Duration::from_secs(10 * 60);

/// What opens a page in the person's browser. The core opens none by itself: whoever makes a
/// `Client` says how, and with no one to do it a send that needs it fails.
pub trait Browser: Send + Sync {
    /// Opens `address`, which is `http` or `https`, and does not wait for the page.
    fn open(&self, address: &str) -> io::Result<()>;
}

/// What the browser opens: `address` with what each time adds to it.
fn asked_page(asker: &Asker<'_>, address: &str, redirect: &str, proof: &Proof) -> Option<String> {
    let mut url = Url::parse(address).ok()?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", &asker.needed.client_id)
            .append_pair("redirect_uri", redirect);
        if let Some(scope) = &asker.needed.scope {
            query.append_pair("scope", scope);
        }
        query
            .append_pair("state", &proof.state)
            .append_pair("code_challenge", &proof.challenge())
            .append_pair("code_challenge_method", "S256");
    }
    Some(url.into())
}

pub(super) async fn with_browser(
    asker: &Asker<'_>,
    address: &str,
    by: &Who,
    redirect: &RedirectUrl,
) -> Result<Given, TokenProblem> {
    let internal = || TokenProblem::NotAsked(Box::new(SendProblem::Internal));
    let proof = Proof::new().ok_or_else(internal)?;
    // Before the browser is opened: it may come back at once.
    let callback = Callback::listen(redirect).await?;
    let redirect = callback.address();
    let page = asked_page(asker, address, &redirect, &proof).ok_or_else(internal)?;
    let by = by.to.clone();
    let lifecycle: &Lifecycle = asker.lifecycle;
    lifecycle.authorizing(TokenStep::Browser, by.clone());
    let Some(browser) = asker.shared.browser.clone() else {
        let detail = "this program opens none".to_owned();
        return Err(TokenProblem::NotOpened { detail });
    };
    let opened = tokio::task::spawn_blocking(move || browser.open(&page)).await;
    opened
        .map_err(|_| internal())?
        .map_err(|error| TokenProblem::NotOpened {
            detail: error.to_string(),
        })?;
    // Once somebody has come back, or nobody has in time, nothing listens any more.
    // The code would go to who gives the token: it can be of that one too, which some servers
    // have apart.
    let issuers = vec![by.clone(), asker.needed.to()];
    let came = tokio::time::timeout(TO_COME_BACK, callback.code(&proof.state, issuers)).await;
    let minutes = u32::try_from(TO_COME_BACK.as_secs() / 60).unwrap_or(u32::MAX);
    let code = came
        .map_err(|_| TokenProblem::NobodyCame { minutes })?
        .map_err(|none| match none {
            NoCode::Denied { error, description } => TokenProblem::Denied {
                by,
                error: asker.told(&error),
                description: asker.told(&description),
            },
            NoCode::OfAnother { issuer } => TokenProblem::OfAnother {
                by,
                issuer: asker.told(&issuer),
            },
        })?;
    lifecycle.authorizing(TokenStep::Asking, asker.needed.to());
    let with = With::Code {
        code: &code,
        verifier: &proof.verifier,
        redirect: &redirect,
    };
    ask_for(asker, with).await
}
