//! The collections and environments of Postman, of Insomnia and of Bruno, brought here. The core
//! reads them (`spelaionapi_core::importing`) and writes them (`spelaionapi_core::postman`); what
//! was read stays here between the two, and the page only gets what there is of it: a name or a
//! count, and never what a secret is worth.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaion_files::FileOf;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::collections::CollectionsFolder;
use spelaionapi_core::environments::EnvironmentsFolder;
use spelaionapi_core::importing::read_files;
use spelaionapi_core::personal_folder;
use spelaionapi_core::postman::{Import, LeftOut, NotPostman, SecretsGo, What};
use spelaionapi_desktop_macros::command;
use tauri::{State, WebviewWindow};

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::problems::FileProblemItem;
use crate::requests::{Requests, chosen_files};

/// What was read last, until it is written or let go.
#[derive(Clone, Default)]
pub struct ReadImport(Arc<Mutex<Pending>>);

#[derive(Default)]
struct Pending {
    /// How many were read: a dialog only writes what it shows.
    turn: u32,
    import: Option<Arc<Import>>,
}

impl ReadImport {
    fn pending(&self) -> MutexGuard<'_, Pending> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, import: Import) -> u32 {
        let mut pending = self.pending();
        pending.turn += 1;
        pending.import = Some(Arc::new(import));
        pending.turn
    }

    fn of(&self, turn: u32) -> Option<Arc<Import>> {
        let pending = self.pending();
        (pending.turn == turn).then(|| pending.import.clone())?
    }

    fn forget(&self, turn: u32) {
        let mut pending = self.pending();
        if pending.turn == turn {
            pending.import = None;
        }
    }
}

/// What some files have, before anything is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PostmanItem {
    /// What it is written by.
    pub turn: u32,
    pub collections: Vec<PostmanCollectionItem>,
    pub environments: Vec<PostmanEnvironmentItem>,
    pub left_out: Vec<PostmanLeftOutItem>,
    /// The variables that the requests use and that no environment has.
    pub no_value: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PostmanCollectionItem {
    pub name: String,
    #[specta(type = Number)]
    pub folders: usize,
    #[specta(type = Number)]
    pub requests: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PostmanEnvironmentItem {
    pub name: String,
    #[specta(type = Number)]
    pub variables: usize,
    /// The names of the ones that are secret.
    pub secrets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct PostmanLeftOutItem {
    /// The names of what it is in, from the collection in.
    pub place: Vec<String>,
    pub what: PostmanWhatItem,
}

/// What is not here as it was in its program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PostmanWhatItem {
    Script,
    Examples {
        #[specta(type = Number)]
        count: usize,
    },
    Auth {
        name: String,
    },
    SecondCredential {
        name: String,
    },
    BodyNotSent,
    BodyOff,
    BodyKind {
        name: String,
    },
    File {
        name: String,
    },
    Row {
        name: String,
    },
    VariableOff {
        name: String,
    },
    FolderVariable {
        name: String,
    },
    FolderVariableMoved {
        from: String,
        to: String,
    },
    Renamed {
        from: String,
        to: String,
    },
    Dynamic {
        from: String,
        to: String,
    },
    PathVariable {
        name: String,
    },
    Nested {
        name: String,
    },
    UserOfServer {
        name: String,
    },
    SecretOfServer {
        name: String,
    },
    TooLong {
        name: String,
    },
    Braces,
    Fragment,
    Setting {
        name: String,
    },
    VerificationOff,
    Certificate,
    Proxy,
    Refused {
        problem: Box<FileProblemItem>,
    },
    RequestKind {
        name: String,
    },
    Checks {
        #[specta(type = Number)]
        count: usize,
    },
    TakenFromAnswer {
        name: String,
    },
    Part {
        name: String,
    },
    NotRead {
        name: String,
    },
}

impl From<&What> for PostmanWhatItem {
    fn from(what: &What) -> Self {
        let own = |name: &String| name.clone();
        match what {
            What::Script => Self::Script,
            What::Examples(count) => Self::Examples { count: *count },
            What::Auth(name) => Self::Auth { name: own(name) },
            What::SecondCredential(name) => Self::SecondCredential { name: own(name) },
            What::BodyNotSent => Self::BodyNotSent,
            What::BodyOff => Self::BodyOff,
            What::BodyKind(name) => Self::BodyKind { name: own(name) },
            What::File(name) => Self::File { name: own(name) },
            What::Row(name) => Self::Row { name: own(name) },
            What::VariableOff(name) => Self::VariableOff { name: own(name) },
            What::FolderVariable(name) => Self::FolderVariable { name: own(name) },
            What::FolderVariableMoved { from, to } => Self::FolderVariableMoved {
                from: own(from),
                to: own(to),
            },
            What::Renamed { from, to } => Self::Renamed {
                from: own(from),
                to: own(to),
            },
            What::Dynamic { from, to } => Self::Dynamic {
                from: own(from),
                to: own(to),
            },
            What::PathVariable(name) => Self::PathVariable { name: own(name) },
            What::Nested(name) => Self::Nested { name: own(name) },
            What::UserOfServer(name) => Self::UserOfServer { name: own(name) },
            What::SecretOfServer(name) => Self::SecretOfServer { name: own(name) },
            What::TooLong(name) => Self::TooLong { name: own(name) },
            What::Braces => Self::Braces,
            What::Fragment => Self::Fragment,
            What::Setting(name) => Self::Setting { name: own(name) },
            What::VerificationOff => Self::VerificationOff,
            What::Certificate => Self::Certificate,
            What::Proxy => Self::Proxy,
            What::Refused(problem) => Self::Refused {
                problem: Box::new(problem.into()),
            },
            What::RequestKind(name) => Self::RequestKind { name: own(name) },
            What::Checks(count) => Self::Checks { count: *count },
            What::TakenFromAnswer(name) => Self::TakenFromAnswer { name: own(name) },
            What::Part(name) => Self::Part { name: own(name) },
            What::NotRead(name) => Self::NotRead { name: own(name) },
        }
    }
}

impl From<&LeftOut> for PostmanLeftOutItem {
    fn from(LeftOut { place, what }: &LeftOut) -> Self {
        Self {
            place: place.clone(),
            what: what.into(),
        }
    }
}

impl PostmanItem {
    fn of(import: &Import) -> Self {
        let collections = import.collections().into_iter();
        let environments = import.environments().into_iter();
        Self {
            turn: 0,
            collections: collections
                .map(|one| PostmanCollectionItem {
                    name: one.name,
                    folders: one.folders,
                    requests: one.requests,
                })
                .collect(),
            environments: environments
                .map(|one| PostmanEnvironmentItem {
                    name: one.name,
                    variables: one.variables,
                    secrets: one.secrets,
                })
                .collect(),
            left_out: import.left_out.iter().map(Into::into).collect(),
            no_value: import.no_value.clone(),
        }
    }
}

/// Why a file is not one that can be imported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NotPostmanItem {
    NotJson { detail: String },
    NotYaml { detail: String },
    Neither,
    OldFormat,
    TooLarge,
    TooMany,
    Unreadable { detail: String },
}

impl From<NotPostman> for NotPostmanItem {
    fn from(problem: NotPostman) -> Self {
        match problem {
            NotPostman::NotJson { detail } => Self::NotJson { detail },
            NotPostman::NotYaml { detail } => Self::NotYaml { detail },
            NotPostman::Neither => Self::Neither,
            NotPostman::OldFormat => Self::OldFormat,
            NotPostman::TooLarge => Self::TooLarge,
            NotPostman::TooMany => Self::TooMany,
            NotPostman::Unreadable { detail } => Self::Unreadable { detail },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SecretsGoItem {
    Keychain,
    Nowhere,
}

impl From<SecretsGoItem> for SecretsGo {
    fn from(go: SecretsGoItem) -> Self {
        match go {
            SecretsGoItem::Keychain => Self::ToTheKeychain,
            SecretsGoItem::Nowhere => Self::Nowhere,
        }
    }
}

/// What an import made, by its ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ImportedItem {
    pub collections: Vec<String>,
    pub environments: Vec<String>,
}

/// Asks the person for some files, in the system's own dialog, and says where they are: none when
/// they closed it. Nothing of them is read.
#[command]
pub async fn choose_postman_files(window: WebviewWindow) -> CmdResult<Vec<String>> {
    let paths = chosen_files(window).await?;
    Ok(paths
        .iter()
        .map(|path| path.display().to_string())
        .collect())
}

/// Reads some files, or the folder that one is the main file of, and says what they have. Nothing
/// is written.
#[command]
pub async fn read_postman(
    files: Vec<String>,
    reading: State<'_, ReadImport>,
) -> CmdResult<PostmanItem> {
    let reading = reading.inner().clone();
    blocking(move || {
        let files: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
        let import = read_files(&files).map_err(|error| CommandError::NotPostman {
            file: error.file,
            problem: error.problem.into(),
        })?;
        let shown = PostmanItem::of(&import);
        let turn = reading.keep(import);
        Ok(PostmanItem { turn, ..shown })
    })
    .await
}

/// Writes what was read, in new collections and environments: all of it, or nothing.
#[command]
pub async fn import_postman(
    turn: u32,
    secrets: SecretsGoItem,
    reading: State<'_, ReadImport>,
    requests: State<'_, Requests>,
) -> CmdResult<ImportedItem> {
    let (reading, requests) = (reading.inner().clone(), requests.inner().clone());
    blocking(move || {
        let import = reading.of(turn).ok_or(CommandError::NothingRead)?;
        // Nothing else is done to the files meanwhile.
        let _held = requests.known();
        let keychain = SecretSources::system().keychain;
        let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
        let written = import.write(
            &CollectionsFolder::new(&personal, FileOf::Person),
            &EnvironmentsFolder::personal(&personal),
            secrets.into(),
            keychain.as_ref(),
        )?;
        reading.forget(turn);
        Ok(ImportedItem {
            collections: written.collections,
            environments: written.environments,
        })
    })
    .await
}

/// Lets go what was read, with its secrets.
#[command]
pub fn forget_postman(turn: u32, reading: State<'_, ReadImport>) {
    reading.forget(turn);
}
