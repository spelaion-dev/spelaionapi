//! Why the way to a server could not be opened, and at which step of it.

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use spelaion_transport::TransportError;

/// A step of the way that failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[error("{step} ({host}): {problem}")]
pub struct RouteError {
    pub step: RouteStep,
    /// Its host, as the network profile has it.
    pub host: String,
    pub problem: RouteProblem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RouteStep {
    Proxy,
    /// An SSH server, from 1.
    Hop(usize),
}

impl fmt::Display for RouteStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Proxy => f.write_str("the proxy"),
            Self::Hop(number) => write!(f, "hop {number}"),
        }
    }
}

/// Nothing gets past the first three: whoever knows why the key is another takes the line out of
/// the file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum RouteProblem {
    #[error(
        "THE SERVER KEY HAS CHANGED! This could be an attack. The one it had is in {}:{line}",
        file.display()
    )]
    KeyChanged { file: PathBuf, line: usize },
    #[error("the server key is revoked in {}:{line}", file.display())]
    KeyRevoked { file: PathBuf, line: usize },
    #[error(
        "the server does not show the post-quantum key it had. This could be an attack. It is in {}:{line}",
        file.display()
    )]
    HybridKeyMissing { file: PathBuf, line: usize },
    #[error("nobody confirmed that it is that server")]
    NotConfirmed,
    #[error("it did not let {user} in (tried: {tried})")]
    NotLetIn { user: String, tried: String },
    #[error("no answer in {} s", after.as_secs_f64())]
    NoAnswer { after: Duration },
    #[error("{detail}")]
    Other { detail: String },
}

impl RouteError {
    pub(super) fn each_text(&mut self, change: &mut dyn FnMut(&mut String)) {
        change(&mut self.host);
        match &mut self.problem {
            RouteProblem::KeyChanged { file, .. }
            | RouteProblem::KeyRevoked { file, .. }
            | RouteProblem::HybridKeyMissing { file, .. } => {
                let mut name = file.display().to_string();
                change(&mut name);
                *file = name.into();
            }
            RouteProblem::NotLetIn { user, tried } => {
                change(user);
                change(tried);
            }
            RouteProblem::Other { detail } => change(detail),
            RouteProblem::NotConfirmed | RouteProblem::NoAnswer { .. } => {}
        }
    }

    /// `at` is the step under way, for what the transport says of none.
    pub(super) fn of(error: TransportError, at: (RouteStep, String)) -> Self {
        use TransportError as Theirs;
        let hop = |hop: usize, host: String, problem| Self {
            step: RouteStep::Hop(hop + 1),
            host,
            problem,
        };
        let other = |detail: String| RouteProblem::Other { detail };
        match error {
            Theirs::HostKeyChanged {
                hop: n,
                host,
                file,
                line,
            } => hop(n, host, RouteProblem::KeyChanged { file, line }),
            Theirs::HostKeyRevoked {
                hop: n,
                host,
                file,
                line,
            } => hop(n, host, RouteProblem::KeyRevoked { file, line }),
            Theirs::HybridHostKeyMissing {
                hop: n,
                host,
                file,
                line,
            } => hop(n, host, RouteProblem::HybridKeyMissing { file, line }),
            Theirs::HostKeyRejected { hop: n, host } => hop(n, host, RouteProblem::NotConfirmed),
            Theirs::Auth {
                hop: n,
                host,
                user,
                tried,
            } => {
                let tried: Vec<String> = tried.iter().map(ToString::to_string).collect();
                let tried = tried.join(", ");
                hop(n, host, RouteProblem::NotLetIn { user, tried })
            }
            Theirs::Timeout {
                hop: n,
                host,
                after,
            } => hop(n, host, RouteProblem::NoAnswer { after }),
            Theirs::Connect {
                hop: n,
                host,
                problem,
            } => hop(n, host, other(problem.to_string())),
            Theirs::Hop {
                hop: n,
                host,
                problem,
            } => hop(n, host, other(problem.to_string())),
            Theirs::Tunnel {
                hop: n,
                host,
                message,
            } => {
                let detail = format!("the step before could not reach it: {message}");
                hop(n, host, other(detail))
            }
            Theirs::SessionRefused {
                hop: n,
                host,
                reason,
                ..
            } => hop(n, host, other(reason)),
            Theirs::Proxy { proxy, message, .. } => Self {
                step: RouteStep::Proxy,
                host: proxy,
                problem: other(message),
            },
            Theirs::Target { .. } | Theirs::Route(_) | Theirs::Cancelled => Self {
                step: at.0,
                host: at.1,
                problem: other(error.to_string()),
            },
        }
    }
}
