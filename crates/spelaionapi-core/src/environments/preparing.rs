//! From what a tab has to what is sent in an environment: its secrets are read, or asked for;
//! what it is allowed is checked (`send_guard`); and a guarded environment asks. Each step has
//! all that the next one needs, so that what is sent is what was looked at.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use spelaion_files::keychain::{self, KeychainError};
use spelaion_files::secret_reading::SecretSources;
use spelaion_files::user::load_user_variables;
use spelaion_files::vars::{self, Variable};
use spelaion_files::{FileOf, Secret};

use super::folder::OpenEnvironment;
use super::secret_values::{AskedSecret, Shown, ValueError, Values, read_values, shown};
use super::send_guard::{self, Question};
use super::tls_files::{TlsFileProblem, tls_after_clear, tls_settings};
use super::tunnel::{self, Named, TunnelProblem};
use super::types::Asks;
use crate::captures::{Captured, Captures, Capturing, Place, Whose};
use crate::collections::{Beside, Inherited, Request};
use crate::history::Trace;
use crate::problem::FileProblem;
use crate::send::{
    Client, Draft, DraftProblem, Following, Made, Outgoing, Redirects, Sending, Terms, TlsSettings,
    Uses,
};
use crate::trust::{Review, TrustError, TrustedFolders, Used, Vetted};

/// Why a request is not sent. Nothing went out, and nothing here holds a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotSent {
    #[error("{0}")]
    Draft(DraftProblem),
    /// Something that it uses of a team was never trusted, or is not as it was: it is reviewed
    /// first.
    #[error("the team's folder {} is not trusted, or changed after it was", .0.root().display())]
    NotTrusted(Box<Review>),
    /// What the person trusts is not known.
    #[error("what is trusted could not be read: {0}")]
    Trust(#[from] TrustError),
    #[error("{0}")]
    Value(ValueError),
    #[error("a team's request does not use the environment of another team")]
    AnotherTeams,
    /// It never goes directly instead, which is not what the environment says.
    #[error("the network profile `{name}`: {problem}")]
    Tunnel {
        /// As the environment's file has it, if one of its variables has no value.
        name: String,
        problem: Box<TunnelProblem>,
    },
    #[error("the secret of `{name}` cannot be in the name of a file")]
    SecretInFileName { name: String },
    #[error("the secret of `{name}` cannot be the name of a host")]
    SecretInHost { name: String },
    /// It is what a server said.
    #[error("the captured variable `{name}` cannot be in the name of a file")]
    CapturedInFileName { name: String },
    /// The same: it does not say where the rest of the request goes, nor its `Host`.
    #[error("the captured variable `{name}` cannot say which server a request goes to")]
    CapturedInServer { name: String },
    #[error("{} cannot go to {to}: it is not in the environment's `hosts`", names.join(", "))]
    SecretElsewhere {
        /// The variables'.
        names: Vec<String>,
        /// `https://api.test`.
        to: String,
    },
    /// A server that is given one knows who this is.
    #[error("the client certificate cannot go to {to}: it is not in the environment's `hosts`")]
    CertificateElsewhere { to: String },
    /// One of the files that its `[tls]` names.
    #[error("{file}, in the environment's `[tls]`: {problem}")]
    TlsFile {
        /// As the environment's file has it.
        file: String,
        problem: TlsFileProblem,
    },
    #[error("`{host}`, in the environment's `hosts`, is no host")]
    NotHost {
        /// As the file has it.
        host: String,
    },
    #[error("the person's variables do not load: {0}")]
    UserFile(FileProblem),
    /// While the person was asked.
    #[error("the environment changed after it was asked about")]
    EnvironmentChanged,
    #[error("the secret of `{name}` was not kept: {error}")]
    NotKept { name: String, error: KeychainError },
}

impl From<DraftProblem> for NotSent {
    fn from(problem: DraftProblem) -> Self {
        match problem {
            DraftProblem::FileNotTrusted(file) => Self::NotTrusted(Box::new((*file).into())),
            problem => Self::Draft(problem),
        }
    }
}

/// A request that can be sent. What it holds may be secret.
#[derive(Debug)]
pub struct Ready {
    outgoing: Outgoing,
    terms: Terms,
    trace: Trace,
}

impl Ready {
    pub(super) fn outgoing(&self) -> &Outgoing {
        &self.outgoing
    }

    /// Whether its server is not verified.
    pub(super) fn is_unverified(&self) -> bool {
        self.terms.is_unverified(&self.outgoing)
    }

    #[cfg(test)]
    pub(crate) fn into_trace(self) -> Trace {
        self.trace
    }

    /// Sends it, once. The trace is what the history keeps of it, once it ends.
    pub fn send(self, client: &Client) -> (Sending, Trace) {
        let unverified = self.is_unverified();
        let captured = self.terms.capturing.as_ref().map(Capturing::now);
        let sending = client.send(self.outgoing, self.terms);
        let captured = captured.unwrap_or_default();
        let trace = self.trace.sent_now(unverified, sending.cookies(), captured);
        (sending, trace)
    }
}

/// What comes next for a request.
#[derive(Debug)]
pub enum Step {
    Ready(Box<Ready>),
    /// The person has to say some secrets.
    AskSecrets(Box<SecretsAsked>),
    /// The environment asks before it is sent.
    Ask(Box<Question>),
}

/// A request to be sent, and where.
#[derive(Clone)]
pub struct Unsent {
    pub draft: Draft,
    /// What its folders give; `None`, it is in none.
    pub given: Option<Inherited>,
    /// `None`: in no environment, with no variables.
    pub environment: Option<OpenEnvironment>,
    pub request: RequestOf,
    /// What the person trusts. With `None`, nothing of a team is sent.
    pub trusted: Option<TrustedFolders>,
    /// What the answers before gave: the client's that sends it.
    pub captures: Captures,
}

/// Which request a tab has. What a team's file says is reviewed, so one that comes from a file has
/// to say so.
#[derive(Clone)]
pub enum RequestOf {
    /// All of it was written by the person.
    New,
    Saved(Box<SavedRequest>),
}

impl RequestOf {
    pub(crate) fn saved(&self) -> Option<&SavedRequest> {
        match self {
            Self::New => None,
            Self::Saved(saved) => Some(saved),
        }
    }
}

/// The saved request that a tab shows.
#[derive(Clone)]
pub struct SavedRequest {
    pub id: String,
    /// What its file said when the tab was given it: what the person did not write in the tab is
    /// from there.
    pub says: Request,
}

impl Unsent {
    /// Whether what it uses of a team is as the person trusted it. `None`: it uses nothing of one.
    fn vet(&self, tunnel: Option<&Named>) -> Result<Option<Arc<Vetted>>, NotSent> {
        let is_teams = |beside: &&Beside| beside.of == FileOf::Team;
        let beside = self.given.as_ref().and_then(Inherited::beside);
        let beside = beside.filter(is_teams);
        let environment = self.environment.as_ref();
        let environment = environment.filter(|one| one.of() == FileOf::Team);
        // With both, they are of the same team.
        let folder = match (beside, environment) {
            (Some(beside), _) => beside.apis.parent().unwrap_or(&beside.apis),
            (None, Some(environment)) => environment.folder(),
            (None, None) => return Ok(None),
        };
        let trusted = self.trusted.as_ref().ok_or(DraftProblem::NotTrusted)?;
        let request = self.request.saved();
        let used = Used {
            given: self.given.as_ref().filter(|_| beside.is_some()),
            request: request.map(|one| (one.id.as_str(), &one.says)),
            address: &self.draft.address,
            body: self.draft.body.as_ref(),
            environment,
            tunnel: environment.and(tunnel).map(Named::of_the_team),
        };
        match trusted.vet(folder, &used)? {
            Ok(vetted) => Ok(Some(Arc::new(vetted))),
            Err(review) => Err(NotSent::NotTrusted(Box::new(review))),
        }
    }

    /// From where it takes values of its answer, and reads the ones that were taken.
    pub(crate) fn place(&self) -> Place {
        let beside = self.given.as_ref().and_then(Inherited::beside);
        let whose = match beside {
            Some(beside) if beside.of == FileOf::Team => {
                let folder = beside.apis.parent().unwrap_or(&beside.apis);
                let real = folder.canonicalize();
                Whose::Team(real.unwrap_or_else(|_| folder.to_path_buf()))
            }
            Some(_) | None => Whose::Person,
        };
        let environment = self.environment.as_ref();
        Place {
            environment: environment.map(OpenEnvironment::key),
            is_teams: environment.is_some_and(|own| own.of() == FileOf::Team),
            whose,
        }
    }

    fn captured(&self) -> impl Fn(&str) -> Option<Captured> + use<> {
        let (captures, place) = (self.captures.clone(), self.place());
        move |name| captures.get(&place, name)
    }

    /// Reads its secrets and opens its files, which can take a while and must not be on an
    /// async runtime's thread. Sends nothing.
    pub fn prepare(self, sources: &SecretSources) -> Result<Step, NotSent> {
        self.with(BTreeMap::new(), sources)
    }

    /// The variables that it uses, in order, and what each one is worth. Reads no secret.
    pub fn variables(self, sources: &SecretSources) -> Result<Vec<(String, Shown)>, DraftProblem> {
        let captured = self.captured();
        let uses = self.draft.uses(self.given)?;
        let environment = self.environment.as_ref();
        let worth = |name: String| {
            let shown = shown(environment, captured(&name), &name, sources);
            (name, shown)
        };
        Ok(uses.names.into_iter().map(worth).collect())
    }

    /// Every variable that it could use where it would be sent, in order, and what each one is
    /// worth: the environment's, and what it can read of what was taken there. Reads no secret.
    pub fn all_variables(&self, sources: &SecretSources) -> Vec<(String, Shown)> {
        let captured = self.captured();
        let environment = self.environment.as_ref();
        let own = environment.map(|own| own.says.variables.keys().cloned());
        let mut names: BTreeSet<String> = own.into_iter().flatten().collect();
        names.extend(self.captures.names(&self.place()));
        let worth = |name: String| {
            let shown = shown(environment, captured(&name), &name, sources);
            (name, shown)
        };
        names.into_iter().map(worth).collect()
    }

    fn with(
        mut self,
        typed: BTreeMap<String, Secret>,
        sources: &SecretSources,
    ) -> Result<Step, NotSent> {
        // Before anything: that they are of the same team is what lets one be looked at for both.
        let beside = self.given.as_ref().and_then(Inherited::beside);
        if let Some(environment) = &self.environment
            && !send_guard::can_use(beside, environment)
        {
            return Err(NotSent::AnotherTeams);
        }
        let environment = self.environment.as_ref();
        let tunnel = environment.map(|environment| tunnel::named(environment, sources));
        // What is wrong with it is told after: what the environment says of it may not be trusted.
        let vetted = self.vet(match &tunnel {
            Some(Ok(tunnel)) => tunnel.as_ref(),
            Some(Err(_)) | None => None,
        })?;
        if let (Some(given), Some(vetted)) = (&mut self.given, &vetted) {
            given.vetted(vetted.clone());
        }
        let uses = self.draft.uses(self.given.clone());
        let capturing =
            Capturing::new(&self.draft.capture, &self.captures, self.place(), |name| {
                let environment = self.environment.as_ref();
                environment.is_some_and(|own| own.has_secret(name))
            })?;
        let read = |uses: &Uses| {
            let environment = self.environment.as_ref();
            let (values, asked) = read_values(environment, uses, &typed, self.captured(), sources)
                .map_err(|error| match error {
                    ValueError::None { name } => DraftProblem::Variable { name }.into(),
                    error => NotSent::Value(error),
                })?;
            send_guard::check_places(&self.draft, uses, &values)?;
            Ok::<_, NotSent>((values, asked))
        };
        let Some(environment) = self.environment.clone() else {
            let (values, _) = read(&uses?)?;
            let given = self.given.clone();
            let made = self.draft.outgoing_with(given, &values)?;
            let trace = Trace::of(&self, &values)?;
            let terms = Terms {
                limits: made.limits,
                redirects: redirects(made.follows, &trace, Asks::default()),
                capturing,
                ..Terms::default()
            };
            return Ok(Step::Ready(Box::new(Ready {
                outgoing: made.outgoing,
                terms,
                trace,
            })));
        };
        let tunnel = match tunnel.transpose()?.flatten() {
            Some(tunnel) => Some(tunnel::usable(tunnel, &environment, sources)?),
            None => None,
        };
        let uses = uses?;
        if uses.has_mistyped {
            return Err(DraftProblem::Mistyped.into());
        }
        let (values, asked) = read(&uses)?;
        if !asked.is_empty() {
            return Ok(Step::AskSecrets(Box::new(SecretsAsked {
                unsent: self,
                asked,
                typed,
            })));
        }
        let Made {
            outgoing,
            limits,
            follows,
        } = self.draft.outgoing_with(self.given.clone(), &values)?;
        check_hosts(&environment, &values, &outgoing, sources)?;
        // In clear there is nobody to verify, nor anybody to show a certificate to.
        let tls = match &environment.says.tls {
            Some(tls) if outgoing.is_secure() => {
                tls_settings(&environment, tls, sources, vetted.as_deref())?
            }
            Some(tls) if follows => tls_after_clear(&environment, tls, vetted.as_deref())?,
            Some(_) | None => TlsSettings::default(),
        };
        let route = match tunnel {
            Some(tunnel) => Some(tunnel.route(&environment, sources)?),
            None => None,
        };
        let trace = Trace::of(&self, &values)?;
        let asks = environment.kind.as_ref().map(|kind| kind.asks);
        let terms = Terms {
            environment: Some(environment.key()),
            route,
            tls,
            limits,
            redirects: redirects(follows, &trace, asks.unwrap_or_default()),
            capturing,
        };
        let ready = Ready {
            outgoing,
            terms,
            trace,
        };
        Ok(send_guard::guard(ready, environment))
    }
}

fn redirects(follows: bool, trace: &Trace, asks: Asks) -> Redirects {
    if follows {
        let known = trace.known().clone();
        Redirects::Follow(Following { known, asks })
    } else {
        Redirects::Stay
    }
}

fn check_hosts(
    environment: &OpenEnvironment,
    values: &Values,
    outgoing: &Outgoing,
    sources: &SecretSources,
) -> Result<(), NotSent> {
    let hosts = environment.says.hosts.iter().flatten();
    let user = persons_variables(environment, hosts)?;
    let expand = |text: &str| vars::expand(text, &user, sources.environment.as_ref());
    send_guard::check_hosts(environment, values, outgoing, &expand)
}

/// The person's variables, if one of `texts` names one: with none, their file is not read.
pub(super) fn persons_variables<'a>(
    environment: &OpenEnvironment,
    mut texts: impl Iterator<Item = &'a String>,
) -> Result<BTreeMap<String, String>, NotSent> {
    let is_of_the_person = |text: &String| {
        vars::variables(text).is_ok_and(|all| all.iter().any(|v| matches!(v, Variable::User(_))))
    };
    if texts.any(is_of_the_person) {
        load_user_variables(environment.personal())
            .map_err(|problem| NotSent::UserFile(problem.into()))
    } else {
        Ok(BTreeMap::new())
    }
}

/// A request that waits for secrets that only the person has. Dropping it sends nothing.
pub struct SecretsAsked {
    unsent: Unsent,
    asked: Vec<AskedSecret>,
    /// The ones that they said before, for this send.
    typed: BTreeMap<String, Secret>,
}

impl fmt::Debug for SecretsAsked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretsAsked")
            .field("asked", &self.asked)
            .finish_non_exhaustive()
    }
}

/// What the person typed for a variable.
#[derive(Debug, Clone)]
pub struct TypedSecret {
    pub name: String,
    pub secret: Secret,
    /// Whether it goes to the keychain. Only one that can be kept does.
    pub keep: bool,
}

impl SecretsAsked {
    pub fn asked(&self) -> &[AskedSecret] {
        &self.asked
    }

    pub fn environment(&self) -> Option<&OpenEnvironment> {
        self.unsent.environment.as_ref()
    }

    /// Goes on with what the person typed. What they asked to keep is kept first: nothing is
    /// sent if it cannot be.
    pub fn typed(
        mut self,
        secrets: Vec<TypedSecret>,
        sources: &SecretSources,
    ) -> Result<Step, NotSent> {
        let environment = self.unsent.environment.as_ref();
        if !environment.is_some_and(OpenEnvironment::is_as_it_was) {
            return Err(NotSent::EnvironmentChanged);
        }
        for TypedSecret { name, secret, keep } in secrets {
            // Nothing else is taken: only these were asked for.
            let Some(asked) = self.asked.iter().find(|asked| asked.name == name) else {
                continue;
            };
            if keep
                && let Some(entry) = &asked.entry
                && let Err(error) = keychain::remember(sources.keychain.as_ref(), entry, &secret)
            {
                return Err(NotSent::NotKept { name, error });
            }
            self.typed.insert(name, secret);
        }
        self.unsent.with(self.typed, sources)
    }
}
