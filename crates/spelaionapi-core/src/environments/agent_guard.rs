//! What a send that an agent asks for has to pass besides what a person's does: nobody is there to
//! be asked, so what would be a question is a no. It reads, it goes only to the `hosts` of its
//! environment, also after a redirect, and it ends in a while. Kept apart so that a change here
//! needs a person (`.github/CODEOWNERS`).

use std::collections::BTreeSet;
use std::time::Duration;

use spelaion_files::secret_reading::SecretSources;
use spelaion_files::vars;

use super::client_identity;
use super::graphql_guard::mutations;
use super::preparing::{NotSent, Ready, Step, Unsent, persons_variables};
use super::secret_values::SecretOf;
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
    Writes { method: Writing },
    #[error("the person has to type the secret of {}", names.join(", "))]
    AsksSecrets {
        /// The variables', and the field of a client certificate's.
        names: Vec<String>,
    },
    #[error("its environment asks the person before every send")]
    AsksFirst,
}

/// The method that something writes with, as an agent is told of it. What a request has in its place
/// can be anything, a secret too: here is no room for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Writing {
    #[error("POST")]
    Post,
    #[error("PUT")]
    Put,
    #[error("PATCH")]
    Patch,
    #[error("DELETE")]
    Delete,
    #[error("another one")]
    Another,
    /// Whatever its method is.
    #[error("a GraphQL mutation")]
    Mutation,
    /// A field for it has nothing, or a file, which is not read.
    #[error("one that is empty or in a file")]
    NotKnown,
}

impl Writing {
    fn of(method: &str) -> Self {
        match method {
            "POST" => Self::Post,
            "PUT" => Self::Put,
            "PATCH" => Self::Patch,
            "DELETE" => Self::Delete,
            "" => Self::NotKnown,
            _ => Self::Another,
        }
    }

    /// The one that says most, of the ones that a request asks for.
    fn of_all(methods: &BTreeSet<String>) -> Self {
        let all = methods.iter().map(|one| Self::of(one));
        let most = all.min_by_key(|one| match one {
            Self::Post | Self::Put | Self::Patch | Self::Delete => 0,
            Self::Another | Self::Mutation => 1,
            Self::NotKnown => 2,
        });
        most.unwrap_or(Self::NotKnown)
    }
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
            let method = Writing::of(&self.draft.method);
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
                let names = asked.asked().iter().map(|one| match one.of {
                    SecretOf::Variable => one.name.clone(),
                    // Where the person has their file is not said.
                    SecretOf::ClientKey => client_identity::FIELD.to_owned(),
                });
                return Err(NotForAgent::AsksSecrets {
                    names: names.collect(),
                });
            }
            Step::Ask(question) => {
                return Err(match question.why() {
                    Why::EverySend => NotForAgent::AsksFirst,
                    Why::Changes => NotForAgent::Writes {
                        method: Writing::of(question.method()),
                    },
                    Why::AnotherMethod => NotForAgent::Writes {
                        method: Writing::of_all(&question.other_methods()),
                    },
                    Why::Mutation => NotForAgent::Writes {
                        method: Writing::Mutation,
                    },
                });
            }
        };
        let others = other_methods(ready.outgoing());
        if !others.is_empty() {
            let method = Writing::of_all(&others);
            return Err(NotForAgent::Writes { method });
        }
        if !mutations(ready.outgoing()).is_empty() {
            let method = Writing::Mutation;
            return Err(NotForAgent::Writes { method });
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
