//! What a send in an environment has to pass: the hosts of its secrets, and the question of a
//! guarded one (ADR-002). A request that has to be asked about is inside its [`Question`], and
//! only a yes takes it out: no adapter can send it without asking, nor send another instead.

use std::collections::BTreeSet;
use std::path::Path;

use spelaion_files::FileOf;
use spelaion_files::vars::VariableError;

use super::folder::OpenEnvironment;
use super::hosts_guard::HostRule;
use super::preparing::{NotSent, Ready, Step};
use super::secret_values::Values;
use super::types::Asks;
use crate::collections::Beside;
use crate::send::{Draft, Outgoing, Uses};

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

    /// Whether its server is not verified: whoever answers has to see it.
    pub fn is_unverified(&self) -> bool {
        self.ready.is_unverified()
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
        (!other_methods(outgoing).is_empty()).then_some(Why::AnotherMethod)
    }
}

/// Whether whoever said yes to `from`, or was not asked, needs no question for `to`, which an
/// answer to `from` points to. A yes was for a method on a server.
pub(crate) fn covers(asks: Asks, from: &Outgoing, to: &Outgoing) -> bool {
    if why_to_ask(asks, to).is_none() {
        return true;
    }
    if why_to_ask(asks, from).is_none() || from.to() != to.to() {
        return false;
    }
    let (said, says) = (other_methods(from), other_methods(to));
    let is_plain_read = is_read(to.method()) && says.is_empty();
    let is_as_it_was = from.method() == to.method() && says.is_subset(&said);
    is_plain_read || is_as_it_was
}

/// A method that changes nothing. `get` is not `GET`: what a server does with it is not known.
fn is_read(method: &str) -> bool {
    matches!(method, "GET" | "HEAD" | "OPTIONS")
}

/// The methods that change something and that a request tells the server it is, whatever it is
/// sent as. They are looked for in what is sent, with nothing left to replace: a variable cannot
/// hide one.
fn other_methods(outgoing: &Outgoing) -> BTreeSet<String> {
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
    let headers = outgoing.sent_headers();
    let query = outgoing.sent_query();
    headers
        .filter(|(name, _)| named(name, &HEADERS))
        .chain(query.filter(|(name, _)| named(name, &PARAMETERS)))
        .map(|(_, value)| value.trim().to_ascii_uppercase())
        .filter(|method| !is_read(method))
        .collect()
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
/// in its problems and in the parts of a body, and the one of a host is asked to other servers.
/// What was captured is what a server said, which chooses neither: it would say where the rest of
/// the request goes, with its secrets, or which file of this computer is sent. Every variable of
/// `uses` has a value or, if it is a secret, may still be asked for.
pub(super) fn check_places(draft: &Draft, uses: &Uses, values: &Values) -> Result<(), NotSent> {
    let is_captured = |name: &&String| values.is_captured(name);
    if let Some(name) = uses.in_files.iter().find(is_captured) {
        return Err(NotSent::CapturedInFileName { name: name.clone() });
    }
    // One that says for which server a folder's credential is says where it goes, too.
    let mut of_a_server = uses.in_server.iter().chain(&uses.to_compare);
    if let Some(name) = of_a_server.find(is_captured) {
        return Err(NotSent::CapturedInServer { name: name.clone() });
    }
    let is_secret = |name: &&String| values.text(name).is_none();
    if let Some(name) = uses.in_files.iter().find(is_secret) {
        return Err(NotSent::SecretInFileName { name: name.clone() });
    }
    let worth = |name: &str| values.text(name).filter(|_| !values.is_captured(name));
    match draft.unknown_in_server(uses, worth) {
        Some(name) if values.is_captured(&name) => Err(NotSent::CapturedInServer { name }),
        Some(name) => Err(NotSent::SecretInHost { name }),
        None => Ok(()),
    }
}

/// Whether the secrets of `values`, and the client certificate of the environment, may go where
/// `outgoing` does.
pub(super) fn check_hosts(
    environment: &OpenEnvironment,
    values: &Values,
    outgoing: &Outgoing,
    variables: &dyn Fn(&str) -> Result<String, VariableError>,
) -> Result<(), NotSent> {
    let secrets = values.secrets();
    let tls = environment.says.tls.as_ref();
    let shows_who = outgoing.is_secure() && tls.is_some_and(|tls| tls.client_certificate.is_some());
    if secrets.is_empty() && !shows_who {
        return Ok(());
    }
    let (host, port) = outgoing.sent_to();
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
    } else if secrets.is_empty() {
        Err(NotSent::CertificateElsewhere { to: outgoing.to() })
    } else {
        Err(NotSent::SecretElsewhere {
            names: secrets,
            to: outgoing.to(),
        })
    }
}
