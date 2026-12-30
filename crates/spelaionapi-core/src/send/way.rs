//! Which way a request goes: by the network profile of its environment, by the person's proxy, or
//! directly. It is decided for each request, also for the ones that an answer points to.

use serde::{Deserialize, Serialize};

use super::error::{Limit, SendError, SendProblem};
use super::lifecycle::{ConnectPhase, Lifecycle, Phase};
use super::outgoing::Outgoing;
use super::route::Route;
use super::{Deadline, Passed, Terms};
use crate::proxy::{Found, ProxyFor, ProxyProblem, ProxySource, ProxyTerms, ProxyType};

/// Which way a request went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Way {
    Directly,
    /// By the network profile of its environment.
    Profile {
        name: String,
    },
    Proxy {
        kind: ProxyType,
        host: String,
        port: u16,
        from: ProxySource,
    },
}

impl Way {
    pub(crate) fn each_text(&mut self, change: &mut dyn FnMut(&mut String)) {
        match self {
            Self::Directly => {}
            Self::Profile { name: text } | Self::Proxy { host: text, .. } => change(text),
        }
    }
}

/// The way of `outgoing`; `None`, directly.
///
/// An environment that names a network profile goes by it, whatever the person's proxy is: that
/// one is not even looked for.
pub(super) async fn find(
    terms: &Terms,
    outgoing: &Outgoing,
    within: Option<Deadline>,
    lifecycle: &Lifecycle,
) -> Result<Option<Route>, SendError> {
    // The one before may have gone another way.
    lifecycle.goes(None);
    let route = match (&terms.route, &terms.proxy) {
        (Some(route), _) => Some(route.clone()),
        (None, Some(proxy)) => by_proxy(proxy, outgoing, within, lifecycle).await?,
        (None, None) => None,
    };
    let way = route.as_ref().map_or(Way::Directly, Route::way);
    lifecycle.goes(Some(way));
    Ok(route)
}

async fn by_proxy(
    proxy: &ProxyTerms,
    outgoing: &Outgoing,
    within: Option<Deadline>,
    lifecycle: &Lifecycle,
) -> Result<Option<Route>, SendError> {
    let failed = |problem| SendError::new(Phase::Route, problem);
    let to = ProxyFor::of(outgoing);
    match proxy.find(&to) {
        Ok(Found::Way(route)) => return Ok(route),
        Ok(Found::SystemSays) => {}
        Err(problem) => return Err(failed(SendProblem::Proxy(problem))),
    }
    // The system may have to look for it in the network, and to run what it finds.
    lifecycle.connecting(ConnectPhase::Route);
    let proxy = proxy.clone();
    let asking = tokio::task::spawn_blocking(move || proxy.ask_system(&to));
    let found = Deadline::hold(within, lifecycle, asking).await;
    let found = found.map_err(|passed| {
        let Passed(Deadline { limit, after, .. }) = passed;
        match limit {
            // Of the server it would say that it does not take the connection, and nobody has called
            // it yet.
            Limit::Connect => {
                let detail = format!("it did not say it in {after:?}");
                failed(SendProblem::Proxy(ProxyProblem::NotRead { detail }))
            }
            Limit::Whole => passed.error(Phase::Route),
        }
    })?;
    lifecycle.looked();
    found
        // It panicked.
        .map_err(|_| failed(SendProblem::Internal))?
        .map_err(|problem| failed(SendProblem::Proxy(problem)))
}
