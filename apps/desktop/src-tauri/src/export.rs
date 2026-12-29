//! A collection in another format. The core makes it and writes it
//! (`spelaionapi_core::export`); what it made stays here between the two, and the page only gets
//! what there is of it: which files, and what is not there as it is here.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::export::{Export, Format, LeftOut, NotExported, NotWritten, What};
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::folders::folders;
use crate::problems::FileProblemItem;
use crate::requests::Requests;

/// What was made last, until it is written or let go.
#[derive(Clone, Default)]
pub struct MadeExport(Arc<Mutex<Pending>>);

#[derive(Default)]
struct Pending {
    /// How many were made: a dialog only writes what it shows.
    turn: u32,
    export: Option<Arc<Export>>,
}

impl MadeExport {
    fn pending(&self) -> MutexGuard<'_, Pending> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, export: Export) -> u32 {
        let mut pending = self.pending();
        pending.turn += 1;
        pending.export = Some(Arc::new(export));
        pending.turn
    }

    fn of(&self, turn: u32) -> Option<Arc<Export>> {
        let pending = self.pending();
        (pending.turn == turn).then(|| pending.export.clone())?
    }

    fn forget(&self, turn: u32) {
        let mut pending = self.pending();
        if pending.turn == turn {
            pending.export = None;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ExportFormatItem {
    Postman,
    OpenApi,
    Http,
    Files,
}

impl From<ExportFormatItem> for Format {
    fn from(format: ExportFormatItem) -> Self {
        match format {
            ExportFormatItem::Postman => Self::Postman,
            ExportFormatItem::OpenApi => Self::OpenApi,
            ExportFormatItem::Http => Self::Http,
            ExportFormatItem::Files => Self::Files,
        }
    }
}

/// An environment that can go with a collection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OfferedEnvironmentItem {
    pub id: String,
    pub name: String,
    /// Whether it goes unless the person says otherwise.
    pub is_suggested: bool,
}

/// What an export has, before anything is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExportItem {
    /// What it is written by.
    pub turn: u32,
    /// What its files are called.
    pub files: Vec<String>,
    #[specta(type = Number)]
    pub requests: usize,
    #[specta(type = Number)]
    pub folders: usize,
    pub left_out: Vec<ExportLeftOutItem>,
    /// The variables that whoever gets it has to give a secret to.
    pub secrets: Vec<String>,
    /// The other ones that have no value there.
    pub no_value: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ExportLeftOutItem {
    /// The names of what it is in, from the collection in.
    pub place: Vec<String>,
    pub what: ExportWhatItem,
}

/// What is not in an export as it is here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExportWhatItem {
    Secret {
        name: String,
    },
    Hidden,
    Broken {
        problem: Box<FileProblemItem>,
    },
    File {
        name: String,
    },
    FileWithSecret {
        name: String,
    },
    FileNotRead {
        name: String,
    },
    SecondCredential,
    CredentialElsewhere,
    NoBaseUrl,
    FolderHeaders,
    Captures {
        #[specta(type = Number)]
        count: usize,
    },
    Timeouts,
    Redirects,
    Braces,
    PathValue {
        name: String,
    },
    Auth,
    Off {
        name: String,
    },
    Header {
        name: String,
    },
    Method {
        name: String,
    },
    SameOperation,
    Body,
    NoServer {
        name: String,
    },
    EachPersons {
        name: String,
    },
    EnvironmentType {
        name: String,
    },
    Tunnel {
        name: String,
    },
    Hosts,
    Tls,
    Renamed {
        name: String,
    },
}

impl From<&What> for ExportWhatItem {
    fn from(what: &What) -> Self {
        let own = |name: &String| name.clone();
        match what {
            What::Secret(name) => Self::Secret { name: own(name) },
            What::Hidden => Self::Hidden,
            What::Broken(problem) => Self::Broken {
                problem: Box::new((&**problem).into()),
            },
            What::File(name) => Self::File { name: own(name) },
            What::FileWithSecret(name) => Self::FileWithSecret { name: own(name) },
            What::FileNotRead(name) => Self::FileNotRead { name: own(name) },
            What::SecondCredential => Self::SecondCredential,
            What::CredentialElsewhere => Self::CredentialElsewhere,
            What::NoBaseUrl => Self::NoBaseUrl,
            What::FolderHeaders => Self::FolderHeaders,
            What::Captures(count) => Self::Captures { count: *count },
            What::Timeouts => Self::Timeouts,
            What::Redirects => Self::Redirects,
            What::Braces => Self::Braces,
            What::PathValue(name) => Self::PathValue { name: own(name) },
            What::Auth => Self::Auth,
            What::Off(name) => Self::Off { name: own(name) },
            What::Header(name) => Self::Header { name: own(name) },
            What::Method(name) => Self::Method { name: own(name) },
            What::SameOperation => Self::SameOperation,
            What::Body => Self::Body,
            What::NoServer(name) => Self::NoServer { name: own(name) },
            What::EachPersons(name) => Self::EachPersons { name: own(name) },
            What::EnvironmentType(name) => Self::EnvironmentType { name: own(name) },
            What::Tunnel(name) => Self::Tunnel { name: own(name) },
            What::Hosts => Self::Hosts,
            What::Tls => Self::Tls,
            What::Renamed(name) => Self::Renamed { name: own(name) },
        }
    }
}

impl From<&LeftOut> for ExportLeftOutItem {
    fn from(LeftOut { place, what }: &LeftOut) -> Self {
        Self {
            place: place.clone(),
            what: what.into(),
        }
    }
}

impl ExportItem {
    fn of(export: &Export) -> Self {
        Self {
            turn: 0,
            files: export.files(),
            requests: export.requests,
            folders: export.folders,
            left_out: export.left_out.iter().map(Into::into).collect(),
            secrets: export.secrets.clone(),
            no_value: export.no_value.clone(),
        }
    }
}

/// Why a collection was not exported. Nothing was written, but for `failed`, that says which file
/// it was at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NotExportedItem {
    /// What the page showed is no longer here: another was made, or it was written.
    Gone,
    NoCollection,
    StillSecret {
        file: String,
    },
    NoZip {
        detail: String,
    },
    NotWhole,
    NoFolder {
        folder: String,
    },
    /// The page asks before it writes over them.
    AlreadyThere {
        files: Vec<String>,
    },
    Failed {
        file: String,
        detail: String,
    },
}

impl From<NotExportedItem> for CommandError {
    fn from(problem: NotExportedItem) -> Self {
        Self::NotExported { problem }
    }
}

impl From<NotExported> for CommandError {
    fn from(error: NotExported) -> Self {
        match error {
            NotExported::NoCollection { .. } => NotExportedItem::NoCollection.into(),
            NotExported::NoEnvironment { id } => Self::NoEnvironment { id },
            NotExported::NotRead(error) => error.into(),
            NotExported::StillSecret { file } => NotExportedItem::StillSecret { file }.into(),
            NotExported::NoZip { detail } => NotExportedItem::NoZip { detail }.into(),
        }
    }
}

impl From<NotWritten> for CommandError {
    fn from(error: NotWritten) -> Self {
        let problem = match error {
            NotWritten::NotWhole => NotExportedItem::NotWhole,
            NotWritten::NoFolder { folder } => NotExportedItem::NoFolder {
                folder: folder.display().to_string(),
            },
            NotWritten::AlreadyThere { files } => NotExportedItem::AlreadyThere { files },
            NotWritten::Io { file, source } => NotExportedItem::Failed {
                file: file.display().to_string(),
                detail: source.to_string(),
            },
        };
        problem.into()
    }
}

/// The environments that can go with the collection `id`.
#[command]
pub async fn environments_to_export(
    id: String,
    requests: State<'_, Requests>,
) -> CmdResult<Vec<OfferedEnvironmentItem>> {
    let requests = requests.inner().clone();
    blocking(move || {
        let _held = requests.known();
        let offered = folders()?.environments_to_export(&id)?.into_iter();
        Ok(offered
            .map(|one| OfferedEnvironmentItem {
                id: one.id,
                name: one.name,
                is_suggested: one.is_suggested,
            })
            .collect())
    })
    .await
}

/// Makes the collection `id` in `format`, with some environments, and says what it has. Nothing is
/// written.
#[command]
pub async fn make_export(
    id: String,
    environments: Vec<String>,
    format: ExportFormatItem,
    requests: State<'_, Requests>,
    made: State<'_, MadeExport>,
) -> CmdResult<ExportItem> {
    let (requests, made) = (requests.inner().clone(), made.inner().clone());
    blocking(move || {
        let _held = requests.known();
        let export = folders()?.export(&id, &environments, format.into())?;
        let shown = ExportItem::of(&export);
        let turn = made.keep(export);
        Ok(ExportItem { turn, ..shown })
    })
    .await
}

/// Writes what was made in `folder`: over what is there only when its name is in `over`, the ones
/// that the person was told.
#[command]
pub async fn write_export(
    turn: u32,
    folder: String,
    over: Vec<String>,
    made: State<'_, MadeExport>,
) -> CmdResult<()> {
    let made = made.inner().clone();
    blocking(move || {
        let export = made.of(turn).ok_or(NotExportedItem::Gone)?;
        export.write(Path::new(folder.trim()), &over)?;
        made.forget(turn);
        Ok(())
    })
    .await
}

/// Lets go what was made.
#[command]
pub fn forget_export(turn: u32, made: State<'_, MadeExport>) {
    made.forget(turn);
}
