//! The person's environments: the one that is chosen, what each one says, and what the variables
//! of a request are worth in it. The core reads and writes their files, keeps their secrets, and
//! decides what is asked before a send (`sends`). A value that is shown never has a secret.
//!
//! Only the person's own: a team's folder is opened once the app can show its review (`trust`).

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
use spelaionapi_core::collections::SaveError;
use spelaionapi_core::environments::{
    ChangeError, ENVIRONMENT_SCHEMA_VERSION, Environment, EnvironmentEntry, EnvironmentType,
    EnvironmentsFolder, NotSent, OpenEnvironment, OpenError, Renamed, RequestOf, SavedRequest,
    SecretAt, Shown, Tls, TlsFileProblem, Unsent, Value, ValueError, active_environment,
    set_active_environment,
};
use spelaionapi_core::personal_folder;
use spelaionapi_core::send::IdentityProblem;
use spelaionapi_core::trust::TrustedFolders;
use spelaionapi_desktop_macros::command;
use tauri::{State, WebviewWindow};

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::problems::FileProblemItem;
use crate::requests::{Requests, chosen_file};
use crate::sends::{DraftItem, Sends};

fn personal() -> CmdResult<PathBuf> {
    personal_folder().ok_or(CommandError::NoPersonalFolder)
}

fn folder() -> CmdResult<EnvironmentsFolder> {
    Ok(EnvironmentsFolder::personal(&personal()?))
}

/// What the client knows an environment by.
pub(crate) fn key(id: Option<&str>) -> CmdResult<Option<String>> {
    id.map(|id| Ok(folder()?.key(id))).transpose()
}

/// The environment that a request is sent in, as its files are now.
pub(crate) fn opened(id: Option<&str>) -> CmdResult<Option<OpenEnvironment>> {
    match id {
        Some(id) => Ok(Some(folder()?.open(id)?)),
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
    pub id: String,
    pub name: String,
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

impl From<&EnvironmentEntry> for EnvironmentItem {
    fn from(entry: &EnvironmentEntry) -> Self {
        let says = entry.content.as_ref();
        Self {
            id: entry.id.clone(),
            name: entry.name().to_owned(),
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
            id: environment.id.clone(),
            name: environment.name().to_owned(),
            label: environment.says.env.clone(),
            kind: environment.kind.as_ref().map(EnvironmentTypeItem::from),
            problem: None,
            unverified: environment.says.is_unverified(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentsState {
    /// In alphabetical order.
    pub environments: Vec<EnvironmentItem>,
    /// The ones that an environment can have.
    pub types: Vec<EnvironmentTypeItem>,
    /// What is of none of them.
    pub problems: Vec<FileProblemItem>,
    /// The one that was chosen last. It may not be there any more: nothing is sent in it then,
    /// and never in another one, nor in none.
    pub active: Option<String>,
}

#[command]
pub async fn list_environments() -> CmdResult<EnvironmentsState> {
    blocking(|| {
        let loaded = folder()?.load();
        Ok(EnvironmentsState {
            environments: loaded
                .environments
                .iter()
                .map(EnvironmentItem::from)
                .collect(),
            types: loaded.types.iter().map(EnvironmentTypeItem::from).collect(),
            problems: loaded.problems.iter().map(FileProblemItem::from).collect(),
            active: active_environment(&personal()?),
        })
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
    /// `false`: its servers are not verified. `null`: its file does not say, and they are.
    pub verify: Option<bool>,
}

impl From<Tls> for TlsItem {
    fn from(tls: Tls) -> Self {
        Self {
            authorities: tls.authorities,
            client_certificate: tls.client_certificate,
            client_key: tls.client_key,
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
        let loaded = folder()?.load().environments;
        match loaded.into_iter().find(|one| one.id == id) {
            Some(entry) => {
                let says = entry.content.map_err(OpenError::DoesNotLoad)?;
                Ok(says.into())
            }
            None => Err(OpenError::NoEnvironment { id }.into()),
        }
    })
    .await
}

/// Makes a new one with nothing in it, and answers with its id.
#[command]
pub async fn create_environment(name: String) -> CmdResult<String> {
    blocking(move || Ok(folder()?.create(&name)?)).await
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
#[command]
pub async fn save_environment(
    id: String,
    was: EnvironmentSaysItem,
    now: EnvironmentSaysItem,
    typed: Vec<NewSecretItem>,
    renamed: Vec<RenamedVariableItem>,
) -> CmdResult<()> {
    let typed = typed.into_iter();
    let typed = typed
        .map(|one| (one.name, Secret::new(one.secret)))
        .collect();
    let renamed: Vec<Renamed> = renamed
        .into_iter()
        .map(|RenamedVariableItem { from, to }| Renamed { from, to })
        .collect();
    blocking(move || {
        let keychain = SecretSources::system().keychain;
        folder()?
            .save(
                &id,
                &was.into(),
                &now.into(),
                &typed,
                &renamed,
                keychain.as_ref(),
            )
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
    let key = key(Some(&id))?;
    blocking(move || {
        let keychain = SecretSources::system().keychain;
        folder()?
            .delete(&id, keychain.as_ref())
            .map_err(CommandError::from)
    })
    .await?;
    sends.client().clear_cookies(key);
    Ok(())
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
    blocking(move || {
        let used = unsent
            .variables(&SecretSources::system())
            .map_err(NotSent::Draft)?;
        Ok(used
            .into_iter()
            .map(|(name, shown)| UsedVariableItem {
                name,
                worth: shown.into(),
            })
            .collect())
    })
    .await
}

/// What a tab has, with what its file and its folders say, and the environment that it names.
pub(crate) async fn unsent(draft: DraftItem, requests: &State<'_, Requests>) -> CmdResult<Unsent> {
    let (saved, given) = match draft.folder.clone() {
        Some(folder) => {
            let (saved, given) = Requests::to_send(requests, folder, draft.saved.clone()).await?;
            (saved, Some(given))
        }
        None => (None, None),
    };
    blocking(move || {
        Ok(Unsent {
            environment: opened(draft.environment.as_deref())?,
            // What the tab was given of its file, for the core to look at.
            request: match (draft.saved.clone(), saved.clone()) {
                (None, _) => RequestOf::New,
                (Some(id), Some(says)) => RequestOf::Saved(Box::new(SavedRequest { id, says })),
                (Some(id), None) => return Err(SaveError::Changed { file: id.into() }.into()),
            },
            trusted: Some(TrustedFolders::new(&personal()?)),
            draft: draft.with(saved),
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
    TimedOut {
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
    Unreadable { detail: String },
    NoCertificate,
    NoKey,
    KeyWithPassword,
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
            TlsFileProblem::KeyWithPassword => Self::KeyWithPassword,
            TlsFileProblem::Identity(IdentityProblem::AnotherKey) => Self::AnotherKey,
            TlsFileProblem::Identity(IdentityProblem::BadKey) => Self::BadKey,
            TlsFileProblem::Identity(IdentityProblem::BadCertificate) => Self::BadCertificate,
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
    TunnelNotYet,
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
            NotSent::TunnelNotYet => NotInEnvironmentItem::TunnelNotYet,
            NotSent::SecretInFileName { name } => NotInEnvironmentItem::SecretInFileName { name },
            NotSent::SecretInHost { name } => NotInEnvironmentItem::SecretInHost { name },
            NotSent::SecretElsewhere { names, to } => {
                NotInEnvironmentItem::SecretElsewhere { names, to }
            }
            NotSent::CertificateElsewhere { to } => {
                NotInEnvironmentItem::CertificateElsewhere { to }
            }
            NotSent::TlsFile { file, problem } => NotInEnvironmentItem::TlsFile {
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
        }
    }
}
