//! What a send in an environment has to pass: the hosts of its secrets, and the question of a
//! guarded one (ADR-002). A request that has to be asked about is inside its [`Question`], and
//! only a yes takes it out: no adapter can send it without asking, nor send another instead.

use std::path::Path;

use spelaion_files::FileOf;
use spelaion_files::vars::VariableError;

use super::folder::OpenEnvironment;
use super::hosts_guard::HostRule;
use super::preparing::{NotSent, Ready, Step};
use super::secret_values::Values;
use super::types::Asks;
use crate::collections::Beside;
use crate::send::{Outgoing, Uses};

/// Why a send is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Its environment asks before every one.
    EverySend,
    /// It may change something.
    Changes,
    /// It says that it reads, and tells the server to do as if it were another method.
    AnotherMethod,
}

/// A request that is sent only if the person says so. Dropping it sends nothing.
#[derive(Debug)]
pub struct Question {
    ready: Ready,
    environment: OpenEnvironment,
    why: Why,
}

impl Question {
    pub fn why(&self) -> Why {
        self.why
    }

    pub fn environment(&self) -> &OpenEnvironment {
        &self.environment
    }

    pub fn method(&self) -> &str {
        self.ready.outgoing().method()
    }

    /// Who it goes to: `https://api.test`.
    pub fn to(&self) -> String {
        self.ready.outgoing().to()
    }

    /// The person said yes to this one, which is what is sent. Not if the environment is another
    /// one by now: they answered about the one that they saw.
    pub fn yes(self) -> Result<Ready, NotSent> {
        if self.environment.is_as_it_was() {
            Ok(self.ready)
        } else {
            Err(NotSent::EnvironmentChanged)
        }
    }
}

/// What is ready to be sent, or the question that has it.
pub(super) fn guard(ready: Ready, environment: OpenEnvironment) -> Step {
    let asks = environment.kind.as_ref().map(|kind| kind.asks);
    match why_to_ask(asks.unwrap_or_default(), ready.outgoing()) {
        None => Step::Ready(Box::new(ready)),
        Some(why) => Step::Ask(Box::new(Question {
            ready,
            environment,
            why,
        })),
    }
}

fn why_to_ask(asks: Asks, outgoing: &Outgoing) -> Option<Why> {
    let Asks {
        before_changes,
        before_every_send,
    } = asks;
    if before_every_send {
        Some(Why::EverySend)
    } else if !before_changes {
        None
    } else if !is_read(outgoing.method()) {
        Some(Why::Changes)
    } else {
        says_another_method(outgoing).then_some(Why::AnotherMethod)
    }
}

/// A method that changes nothing. `get` is not `GET`: what a server does with it is not known.
fn is_read(method: &str) -> bool {
    matches!(method, "GET" | "HEAD" | "OPTIONS")
}

/// Whether what is sent as a read tells the server that it is something else. It is looked for in
/// what is sent, with nothing left to replace: a variable cannot hide it.
fn says_another_method(outgoing: &Outgoing) -> bool {
    const HEADERS: [&str; 6] = [
        "x-http-method-override",
        "x-http-method",
        "x-method-override",
        "x-method",
        "x-original-method",
        "x-forwarded-method",
    ];
    const PARAMETERS: [&str; 5] = [
        "_method",
        "x-http-method-override",
        "x-http-method",
        "x-method-override",
        "x-method",
    ];
    // Some servers read `_` as `-`, and any case.
    let named = |name: &str, all: &[&str]| {
        let name = name.trim().to_ascii_lowercase();
        all.contains(&name.as_str()) || all.contains(&name.replace('_', "-").as_str())
    };
    let is_other = |value: &str| !is_read(value.trim().to_ascii_uppercase().as_str());
    outgoing
        .sent_headers()
        .any(|(name, value)| named(&name, &HEADERS) && is_other(&value))
        || outgoing
            .sent_query()
            .any(|(name, value)| named(&name, &PARAMETERS) && is_other(&value))
}

/// Whether a request that is in `beside` can use `environment`: a team's never uses another
/// team's. `None`: it is in no folder, and is the person's.
pub(super) fn can_use(beside: Option<&Beside>, environment: &OpenEnvironment) -> bool {
    match (beside, environment.of()) {
        (_, FileOf::Person) | (None, FileOf::Team) => true,
        (Some(beside), FileOf::Team) => match beside.of {
            FileOf::Person => true,
            FileOf::Team => {
                let real = |path: &Path| path.canonicalize().ok();
                let own = beside.apis.parent().and_then(real);
                own.is_some() && own == real(environment.folder())
            }
        },
    }
}

/// A secret goes in a value that is sent, and not where it would be told: the name of a file is
/// in its problems and in the parts of a body.
pub(super) fn check_places(uses: &Uses, values: &Values) -> Result<(), NotSent> {
    match uses
        .in_files
        .iter()
        .find(|name| values.secret(name).is_some())
    {
        Some(name) => Err(NotSent::SecretInFileName { name: name.clone() }),
        None => Ok(()),
    }
}

/// Whether the secrets of `values` may go where `outgoing` does.
pub(super) fn check_hosts(
    environment: &OpenEnvironment,
    uses: &Uses,
    values: &Values,
    outgoing: &Outgoing,
    variables: &dyn Fn(&str) -> Result<String, VariableError>,
) -> Result<(), NotSent> {
    let secrets = values.secrets();
    if secrets.is_empty() {
        return Ok(());
    }
    let (host, port) = outgoing.sent_to();
    // The name of a host is asked to other servers, and told when it is not reached.
    let name = host.to_string();
    let is_in_it = |variable: &&String| {
        values.secret(variable).is_some_and(|secret| {
            let secret = secret.expose().to_lowercase();
            !secret.is_empty() && name.contains(&secret)
        })
    };
    if let Some(name) = uses.in_address.iter().find(is_in_it) {
        return Err(NotSent::SecretInHost { name: name.clone() });
    }
    let Some(hosts) = &environment.says.hosts else {
        return Ok(());
    };
    let mut rules = Vec::new();
    for text in hosts {
        let host = variables(text).map_err(|_| NotSent::NotHost { host: text.clone() })?;
        let rule = HostRule::read(&host).ok_or_else(|| NotSent::NotHost { host: text.clone() })?;
        rules.push(rule);
    }
    let allowed = |host: &url::Host<String>, port| rules.iter().any(|r| r.allows(host, port));
    let said = outgoing.said_to();
    let is_said_allowed = said.is_some_and(|(host, port)| allowed(&host, port));
    if allowed(&host, port) && is_said_allowed {
        Ok(())
    } else {
        Err(NotSent::SecretElsewhere {
            names: secrets,
            to: outgoing.to(),
        })
    }
}
