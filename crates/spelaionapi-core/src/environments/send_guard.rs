//! What a send in an environment has to pass: the hosts of its secrets, and the question of a
//! guarded one (ADR-002). A request that has to be asked about is inside its [`Question`], and
//! only a yes takes it out: no adapter can send it without asking, nor send another instead.

use std::collections::BTreeSet;

use spelaion_files::FileOf;
use spelaion_files::vars::VariableError;

use super::folder::OpenEnvironment;
use super::graphql_guard::{has_mutation, mutations};
use super::hosts_guard::{HostRule, HostRules};
use super::preparing::{NotSent, Ready, Step};
use super::secret_values::Values;
use super::types::Asks;
use crate::collections::Beside;
use crate::send::{Client, Draft, KeptProblem, Outgoing, Uses};

/// Why a send is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Its environment asks before every one.
    EverySend,
    /// It may change something.
    Changes,
    /// It says that it reads, and tells the server to do as if it were another method.
    AnotherMethod,
    /// It has a GraphQL mutation, whatever its method is.
    Mutation,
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

    /// The methods that it asks for, besides its own.
    pub(super) fn other_methods(&self) -> BTreeSet<String> {
        other_methods(self.ready.outgoing())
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

/// What comes of asking for the cookies of an environment to be kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keeping {
    Kept,
    /// Nothing is kept: the person has to say yes first.
    Asks,
}

impl OpenEnvironment {
    /// Keeps its cookies after closing the app, encrypted (ADR-018). One that asks before any send
    /// asks before this too, unless the person `said_yes`. It can wait for the keychain.
    pub fn keep_cookies(&self, client: &Client, said_yes: bool) -> Result<Keeping, KeptProblem> {
        if asks_of(self) != Asks::default() && !said_yes {
            return Ok(Keeping::Asks);
        }
        client.keep_cookies(self.key())?;
        Ok(Keeping::Kept)
    }
}

/// When `environment` asks before a send.
pub(super) fn asks_of(environment: &OpenEnvironment) -> Asks {
    let asks = environment.kind.as_ref().map(|kind| kind.asks);
    asks.unwrap_or_default()
}

/// What is ready to be sent, or the question that has it.
pub(super) fn guard(ready: Ready, environment: OpenEnvironment) -> Step {
    match why_to_ask(asks_of(&environment), ready.outgoing()) {
        None => Step::Ready(Box::new(ready)),
        Some(why) => Step::Ask(Box::new(Question {
            ready,
            environment,
            why,
        })),
    }
}

pub(super) fn why_to_ask(asks: Asks, outgoing: &Outgoing) -> Option<Why> {
    let Asks {
        before_changes,
        before_every_send,
    } = asks;
    if before_every_send {
        return Some(Why::EverySend);
    }
    if !before_changes {
        return None;
    }
    let mutations = mutations(outgoing);
    if !is_read(outgoing.method()) {
        // It asks anyway: what may be one and is not known is not told as one.
        let is_one = has_mutation(&mutations);
        Some(if is_one { Why::Mutation } else { Why::Changes })
    } else if !other_methods(outgoing).is_empty() {
        Some(Why::AnotherMethod)
    } else {
        (!mutations.is_empty()).then_some(Why::Mutation)
    }
}

/// Whether whoever said yes to `from`, or was not asked, needs no question for `to`, which an
/// answer to `from` points to. A yes was for a method on a server, and for its mutations.
pub(crate) fn covers(asks: Asks, from: &Outgoing, to: &Outgoing) -> bool {
    if why_to_ask(asks, to).is_none() {
        return true;
    }
    if why_to_ask(asks, from).is_none() || from.to() != to.to() {
        return false;
    }
    let (said, says) = (other_methods(from), other_methods(to));
    let (asked, asks) = (mutations(from), mutations(to));
    let is_plain_read = is_read(to.method()) && says.is_empty() && asks.is_empty();
    let is_as_it_was =
        from.method() == to.method() && says.is_subset(&said) && asks.is_subset(&asked);
    is_plain_read || is_as_it_was
}

/// A method that changes nothing. `get` is not `GET`: what a server does with it is not known.
pub(crate) fn is_read(method: &str) -> bool {
    matches!(method, "GET" | "HEAD" | "OPTIONS")
}

/// The methods that change something and that a request tells the server it is, whatever it is
/// sent as. They are looked for in what is sent, with nothing left to replace: a variable cannot
/// hide one.
pub(super) fn other_methods(outgoing: &Outgoing) -> BTreeSet<String> {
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
    // Some servers read `_` as `-`, and any case. PHP takes what no variable of its can have for a
    // `_`, and the name ends for it where there is a null byte.
    let named = |name: &str, all: &[&str]| {
        let name = name.split('\0').next().unwrap_or_default().trim();
        let name = name.to_ascii_lowercase().replace(['.', ' ', '['], "_");
        all.contains(&name.as_str()) || all.contains(&name.replace('_', "-").as_str())
    };
    let headers = outgoing.sent_headers();
    let query = outgoing.sent_query().chain(outgoing.sent_fields());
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
            // Both are where the folder really is: neither is looked for.
            FileOf::Team => beside.apis.parent() == Some(environment.folder()),
        },
    }
}

/// A secret goes in a value that is sent, and not where it would be told: the name of a file is
/// in its problems and in the parts of a body, and the one of a host is asked to other servers.
/// Every variable of `uses` has a value or, if it is a secret, may still be asked for.
pub(super) fn check_places(draft: &Draft, uses: &Uses, values: &Values) -> Result<(), NotSent> {
    let is_secret = |name: &&String| values.text(name).is_none();
    if let Some(name) = uses.in_files.iter().find(is_secret) {
        return Err(NotSent::SecretInFileName { name: name.clone() });
    }
    match draft.unknown_in_server(uses, |name| values.text(name)) {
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
    let Some(hosts) = &environment.says.hosts else {
        return Ok(());
    };
    if read_hosts(hosts, variables)?.allow(outgoing) {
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

/// The `hosts` of an environment, each with its variables replaced.
pub(super) fn read_hosts(
    hosts: &[String],
    variables: &dyn Fn(&str) -> Result<String, VariableError>,
) -> Result<HostRules, NotSent> {
    let read = |text: &String| {
        let host = variables(text).ok();
        let rule = host.and_then(|host| HostRule::read(&host));
        rule.ok_or_else(|| NotSent::NotHost { host: text.clone() })
    };
    let rules: Result<Vec<HostRule>, NotSent> = hosts.iter().map(read).collect();
    Ok(HostRules::new(rules?))
}
