//! What a send that an agent asks for has to pass besides what a person's does: nobody is there to
//! be asked, so what would be a question is a no. It reads, it goes only to the `hosts` of its
//! environment, also after a redirect, and it ends in a while. Kept apart so that a change here
//! needs a person (`.github/CODEOWNERS`).

use std::time::Duration;

use spelaion_files::secret_reading::SecretSources;
use spelaion_files::vars;

use super::preparing::{NotSent, Ready, Step, Unsent, persons_variables};
use super::send_guard::{Why, is_read, other_methods, read_hosts};
use crate::send::Redirects;

/// Why a request that an agent asks for is not sent. Nothing went out, and nothing here holds a
/// secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotForAgent {
    /// A person could not send it either, or would have to do something first.
    #[error("{0}")]
    NotSent(#[from] NotSent),
    #[error("it is in no environment")]
    NoEnvironment,
    #[error("its environment has no `hosts`, which say where an agent may send")]
    NoHosts,
    #[error("it goes to {to}, which is not in the environment's `hosts`")]
    Elsewhere {
        /// `https://api.test`.
        to: String,
    },
    #[error("an agent only sends what reads: GET, HEAD and OPTIONS, not {method}")]
    Writes { method: String },
    #[error("the person has to type the secret of {}", names.join(", "))]
    AsksSecrets {
        /// The variables'.
        names: Vec<String>,
    },
    #[error("its environment asks the person before every send")]
    AsksFirst,
}

impl Unsent {
    /// As `prepare`, for an agent, with at most `whole` for all of the send. What comes out can be
    /// sent and nothing has to be asked.
    pub(crate) fn prepare_for_agent(
        self,
        whole: Duration,
        sources: &SecretSources,
    ) -> Result<Ready, NotForAgent> {
        // Before any secret is read.
        if !is_read(&self.draft.method) {
            let method = self.draft.method;
            return Err(NotForAgent::Writes { method });
        }
        let environment = self.environment.clone();
        let environment = environment.ok_or(NotForAgent::NoEnvironment)?;
        let hosts = environment.says.hosts.clone().unwrap_or_default();
        if hosts.is_empty() {
            return Err(NotForAgent::NoHosts);
        }
        // It has the same environment that was read, so what is trusted of it is this.
        let mut ready = match self.prepare(sources)? {
            Step::Ready(ready) => *ready,
            Step::AskSecrets(asked) => {
                let names = asked.asked().iter().map(|one| one.name.clone());
                return Err(NotForAgent::AsksSecrets {
                    names: names.collect(),
                });
            }
            Step::Ask(question) => {
                return Err(match question.why() {
                    Why::EverySend => NotForAgent::AsksFirst,
                    Why::Changes | Why::AnotherMethod => writes(question.method()),
                });
            }
        };
        if let Some(method) = other_methods(ready.outgoing()).first() {
            return Err(writes(method));
        }
        let user = persons_variables(&environment, hosts.iter())?;
        let expand = |text: &str| vars::expand(text, &user, sources.environment.as_ref());
        let only = read_hosts(&hosts, &expand)?;
        if !only.allow(ready.outgoing()) {
            let to = ready.outgoing().to();
            return Err(NotForAgent::Elsewhere { to });
        }
        let terms = ready.terms();
        terms.limits.whole = Some(terms.limits.whole.map_or(whole, |own| own.min(whole)));
        match &mut terms.redirects {
            Redirects::Stay => {}
            Redirects::Follow(following) => {
                following.asks.before_changes = true;
                following.only = Some(only);
            }
        }
        Ok(ready)
    }
}

fn writes(method: &str) -> NotForAgent {
    NotForAgent::Writes {
        method: method.to_owned(),
    }
}
