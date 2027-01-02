//! The environments: the one that is chosen, what each one says, and what the variables
//! of a request are worth in it. The core reads and writes their files, keeps their secrets, and
//! decides what is asked before a send (`sends`). A value that is shown never has a secret.
//!
//! They are the person's own and those of the teams' folders that are open: an id says of which one
//! (`spelaionapi_core::folders`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaion_files::Secret;
use spelaion_files::keychain::KeychainError;
use spelaion_files::reference::ReferenceProblem;
use spelaion_files::secret_programs::ProgramHow;
use spelaion_files::secret_reading::{SecretError, SecretSources};
use spelaion_files::types::Tone;
use spelaionapi_core::collections::{Row, SaveError};
use spelaionapi_core::environments::{
    ChangeError, ENVIRONMENT_SCHEMA_VERSION, Environment, EnvironmentEntry, EnvironmentType,
    NewSecrets, NotSent, OpenEnvironment, OpenError, Renamed, RequestOf, SavedRequest, SecretAt,
    Shown, Tls, TlsFileProblem, TunnelProblem, Unsent, Value, ValueError, active_environment,
    set_active_environment,
};
use spelaionapi_core::folders::{Placed, TeamFolder};
use spelaionapi_core::made_up::{self, Example};
use spelaionapi_core::personal_folder;
use spelaionapi_core::proxy::PersonsProxy;
use spelaionapi_core::send::{Draft, IdentityProblem};
use spelaionapi_desktop_macros::command;
use tauri::{State, WebviewWindow};

use crate::answers::blocking;
use crate::cookies::keep_no_more;
use crate::error::{CmdResult, CommandError};
use crate::folders::{folders, trusted};
use crate::problems::FileProblemItem;
use crate::proxy;
use crate::requests::{Requests, chosen_file};
use crate::sends::{DraftItem, Sends};

fn personal() -> CmdResult<PathBuf> {
    personal_folder().ok_or(CommandError::NoPersonalFolder)
}

/// What the client knows an environment by.
pub(crate) fn key(id: Option<&str>) -> CmdResult<Option<String>> {
    id.map(|id| Ok(folders()?.environment_key(id)?)).transpose()
}

/// The environment that a request is sent in, as its files are now.
pub(crate) fn opened(id: Option<&str>) -> CmdResult<Option<OpenEnvironment>> {
    match id {
        Some(id) => Ok(Some(folders()?.open_environment(id)?)),
        None => Ok(None),
    }
}

/// How an environment's type looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ToneItem {
    Neutral,
    Green,
    Blue,
    Amber,
    Red,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentTypeItem {
    /// `dev`, `test` and `prod` are always there: the page has their names.
    pub id: String,
    /// `null` when no file gives it one.
    pub name: Option<String>,
    pub tone: ToneItem,
    pub asks_before_changes: bool,
    pub asks_before_every_send: bool,
}

impl From<&EnvironmentType> for EnvironmentTypeItem {
    fn from(kind: &EnvironmentType) -> Self {
        Self {
            id: kind.id.clone(),
            name: kind.name.clone(),
            tone: match kind.tone {
                Tone::Neutral => ToneItem::Neutral,
                Tone::Green => ToneItem::Green,
                Tone::Blue => ToneItem::Blue,
                Tone::Amber => ToneItem::Amber,
                Tone::Red => ToneItem::Red,
            },
            asks_before_changes: kind.asks.before_changes,
            asks_before_every_send: kind.asks.before_every_send,
        }
    }
}

/// An environment as it is named where it is chosen, and where it asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentItem {
    /// What is in a team's folder starts with the folder's id, which starts with `/`.
    pub id: String,
    pub name: String,
    /// The name of the team's folder that it is in; `null` for one of the person's.
    pub team: Option<String>,
    /// What its file has as its type, even if there is no such one.
    pub label: Option<String>,
    /// The type that `label` names.
    #[serde(rename = "type")]
    pub kind: Option<EnvironmentTypeItem>,
    /// Its file does not load: nothing is sent in it.
    pub problem: Option<FileProblemItem>,
    /// Anybody can be the servers that it sends to: it is always marked.
    pub unverified: bool,
}

impl EnvironmentItem {
    /// `team` is the folder that it is in, when it is a team's.
    fn of(entry: &EnvironmentEntry, team: Option<&TeamFolder>) -> Self {
        let says = entry.content.as_ref();
        Self {
            id: team.map_or_else(|| entry.id.clone(), |team| team.id_of(&entry.id)),
            name: entry.name().to_owned(),
            team: team.map(TeamFolder::name),
            label: says.ok().and_then(|says| says.env.clone()),
            kind: entry.kind.as_ref().map(EnvironmentTypeItem::from),
            unverified: says.is_ok_and(Environment::is_unverified),
            problem: says.err().map(FileProblemItem::from),
        }
    }
}

impl From<&OpenEnvironment> for EnvironmentItem {
    fn from(environment: &OpenEnvironment) -> Self {
        Self {
            id: environment.id_among_all(),
            name: environment.name().to_owned(),
            team: environment.team(),
            label: environment.says.env.clone(),
            kind: environment.kind.as_ref().map(EnvironmentTypeItem::from),
            problem: None,
            unverified: environment.says.is_unverified(),
        }
    }
}

/// The types that an environment of a team's folder can have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TeamTypesItem {
    /// The folder's id.
    pub id: String,
    pub types: Vec<EnvironmentTypeItem>,
    /// The network profiles that one of its environments can go through, by name.
    pub tunnels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentsState {
    /// In alphabetical order: the person's, and then each team's.
    pub environments: Vec<EnvironmentItem>,
    /// The ones that an environment of the person's can have.
    pub types: Vec<EnvironmentTypeItem>,
    /// The network profiles that an environment of the person's can go through, by name.
    pub tunnels: Vec<String>,
    /// The same of each team's folder.
    pub teams: Vec<TeamTypesItem>,
    /// What is of none of them.
    pub problems: Vec<FileProblemItem>,
    /// The one that was chosen last. It may not be there any more: nothing is sent in it then,
    /// and never in another one, nor in none.
    pub active: Option<String>,
}

#[command]
pub async fn list_environments() -> CmdResult<EnvironmentsState> {
    blocking(|| {
        let folders = folders()?;
        let all = folders.load_environments();
        let types = |types: &[EnvironmentType]| types.iter().map(Into::into).collect();
        let own = all.own.environments.iter();
        let mut state = EnvironmentsState {
            environments: own.map(|one| EnvironmentItem::of(one, None)).collect(),
            types: types(&all.own.types),
            tunnels: folders.tunnels(""),
            teams: Vec::new(),
            problems: all.own.problems.iter().map(FileProblemItem::from).collect(),
            active: active_environment(&personal()?),
        };
        for (team, loaded) in &all.teams {
            let theirs = loaded.environments.iter();
            let theirs = theirs.map(|one| EnvironmentItem::of(one, Some(team)));
            state.environments.extend(theirs);
            // What is wrong with the person's own types is said once.
            let problems = loaded.problems.iter().map(FileProblemItem::from);
            for problem in problems {
                if !state.problems.contains(&problem) {
                    state.problems.push(problem);
                }
            }
            state.teams.push(TeamTypesItem {
                id: team.id(),
                types: types(&loaded.types),
                tunnels: folders.tunnels(&team.id()),
            });
        }
        Ok(state)
    })
    .await
}

/// Keeps the one that is chosen, for the next time that the app starts. `null`: none.
#[command]
pub async fn choose_environment(id: Option<String>) -> CmdResult<()> {
    blocking(move || {
        set_active_environment(&personal()?, id.as_deref()).map_err(|error| {
            CommandError::NotSaved {
                detail: error.to_string(),
            }
        })
    })
    .await
}

/// What a variable is worth in an environment's file: a text, or where its secret is.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum ValueItem {
    Text(String),
    /// `keychain`, `prompt`…: never the secret.
    Secret(String),
}

/// The certificates that an environment names, by their files.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TlsItem {
    pub authorities: Vec<String>,
    pub client_certificate: Option<String>,
    pub client_key: Option<String>,
    /// Where the password of that key is, as a secret's: never the password.
    pub client_key_password: Option<String>,
    /// `false`: its servers are not verified. `null`: its file does not say, and they are.
    pub verify: Option<bool>,
}

impl From<Tls> for TlsItem {
    fn from(tls: Tls) -> Self {
        Self {
            authorities: tls.authorities,
            client_certificate: tls.client_certificate,
            client_key: tls.client_key,
            client_key_password: tls.client_key_password.map(|SecretAt { secret }| secret),
            verify: tls.verify,
        }
    }
}

impl From<TlsItem> for Tls {
    fn from(tls: TlsItem) -> Self {
        Self {
            authorities: tls.authorities,
            client_certificate: tls.client_certificate,
            client_key: tls.client_key,
            client_key_password: tls.client_key_password.map(|secret| SecretAt { secret }),
            verify: tls.verify,
        }
    }
}

/// What an environment's file says. A text of it may be a secret that the person wrote there: it
/// has no `Debug`.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentSaysItem {
    pub name: Option<String>,
    pub description: Option<String>,
    pub label: Option<String>,
    pub tunnel: Option<String>,
    /// Where its secrets may go; `null` for anywhere.
    pub hosts: Option<Vec<String>>,
    pub tls: Option<TlsItem>,
    pub variables: BTreeMap<String, ValueItem>,
}

impl From<Environment> for EnvironmentSaysItem {
    fn from(says: Environment) -> Self {
        let value = |value| match value {
            Value::Text(text) => ValueItem::Text(text),
            Value::Secret(SecretAt { secret }) => ValueItem::Secret(secret),
        };
        let variables = says.variables.into_iter();
        Self {
            name: says.name,
            description: says.description,
            label: says.env,
            tunnel: says.tunnel,
            hosts: says.hosts,
            tls: says.tls.map(Into::into),
            variables: variables.map(|(name, one)| (name, value(one))).collect(),
        }
    }
}

impl From<EnvironmentSaysItem> for Environment {
    fn from(says: EnvironmentSaysItem) -> Self {
        let value = |value| match value {
            ValueItem::Text(text) => Value::Text(text),
            ValueItem::Secret(secret) => Value::Secret(SecretAt { secret }),
        };
        let variables = says.variables.into_iter();
        Self {
            schema_version: ENVIRONMENT_SCHEMA_VERSION,
            name: says.name,
            description: says.description,
            env: says.label,
            tunnel: says.tunnel,
            hosts: says.hosts,
            tls: says.tls.map(Into::into),
            variables: variables.map(|(name, one)| (name, value(one))).collect(),
        }
    }
}

/// What the file of an environment says, to be edited.
#[command]
pub async fn open_environment(id: String) -> CmdResult<EnvironmentSaysItem> {
    blocking(move || {
        let says = folders()?.read_environment(&id)?;
        Ok(says.into())
    })
    .await
}

/// Makes a new one with nothing in it, and answers with its id: in the team's folder `inside`, or
/// with `null` one of the person's.
#[command]
pub async fn create_environment(
    name: String,
    inside: Option<String>,
    sends: State<'_, Sends>,
) -> CmdResult<String> {
    let client = sends.client().clone();
    blocking(move || Ok(folders()?.create_environment(inside.as_deref(), &name, &client)?)).await
}

/// The secret that the person typed for a variable. It has no `Debug`.
#[derive(Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NewSecretItem {
    pub name: String,
    pub secret: String,
}

#[derive(Debug, Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RenamedVariableItem {
    pub from: String,
    pub to: String,
}

/// Makes the environment `id` say `now`, if its file still says `was`. The secrets that are typed
/// go to the keychain, and the one of a variable that has another name goes on with it.
/// `key_password` is the one of its client certificate.
#[command]
pub async fn save_environment(
    id: String,
    was: EnvironmentSaysItem,
    now: EnvironmentSaysItem,
    typed: Vec<NewSecretItem>,
    renamed: Vec<RenamedVariableItem>,
    key_password: Option<String>,
) -> CmdResult<()> {
    let typed = typed.into_iter();
    let renamed = renamed.into_iter();
    let new = NewSecrets {
        variables: typed
            .map(|one| (one.name, Secret::new(one.secret)))
            .collect(),
        renamed: renamed
            .map(|RenamedVariableItem { from, to }| Renamed { from, to })
            .collect(),
        key_password: key_password.map(Secret::new),
    };
    blocking(move || {
        let keychain = SecretSources::system().keychain;
        folders()?
            .save_environment_with(&id, &was.into(), &now.into(), &new, keychain.as_ref())
            .map_err(CommandError::from)
    })
    .await
}

/// Asks the person for the file of a certificate or of a key, in the system's own dialog, and says
/// where it is. `null` when they closed the dialog. Nothing of it is read.
#[command]
pub async fn choose_certificate_file(window: WebviewWindow) -> CmdResult<Option<String>> {
    let chosen = chosen_file(window).await?;
    Ok(chosen.map(|path| path.display().to_string()))
}

/// Deletes an environment, and the secrets that are only its own. Its cookies go with it.
#[command]
pub async fn delete_environment(id: String, sends: State<'_, Sends>) -> CmdResult<()> {
    let client = sends.client().clone();
    blocking(move || {
        let key = key(Some(&id))?;
        // Before it, as its secrets: if they cannot be deleted, nor is it.
        if let Some(key) = &key {
            keep_no_more(&client, key)?;
        }
        let keychain = SecretSources::system().keychain;
        folders()?
            .delete_environment(&id, keychain.as_ref())
            .map_err(CommandError::from)?;
        client.clear_cookies(key);
        Ok(())
    })
    .await
}

/// What a variable is worth, as it can be shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WorthItem {
    Text {
        text: String,
    },
    /// A text that may be a secret.
    Hidden,
    /// Where it is read when it is sent.
    Secret {
        reference: String,
    },
    /// Nothing gives it a value.
    None,
    /// The `${…}` of its text that are worth nothing.
    Missing {
        missing: Vec<String>,
    },
    UserFile {
        problem: FileProblemItem,
    },
}

impl From<Shown> for WorthItem {
    fn from(shown: Shown) -> Self {
        match shown {
            Shown::Text(text) => Self::Text { text },
            Shown::Hidden => Self::Hidden,
            Shown::Secret { reference } => Self::Secret { reference },
            Shown::None => Self::None,
            Shown::Missing(missing) => Self::Missing { missing },
            Shown::UserFile(problem) => Self::UserFile {
                problem: (&problem).into(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UsedVariableItem {
    pub name: String,
    pub worth: WorthItem,
}

/// The variables that a tab's request uses, with what its folders give, and what each one is
/// worth where it would be sent. Reads no secret.
#[command]
pub async fn variables_used(
    draft: DraftItem,
    requests: State<'_, Requests>,
) -> CmdResult<Vec<UsedVariableItem>> {
    let unsent = unsent(draft, &requests).await?;
    blocking(move || told(unsent, &SecretSources::system())).await
}

/// Every variable that a request can use where it would be sent, in order, and what each one is
/// worth there. Reads no secret.
#[command]
pub async fn variables_of(environment: Option<String>) -> CmdResult<Vec<UsedVariableItem>> {
    blocking(move || match opened(environment.as_deref())? {
        Some(environment) => all_variables(environment, &SecretSources::system()),
        None => Ok(Vec::new()),
    })
    .await
}

/// What can be made up when a request is sent, and what it could be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MadeUpItem {
    /// With its `$`, and without its braces.
    pub name: String,
    pub example: String,
}

#[command]
pub async fn made_up_values() -> CmdResult<Vec<MadeUpItem>> {
    let item = |Example { name, example }| MadeUpItem { name, example };
    Ok(made_up::examples().into_iter().map(item).collect())
}

/// What can be told of a variable is the core's to say, of those that a request uses: this one
/// uses them all, and is never sent.
fn all_variables(
    environment: OpenEnvironment,
    sources: &SecretSources,
) -> CmdResult<Vec<UsedVariableItem>> {
    let names = environment.says.variables.keys();
    let all: String = names.map(|name| format!("{{{{{name}}}}}")).collect();
    let request = Unsent {
        draft: Draft {
            headers: vec![Row::new("all", all)],
            ..Draft::default()
        },
        given: None,
        environment: Some(environment),
        request: RequestOf::New,
        // It is never sent.
        proxy: PersonsProxy::directly(),
        trusted: None,
    };
    told(request, sources)
}

fn told(unsent: Unsent, sources: &SecretSources) -> CmdResult<Vec<UsedVariableItem>> {
    let used = unsent.variables(sources).map_err(NotSent::Draft)?;
    let item = |(name, shown): (String, Shown)| UsedVariableItem {
        name,
        worth: shown.into(),
    };
    Ok(used.into_iter().map(item).collect())
}

/// What a tab has, with what its file and its folders say, and the environment that it names.
pub(crate) async fn unsent(draft: DraftItem, requests: &State<'_, Requests>) -> CmdResult<Unsent> {
    let (says, given) = match draft.folder.clone() {
        Some(folder) => {
            let (says, given) = Requests::to_send(requests, folder, draft.saved.clone()).await?;
            (says, Some(given))
        }
        None => (None, None),
    };
    blocking(move || {
        Ok(Unsent {
            environment: opened(draft.environment.as_deref())?,
            // What the tab was given of its file, for the core to look at.
            request: match (&draft.saved, says) {
                (None, _) => RequestOf::New,
                (Some(shown), Some(says)) => RequestOf::Saved(Box::new(SavedRequest {
                    // Its folder says of which team it is.
                    id: Placed::read(&shown.id).id,
                    says,
                })),
                (Some(shown), None) => {
                    let file = shown.id.clone().into();
                    return Err(SaveError::Changed { file }.into());
                }
            },
            proxy: proxy::persons()?,
            trusted: Some(trusted()?),
            draft: draft.into(),
            given,
        })
    })
    .await
}

/// Why a text does not say where a secret is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ReferenceProblemItem {
    NotAReference,
    Vault,
    ReservedName,
    RunsAProgram,
}

impl From<ReferenceProblem> for ReferenceProblemItem {
    fn from(problem: ReferenceProblem) -> Self {
        match problem {
            ReferenceProblem::NotAReference => Self::NotAReference,
            ReferenceProblem::Vault => Self::Vault,
            ReferenceProblem::ReservedName => Self::ReservedName,
            ReferenceProblem::RunsAProgram => Self::RunsAProgram,
        }
    }
}

/// Why a secret was not read or not kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SecretProblemItem {
    NoKeychain,
    Keychain {
        detail: String,
    },
    /// The keychain took it, and does not have it.
    NotKept,
    /// A variable of the app's own environment.
    NoVariable {
        variable: String,
    },
    NotRun {
        program: String,
        detail: String,
    },
    Exited {
        program: String,
        status: String,
        /// The start of what it said, for the person only.
        said: Option<String>,
    },
    /// It was stopped, and nothing of it is left.
    TimedOut {
        program: String,
        seconds: u32,
    },
    /// Not said to be stopped: it, or something it started, may still be running (`sudo` runs a
    /// program as another user, which is not ours to stop).
    PartlyStopped {
        program: String,
        seconds: u32,
    },
    NotText {
        program: String,
    },
    PrintedNothing,
}

impl From<KeychainError> for SecretProblemItem {
    fn from(error: KeychainError) -> Self {
        match error {
            KeychainError::Unavailable => Self::NoKeychain,
            KeychainError::Failed { message, .. } => Self::Keychain { detail: message },
            KeychainError::NotKept { .. } => Self::NotKept,
        }
    }
}

impl From<SecretError> for SecretProblemItem {
    fn from(error: SecretError) -> Self {
        match error {
            SecretError::Keychain(error) => error.into(),
            SecretError::Env { variable } => Self::NoVariable { variable },
            SecretError::Program(failure) => match failure.how {
                ProgramHow::NotRun { program, detail } => Self::NotRun { program, detail },
                ProgramHow::Exited { program, status } => Self::Exited {
                    program,
                    status,
                    said: failure.error_output,
                },
                ProgramHow::TimedOut { program, limit } => Self::TimedOut {
                    program,
                    seconds: u32::try_from(limit.as_secs()).unwrap_or(u32::MAX),
                },
                ProgramHow::PartlyStopped { program, limit } => Self::PartlyStopped {
                    program,
                    seconds: u32::try_from(limit.as_secs()).unwrap_or(u32::MAX),
                },
                ProgramHow::NotText { program } => Self::NotText { program },
                ProgramHow::NoSecret => Self::PrintedNothing,
            },
        }
    }
}

/// Why a certificate or a key is not used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TlsFileProblemItem {
    NoValue,
    NotWhole,
    NotThere,
    NotAFile,
    Outside,
    Unreadable {
        detail: String,
    },
    NoCertificate,
    NoKey,
    WrongPassword,
    /// It was not read from where the environment says.
    PasswordNotRead {
        problem: SecretProblemItem,
    },
    UnknownEncryption,
    TooMuchWork,
    BadPfx,
    AnotherKey,
    BadKey,
    BadCertificate,
}

impl From<TlsFileProblem> for TlsFileProblemItem {
    fn from(problem: TlsFileProblem) -> Self {
        match problem {
            TlsFileProblem::NoValue => Self::NoValue,
            TlsFileProblem::NotWhole => Self::NotWhole,
            TlsFileProblem::NotThere => Self::NotThere,
            TlsFileProblem::NotAFile => Self::NotAFile,
            TlsFileProblem::Outside => Self::Outside,
            TlsFileProblem::Unreadable { detail } => Self::Unreadable { detail },
            TlsFileProblem::NoCertificate => Self::NoCertificate,
            TlsFileProblem::NoKey => Self::NoKey,
            TlsFileProblem::WrongPassword => Self::WrongPassword,
            TlsFileProblem::PasswordNotRead(error) => Self::PasswordNotRead {
                problem: error.into(),
            },
            TlsFileProblem::UnknownEncryption => Self::UnknownEncryption,
            TlsFileProblem::TooMuchWork => Self::TooMuchWork,
            TlsFileProblem::BadPfx => Self::BadPfx,
            TlsFileProblem::Identity(IdentityProblem::AnotherKey) => Self::AnotherKey,
            TlsFileProblem::Identity(IdentityProblem::BadKey) => Self::BadKey,
            TlsFileProblem::Identity(IdentityProblem::BadCertificate) => Self::BadCertificate,
        }
    }
}

/// Why the network profile of an environment is not gone through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TunnelProblemItem {
    NotThere,
    DoesNotLoad {
        problem: FileProblemItem,
    },
    Link {
        file: String,
    },
    Ssm,
    Kubernetes,
    /// A program that has to run before it opens, and that is not run.
    Before {
        program: String,
    },
    /// A team's file, in this field.
    RunsAProgram {
        field: String,
    },
    Missing {
        field: String,
        missing: Vec<String>,
    },
    Empty {
        field: String,
    },
    NotWhole {
        field: String,
    },
    Reference {
        field: String,
        problem: ReferenceProblemItem,
    },
    Secret {
        field: String,
        problem: SecretProblemItem,
    },
    Folder {
        detail: String,
    },
}

impl From<TunnelProblem> for TunnelProblemItem {
    fn from(problem: TunnelProblem) -> Self {
        match problem {
            TunnelProblem::NotThere => Self::NotThere,
            TunnelProblem::DoesNotLoad(problem) => Self::DoesNotLoad {
                problem: (&problem).into(),
            },
            TunnelProblem::Link(file) => Self::Link {
                file: file.display().to_string(),
            },
            TunnelProblem::Ssm => Self::Ssm,
            TunnelProblem::Kubernetes => Self::Kubernetes,
            TunnelProblem::Before { program } => Self::Before { program },
            TunnelProblem::RunsAProgram { field } => Self::RunsAProgram { field },
            TunnelProblem::Missing { field, missing } => Self::Missing { field, missing },
            TunnelProblem::Empty { field } => Self::Empty { field },
            TunnelProblem::NotWhole { field } => Self::NotWhole { field },
            TunnelProblem::Reference { field, problem } => Self::Reference {
                field,
                problem: problem.into(),
            },
            TunnelProblem::Secret { field, error } => Self::Secret {
                field,
                problem: error.into(),
            },
            TunnelProblem::Folder { detail } => Self::Folder { detail },
        }
    }
}

/// Why a request is not sent in its environment, when it is not for how it is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NotInEnvironmentItem {
    /// The `${…}` of a variable's text that are worth nothing.
    Missing {
        name: String,
        missing: Vec<String>,
    },
    UserFile {
        problem: FileProblemItem,
    },
    Reference {
        name: String,
        problem: ReferenceProblemItem,
    },
    Secret {
        name: String,
        problem: SecretProblemItem,
    },
    NotKept {
        name: String,
        problem: SecretProblemItem,
    },
    Folder {
        detail: String,
    },
    AnotherTeams,
    /// Something of the team in `folder` has to be reviewed first.
    NotTrusted {
        folder: String,
    },
    /// What the person trusts could not be read.
    Trust {
        detail: String,
    },
    /// The network profile that it goes through cannot be used.
    Tunnel {
        name: String,
        problem: TunnelProblemItem,
    },
    SecretInFileName {
        name: String,
    },
    SecretInHost {
        name: String,
    },
    SecretElsewhere {
        names: Vec<String>,
        to: String,
    },
    CertificateElsewhere {
        to: String,
    },
    TlsFile {
        file: String,
        problem: TlsFileProblemItem,
    },
    NotHost {
        host: String,
    },
    Changed,
}

impl From<NotSent> for CommandError {
    fn from(error: NotSent) -> Self {
        let problem = match error {
            NotSent::Draft(problem) => {
                return Self::NotSent {
                    problem: problem.into(),
                };
            }
            NotSent::Value(ValueError::None { name }) => {
                return Self::NotSent {
                    problem: crate::sends::DraftProblemItem::Variable { name },
                };
            }
            NotSent::Value(ValueError::Missing { name, missing }) => {
                NotInEnvironmentItem::Missing { name, missing }
            }
            NotSent::Value(ValueError::UserFile(problem)) | NotSent::UserFile(problem) => {
                NotInEnvironmentItem::UserFile {
                    problem: (&problem).into(),
                }
            }
            NotSent::Value(ValueError::Reference { name, problem }) => {
                NotInEnvironmentItem::Reference {
                    name,
                    problem: problem.into(),
                }
            }
            NotSent::Value(ValueError::Secret { name, error }) => NotInEnvironmentItem::Secret {
                name,
                problem: error.into(),
            },
            NotSent::Value(ValueError::Folder { detail }) => {
                NotInEnvironmentItem::Folder { detail }
            }
            NotSent::NotKept { name, error } => NotInEnvironmentItem::NotKept {
                name,
                problem: error.into(),
            },
            NotSent::AnotherTeams => NotInEnvironmentItem::AnotherTeams,
            NotSent::NotTrusted(review) => NotInEnvironmentItem::NotTrusted {
                folder: review.root().display().to_string(),
            },
            NotSent::Trust(error) => NotInEnvironmentItem::Trust {
                detail: error.to_string(),
            },
            NotSent::Tunnel { name, problem } => NotInEnvironmentItem::Tunnel {
                name,
                problem: (*problem).into(),
            },
            NotSent::SecretInFileName { name } => NotInEnvironmentItem::SecretInFileName { name },
            NotSent::SecretInHost { name } => NotInEnvironmentItem::SecretInHost { name },
            NotSent::SecretElsewhere { names, to } => {
                NotInEnvironmentItem::SecretElsewhere { names, to }
            }
            NotSent::CertificateElsewhere { to } => {
                NotInEnvironmentItem::CertificateElsewhere { to }
            }
            NotSent::TlsFile { file, problem, .. } => NotInEnvironmentItem::TlsFile {
                file,
                problem: problem.into(),
            },
            NotSent::NotHost { host } => NotInEnvironmentItem::NotHost { host },
            NotSent::EnvironmentChanged => NotInEnvironmentItem::Changed,
        };
        Self::NotInEnvironment {
            problem: Box::new(problem),
        }
    }
}

impl From<OpenError> for CommandError {
    fn from(error: OpenError) -> Self {
        match error {
            OpenError::NoEnvironment { id } => Self::NoEnvironment { id },
            OpenError::DoesNotLoad(problem) => Self::EnvironmentDoesNotLoad {
                problem: (&problem).into(),
            },
        }
    }
}

impl From<ChangeError> for CommandError {
    fn from(error: ChangeError) -> Self {
        match error {
            ChangeError::File(error) => SaveError::into(error),
            ChangeError::SecretsNotKept(error) => Self::SecretsNotKept {
                problem: error.into(),
            },
            ChangeError::SecretsNotForgotten(error) => Self::SecretsNotForgotten {
                problem: error.into(),
            },
            ChangeError::NotPutBack { why, keychain } => Self::PasswordsNotPutBack {
                error: Box::new((*why).into()),
                problem: keychain.into(),
            },
            ChangeError::InUse { name, by } => Self::ProfileInUse {
                name,
                by: by.iter().map(Into::into).collect(),
            },
            ChangeError::KeychainDidNotAnswer(error) => Self::KeychainDidNotAnswer {
                problem: error.into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spelaion_files::secret_programs::ProgramFailure;
    use spelaionapi_core::environments::EnvironmentsFolder;

    /// Its text says that something may still be running, never that all of it was stopped.
    #[test]
    fn a_program_that_may_still_be_running_is_not_told_as_stopped() {
        let problem = SecretProblemItem::from(SecretError::Program(ProgramFailure::new(
            ProgramHow::PartlyStopped {
                program: "sh".into(),
                limit: std::time::Duration::from_secs(30),
            },
        )));
        let expected = SecretProblemItem::PartlyStopped {
            program: "sh".into(),
            seconds: 30,
        };
        assert_eq!(problem, expected);
    }

    #[test]
    fn every_variable_of_an_environment_is_told_without_its_secrets() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("environments")).unwrap();
        let plain: String = (0..1_000)
            .map(|at| format!("v{at:04} = \"{at}\"\n"))
            .collect();
        let text = format!(
            "schema_version = 1\n[variables]\n{plain}password = \"hunter2\"\ntoken = {{ secret = \"keychain\" }}\n"
        );
        std::fs::write(dir.path().join("environments/e.toml"), text).unwrap();
        let folder = EnvironmentsFolder::personal(dir.path());
        let told = all_variables(folder.open("e").unwrap(), &SecretSources::system()).unwrap();
        assert_eq!(told.len(), 1_002);
        let worth = |name: &str| &told.iter().find(|one| one.name == name).unwrap().worth;
        let text = "7".to_owned();
        assert_eq!(worth("v0007"), &WorthItem::Text { text });
        assert_eq!(worth("password"), &WorthItem::Hidden);
        let reference = "keychain".to_owned();
        assert_eq!(worth("token"), &WorthItem::Secret { reference });
        assert!(!format!("{told:?}").contains("hunter2"));
    }
}
