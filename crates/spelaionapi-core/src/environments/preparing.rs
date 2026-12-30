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

use super::client_identity::TypedPassword;
use super::folder::OpenEnvironment;
use super::secret_values::{
    AskedSecret, SecretOf, Shown, ValueError, Values, read_values, shown, values_with_words,
};
use super::send_guard::{self, Question};
use super::tls_files::{TlsField, TlsFileProblem, tls_after_clear, tls_settings};
use super::tunnel::{self, Named, TunnelProblem, Usable};
use super::types::Asks;
use crate::collections::{Beside, Inherited, Request};
use crate::history::Trace;
use crate::made_up::MadeUp;
use crate::problem::FileProblem;
use crate::proxy::PersonsProxy;
use crate::send::{
    Client, Draft, DraftProblem, Following, For, Made, Outgoing, Redirects, Sending, Terms,
    TlsSettings,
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
        field: TlsField,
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

impl NotSent {
    pub(super) fn of_a_value(error: ValueError) -> Self {
        match error {
            ValueError::None { name } => DraftProblem::Variable { name }.into(),
            error => Self::Value(error),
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

    /// How it is sent, for `agent_guard` to allow less.
    pub(super) fn terms(&mut self) -> &mut Terms {
        &mut self.terms
    }

    /// Where it goes, whole.
    pub(crate) fn address(&self) -> String {
        self.outgoing.address()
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
        let sending = client.send(self.outgoing, self.terms);
        let trace = self.trace.sent_now(unverified, sending.secrets());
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
    /// The person's proxy, for when no network profile says the way.
    pub proxy: PersonsProxy,
    /// What the person trusts. With `None`, nothing of a team is sent.
    pub trusted: Option<TrustedFolders>,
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
    /// Where its server is written: in what its folders give, whoever's they are, when it goes
    /// after that.
    fn with_server(&self) -> &str {
        // As it is sent: with no spaces around it.
        let address = self.draft.address.trim();
        let base = self.given.as_ref().and_then(Inherited::base_url);
        base.filter(|_| address.starts_with('/')).unwrap_or(address)
    }

    /// Whether what it uses of a team is as the person trusted it. `None`: it uses nothing of one.
    fn vet(&self, tunnel: Option<&Named>, made_for: For) -> Result<Option<Arc<Vetted>>, NotSent> {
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
            address: self.with_server(),
            body: self.draft.body.as_ref(),
            made_for,
            environment,
            tunnel: environment.and(tunnel).map(Named::of_the_team),
        };
        match trusted.vet(folder, &used)? {
            Ok(vetted) => Ok(Some(Arc::new(vetted))),
            Err(review) => Err(NotSent::NotTrusted(Box::new(review))),
        }
    }

    /// Reads its secrets and opens its files, which can take a while and must not be on an
    /// async runtime's thread. Sends nothing.
    pub fn prepare(self, sources: &SecretSources) -> Result<Step, NotSent> {
        self.with(BTreeMap::new(), None, sources)
    }

    /// The variables that it uses, in order, and what each one is worth. Reads no secret.
    pub fn variables(self, sources: &SecretSources) -> Result<Vec<(String, Shown)>, DraftProblem> {
        let uses = self.draft.uses(self.given)?;
        let environment = self.environment.as_ref();
        let worth = |name: String| {
            let shown = shown(environment, &name, sources);
            (name, shown)
        };
        Ok(uses.names.into_iter().map(worth).collect())
    }

    /// The same, with what is made up each time that it is sent, by `making`.
    pub(super) fn made_up(&self, making: &mut MadeUp) -> Result<Self, DraftProblem> {
        let mut sent = self.clone();
        if let Some(given) = &mut sent.given {
            given.made_up(making);
        }
        sent.draft.made_up(making, self.given.is_some());
        if making.is_too_much() {
            return Err(DraftProblem::TooMuchMadeUp);
        }
        Ok(sent)
    }

    /// It as a program for somebody else to run is written from it: with all that a send looks at,
    /// and `word` in the place of each secret, which is not read. What would not be sent is not
    /// written either.
    pub(crate) fn with_words(
        mut self,
        word: impl FnMut(&str) -> String,
        sources: &SecretSources,
    ) -> Result<WithWords, NotSent> {
        let beside = self.given.as_ref().and_then(Inherited::beside);
        if let Some(environment) = &self.environment
            && !send_guard::can_use(beside, environment)
        {
            return Err(NotSent::AnotherTeams);
        }
        // The network profile is not used: the program does not go through it.
        let vetted = self.vet(None, For::Sending)?;
        if let (Some(given), Some(vetted)) = (&mut self.given, &vetted) {
            given.vetted(vetted.clone());
        }
        // As a send does, once what is trusted was looked at. What each one will be is not known.
        let mut making = MadeUp::as_word("made-up");
        let sent = self.made_up(&mut making)?;
        let mut uses = sent.draft.uses(sent.given.clone())?;
        if let Some(problem) = uses.wrong.take() {
            return Err(problem.into());
        }
        let values = match &self.environment {
            None => Values::default(),
            Some(environment) => {
                let values = values_with_words(environment, &uses, word, sources);
                let values = values.map_err(NotSent::of_a_value)?;
                send_guard::check_places(&sent.draft, &uses, &values)?;
                // Which server it goes to is told, so a text that may be a secret cannot say it.
                let told = |name: &str| values.told(name);
                if let Some(name) = sent.draft.unknown_in_server(&uses, told) {
                    return Err(NotSent::SecretInHost { name });
                }
                values
            }
        };
        let made = (sent.draft).outgoing_with(sent.given, &values, For::Sending)?;
        if let Some(environment) = &self.environment {
            check_hosts(environment, &values, &made.outgoing, sources)?;
        }
        Ok(WithWords {
            to: made.outgoing.to(),
            draft: self.draft,
            given: self.given,
            values,
            made_up: making.asked(),
        })
    }

    /// Whether it can be sent there, by whose it is and by what is trusted, and the network
    /// profile that it goes through. Reads no secret.
    pub(super) fn vetted(
        &mut self,
        sources: &SecretSources,
        made_for: For,
    ) -> Result<Way, NotSent> {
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
        let named = match &tunnel {
            Some(Ok(tunnel)) => tunnel.as_ref(),
            Some(Err(_)) | None => None,
        };
        let vetted = self.vet(named, made_for)?;
        if let (Some(given), Some(vetted)) = (&mut self.given, &vetted) {
            given.vetted(vetted.clone());
        }
        Ok(Way { tunnel, vetted })
    }

    fn with(
        mut self,
        typed: BTreeMap<String, Secret>,
        password: Option<TypedPassword>,
        sources: &SecretSources,
    ) -> Result<Step, NotSent> {
        let Way { tunnel, vetted } = self.vetted(sources, For::Sending)?;
        // Made up once, after what is trusted is looked at, which is what is written. All that comes
        // next has it: what is asked about, and what the history keeps, is what goes.
        let sent = self.made_up(&mut MadeUp::now())?;
        let Some(environment) = self.environment.clone() else {
            let values = Values::default();
            let given = sent.given.clone();
            let made = sent.draft.outgoing_with(given, &values, For::Sending)?;
            let trace = Trace::of(&sent, &values)?;
            let terms = Terms {
                proxy: Some(self.proxy.with(sources)),
                limits: made.limits,
                redirects: redirects(made.follows, &trace, Asks::default()),
                ..Terms::default()
            };
            return Ok(Step::Ready(Box::new(Ready {
                outgoing: made.outgoing,
                terms,
                trace,
            })));
        };
        let tunnel = usable(tunnel, &environment, sources)?;
        let mut uses = sent.draft.uses(sent.given.clone())?;
        if let Some(problem) = uses.wrong.take() {
            return Err(problem.into());
        }
        let (values, asked) =
            read_values(&environment, &uses, &typed, sources).map_err(NotSent::of_a_value)?;
        send_guard::check_places(&sent.draft, &uses, &values)?;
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
            ..
        } = (sent.draft).outgoing_with(sent.given.clone(), &values, For::Sending)?;
        check_hosts(&environment, &values, &outgoing, sources)?;
        // In clear there is nobody to verify, nor anybody to show a certificate to.
        let tls = match &environment.says.tls {
            Some(tls) if outgoing.is_secure() => {
                let password = password.as_ref();
                match tls_settings(&environment, tls, password, sources, vetted.as_deref())? {
                    Ok(settings) => settings,
                    Err(asked) => {
                        return Ok(Step::AskSecrets(Box::new(SecretsAsked {
                            unsent: self,
                            asked: vec![asked],
                            typed,
                        })));
                    }
                }
            }
            Some(tls) if follows => tls_after_clear(&environment, tls, vetted.as_deref())?,
            Some(_) | None => TlsSettings::default(),
        };
        let route = match tunnel {
            Some(tunnel) => Some(tunnel.route(&environment, sources)?),
            None => None,
        };
        let trace = Trace::of(&sent, &values)?;
        let asks = environment.kind.as_ref().map(|kind| kind.asks);
        let terms = Terms {
            environment: Some(environment.key()),
            // What the environment says rules, and then the person's is not looked at.
            proxy: route.is_none().then(|| self.proxy.with(sources)),
            route,
            tls,
            limits,
            redirects: redirects(follows, &trace, asks.unwrap_or_default()),
        };
        let ready = Ready {
            outgoing,
            terms,
            trace,
        };
        Ok(send_guard::guard(ready, environment))
    }
}

/// What is known of an [`Unsent`] once it was vetted.
pub(super) struct Way {
    /// Its network profile, or what is wrong with it; `None`, it is in no environment.
    tunnel: Option<Result<Option<Named>, NotSent>>,
    vetted: Option<Arc<Vetted>>,
}

/// The network profile that it goes through, or why it cannot be gone through, before any secret
/// is read for it.
fn usable(
    tunnel: Option<Result<Option<Named>, NotSent>>,
    environment: &OpenEnvironment,
    sources: &SecretSources,
) -> Result<Option<Usable>, NotSent> {
    let named = tunnel.transpose()?.flatten();
    named
        .map(|named| tunnel::usable(named, environment, sources))
        .transpose()
}

impl Way {
    /// What is wrong with the network profile, if something is. Reads no secret.
    pub(super) fn check(
        self,
        environment: &OpenEnvironment,
        sources: &SecretSources,
    ) -> Result<(), NotSent> {
        usable(self.tunnel, environment, sources).map(|_| ())
    }
}

/// A request that could be sent, with a word in the place of each secret of its environment.
pub(crate) struct WithWords {
    /// Who it goes to: `https://api.test`.
    pub to: String,
    pub draft: Draft,
    pub given: Option<Inherited>,
    pub values: Values,
    /// What each send makes up in it, as `$guid`. It is still written there.
    pub made_up: BTreeSet<String>,
}

fn redirects(follows: bool, trace: &Trace, asks: Asks) -> Redirects {
    if follows {
        let known = trace.known().clone();
        Redirects::Follow(Following {
            known,
            asks,
            only: None,
        })
    } else {
        Redirects::Stay
    }
}

pub(super) fn check_hosts(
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

/// What the person typed for one that was asked, by its name.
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
        let mut password = None;
        for TypedSecret { name, secret, keep } in secrets {
            // Nothing else is taken: only these were asked for.
            let Some(asked) = self.asked.iter().find(|asked| asked.name == name) else {
                continue;
            };
            match asked.of {
                SecretOf::Variable => {}
                // Whether it is the one is known only once its file is opened.
                SecretOf::ClientKey => {
                    password = Some(TypedPassword {
                        secret,
                        keep_in: asked.entry.clone().filter(|_| keep),
                    });
                    continue;
                }
            }
            if keep
                && let Some(entry) = &asked.entry
                && let Err(error) = keychain::remember(sources.keychain.as_ref(), entry, &secret)
            {
                return Err(NotSent::NotKept { name, error });
            }
            self.typed.insert(name, secret);
        }
        self.unsent.with(self.typed, password, sources)
    }
}
