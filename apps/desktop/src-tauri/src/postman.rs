//! The collections and environments of Postman and of other programs, what an OpenAPI describes,
//! what a browser saved of a page's traffic (HAR), files of requests (`.http`) and lists of cURL
//! commands, brought here. The core reads them (`spelaionapi_core::importing`) and writes them
//! (`spelaionapi_core::postman`); what was read stays here between the two, and the page only gets
//! what there is of it: a name or a count, and never what a secret is worth.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaion_files::FileOf;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::collections::CollectionsFolder;
use spelaionapi_core::environments::EnvironmentsFolder;
use spelaionapi_core::importing::{
    Forgotten, ReadFiles, Sent, SentKind, read_commands, read_files,
};
use spelaionapi_core::openapi::{Choices, FoldersBy, NamedBy};
use spelaionapi_core::personal_folder;
use spelaionapi_core::postman::{LeftOut, NotPostman, SecretsGo, What};
use spelaionapi_desktop_macros::command;
use tauri::{State, WebviewWindow};

use crate::answers::blocking;
use crate::curl::ShellItem;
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
    read: Option<Arc<ReadFiles>>,
}

impl ReadImport {
    fn pending(&self) -> MutexGuard<'_, Pending> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, read: ReadFiles) -> u32 {
        let mut pending = self.pending();
        pending.turn += 1;
        pending.read = Some(Arc::new(read));
        pending.turn
    }

    fn of(&self, turn: u32) -> Option<Arc<ReadFiles>> {
        let pending = self.pending();
        (pending.turn == turn).then(|| pending.read.clone())?
    }

    fn forget(&self, turn: u32) {
        let mut pending = self.pending();
        if pending.turn == turn {
            pending.read = None;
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
    /// Whether one of the secrets has a value, which has to go somewhere.
    pub has_secrets_to_keep: bool,
    pub left_out: Vec<PostmanLeftOutItem>,
    /// The variables that the requests use and that no environment has.
    pub no_value: Vec<String>,
    /// What a browser sent. Each one is chosen by its place here.
    pub sent: Vec<SentItem>,
    /// The secrets of what a browser sent, which are not kept.
    pub forgotten: Vec<ForgottenItem>,
    /// When one of the files is an OpenAPI: what can be chosen of it.
    pub openapi: Option<OpenapiItem>,
}

/// What there is to ask of an OpenAPI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct OpenapiItem {
    /// The other files that it names, in its folder, and that were not read.
    pub files: Vec<String>,
}

/// How the person wants what an OpenAPI describes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct OpenapiChoicesItem {
    pub folders: FoldersByItem,
    pub names: NamedByItem,
    /// The other files that can be read, of the ones that `OpenapiItem` has.
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum FoldersByItem {
    Tag,
    Path,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum NamedByItem {
    Summary,
    OperationId,
    Address,
}

impl From<OpenapiChoicesItem> for Choices {
    fn from(item: OpenapiChoicesItem) -> Self {
        Self {
            folders: match item.folders {
                FoldersByItem::Tag => FoldersBy::Tag,
                FoldersByItem::Path => FoldersBy::Path,
            },
            names: match item.names {
                NamedByItem::Summary => NamedBy::Summary,
                NamedByItem::OperationId => NamedBy::OperationId,
                NamedByItem::Address => NamedBy::Address,
            },
            files: item.files,
        }
    }
}

/// A request that a browser sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SentItem {
    pub method: String,
    pub name: String,
    pub server: String,
    pub kind: SentKindItem,
    /// Whether it arrives when the person says nothing.
    pub is_chosen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SentKindItem {
    Data,
    Page,
    Script,
    Style,
    Image,
    Font,
    Media,
}

impl From<SentKind> for SentKindItem {
    fn from(kind: SentKind) -> Self {
        match kind {
            SentKind::Data => Self::Data,
            SentKind::Page => Self::Page,
            SentKind::Script => Self::Script,
            SentKind::Style => Self::Style,
            SentKind::Image => Self::Image,
            SentKind::Font => Self::Font,
            SentKind::Media => Self::Media,
        }
    }
}

impl From<Sent> for SentItem {
    fn from(sent: Sent) -> Self {
        Self {
            method: sent.method,
            name: sent.name,
            server: sent.server,
            kind: sent.kind.into(),
            is_chosen: sent.is_chosen,
        }
    }
}

/// How many secrets that were sent to a server are not kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ForgottenItem {
    pub server: String,
    #[specta(type = Number)]
    pub secrets: usize,
}

impl From<Forgotten> for ForgottenItem {
    fn from(Forgotten { server, secrets }: Forgotten) -> Self {
        Self { server, secrets }
    }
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

/// What is not here as it was in its program, or in the document that it comes from.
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
    Elsewhere {
        name: String,
    },
    NotThere {
        name: String,
    },
    OtherBody {
        name: String,
    },
    BodyCut,
    OtherTag {
        name: String,
    },
    OtherAuth {
        name: String,
    },
    TokenAsked {
        name: String,
    },
    ServerVariable {
        name: String,
    },
    NoHost {
        name: String,
    },
    BrowserHeader {
        name: String,
    },
    LiteralBraces {
        name: String,
    },
    OtherCommand {
        name: String,
    },
    NotUnderstood {
        #[specta(type = Option<Number>)]
        line: Option<usize>,
    },
    OtherAddress,
    NotRun {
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
            What::Elsewhere(name) => Self::Elsewhere { name: own(name) },
            What::NotThere(name) => Self::NotThere { name: own(name) },
            What::OtherBody(name) => Self::OtherBody { name: own(name) },
            What::BodyCut => Self::BodyCut,
            What::OtherTag(name) => Self::OtherTag { name: own(name) },
            What::OtherAuth(name) => Self::OtherAuth { name: own(name) },
            What::TokenAsked(name) => Self::TokenAsked { name: own(name) },
            What::ServerVariable(name) => Self::ServerVariable { name: own(name) },
            What::NoHost(name) => Self::NoHost { name: own(name) },
            What::BrowserHeader(name) => Self::BrowserHeader { name: own(name) },
            What::LiteralBraces(name) => Self::LiteralBraces { name: own(name) },
            What::OtherCommand(name) => Self::OtherCommand { name: own(name) },
            What::NotUnderstood(line) => Self::NotUnderstood { line: *line },
            What::OtherAddress => Self::OtherAddress,
            What::NotRun(name) => Self::NotRun { name: own(name) },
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
    /// What arrives with the requests that are `chosen` of the ones that a browser sent.
    fn of(turn: u32, read: &ReadFiles, chosen: &BTreeSet<usize>) -> Self {
        let import = read.import(chosen);
        let collections = import.collections().into_iter();
        let environments = import.environments().into_iter();
        Self {
            turn,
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
            has_secrets_to_keep: import.has_secrets_to_keep(),
            left_out: import.left_out.iter().map(Into::into).collect(),
            sent: read.sent().into_iter().map(Into::into).collect(),
            forgotten: read.forgotten(chosen).into_iter().map(Into::into).collect(),
            openapi: read.described.as_ref().map(|described| OpenapiItem {
                files: described.files.clone(),
            }),
            no_value: import.no_value,
        }
    }
}

/// What was read, until the person chooses.
fn at_first(read: ReadFiles, reading: &ReadImport) -> PostmanItem {
    let sent = read.sent().into_iter().enumerate();
    let chosen = sent.filter(|(_, one)| one.is_chosen);
    let shown = PostmanItem::of(0, &read, &chosen.map(|(at, _)| at).collect());
    let turn = reading.keep(read);
    PostmanItem { turn, ..shown }
}

fn places(chosen: Vec<u32>) -> BTreeSet<usize> {
    chosen.into_iter().map(|at| at as usize).collect()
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
    TooManyRequests,
    Unreadable { detail: String },
    Swagger,
    OpenapiVersion { version: String },
    SaysTooMuch,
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
            NotPostman::TooManyRequests => Self::TooManyRequests,
            NotPostman::Unreadable { detail } => Self::Unreadable { detail },
            NotPostman::Swagger => Self::Swagger,
            NotPostman::OpenapiVersion { version } => Self::OpenapiVersion { version },
            NotPostman::SaysTooMuch => Self::SaysTooMuch,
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

/// Reads some files, or the folder that one is the main file of, and an OpenAPI as `choices`
/// says. It says what they have, and nothing is written.
#[command]
pub async fn read_postman(
    files: Vec<String>,
    choices: OpenapiChoicesItem,
    reading: State<'_, ReadImport>,
) -> CmdResult<PostmanItem> {
    let reading = reading.inner().clone();
    blocking(move || {
        let files: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
        let read =
            read_files(&files, &choices.into()).map_err(|error| CommandError::NotPostman {
                file: error.file,
                problem: error.problem.into(),
            })?;
        Ok(at_first(read, &reading))
    })
    .await
}

/// Reads a text that the person pasted, as `read_postman` reads a file: nothing when it has fewer
/// than two cURL commands. With no `shell`, its quotes say whose they are.
#[command]
pub async fn read_curls(
    text: String,
    shell: Option<ShellItem>,
    reading: State<'_, ReadImport>,
) -> CmdResult<Option<PostmanItem>> {
    let reading = reading.inner().clone();
    blocking(move || {
        let read = read_commands(&text, shell.map(Into::into));
        let read = read.map_err(|problem| CommandError::NotPostman {
            file: "cURL".to_owned(),
            problem: problem.into(),
        })?;
        Ok(read.map(|read| at_first(read, &reading)))
    })
    .await
}

/// Says what arrives of what was read when only the `chosen` ones of what a browser sent do.
/// Nothing is written.
#[command]
pub async fn choose_postman(
    turn: u32,
    chosen: Vec<u32>,
    reading: State<'_, ReadImport>,
) -> CmdResult<PostmanItem> {
    let reading = reading.inner().clone();
    blocking(move || {
        let read = reading.of(turn).ok_or(CommandError::NothingRead)?;
        Ok(PostmanItem::of(turn, &read, &places(chosen)))
    })
    .await
}

/// Writes what was read, in new collections and environments: all of it, or nothing. Of what a
/// browser sent, only the `chosen` ones.
#[command]
pub async fn import_postman(
    turn: u32,
    chosen: Vec<u32>,
    secrets: SecretsGoItem,
    reading: State<'_, ReadImport>,
    requests: State<'_, Requests>,
) -> CmdResult<ImportedItem> {
    let (reading, requests) = (reading.inner().clone(), requests.inner().clone());
    blocking(move || {
        let read = reading.of(turn).ok_or(CommandError::NothingRead)?;
        let import = read.import(&places(chosen));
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
