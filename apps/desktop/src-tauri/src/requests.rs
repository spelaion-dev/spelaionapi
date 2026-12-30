//! The saved requests: the tree of the side panel, and the ones that are open in a tab. The core
//! reads and writes their files; here each open one keeps what its file said, so that a file
//! somebody else changed is never written over without asking.
//!
//! They are the person's own and those of the teams' folders that are open: an id says of which one
//! (`spelaionapi_core::folders`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_core::auto_save::{self, AutoSaved};
use spelaionapi_core::collections::{
    ApiKeyPlace, Auth, Body, Content, Defaults, Edited, Folder, HowSent, Inherited, OnlyHttp,
    Parameter, Part, Request, ResolveError, Resolved, Row, SaveError, Times, TreeItem,
};
use spelaionapi_core::folders::{Folders, Placed, TeamFolder};
use spelaionapi_core::literal_credentials;
use spelaionapi_core::open_tabs::{OpenTab, Place, Written};
use spelaionapi_core::paths::moved_paths;
use spelaionapi_core::personal_folder;
use spelaionapi_core::send::{Limits, USUAL_REDIRECTS};
use spelaionapi_desktop_macros::command;
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::finder::Finding;
use crate::folders::{folders, place};
use crate::problems::FileProblemItem;
use crate::sends::TextKindItem;

/// The open requests, by their id. Held while anything is done to the files: one thing at a time.
#[derive(Clone, Default)]
pub struct Requests {
    known: Arc<Mutex<Known>>,
}

#[derive(Default)]
pub(crate) struct Known {
    /// What each one said, the last one at the end. An older one is there for as long as a tab
    /// shows it.
    requests: HashMap<String, Vec<Read>>,
    last: u32,
}

/// What a request's file said when it was read or saved.
struct Read {
    says: Request,
    /// Another one each time that the file said something else. A tab saves over the one it
    /// shows, never over one that it has not shown.
    version: u32,
    /// Whether a tab shows it. One that came back with something else written, over a file that
    /// changed meanwhile, was given it all the same.
    is_shown: bool,
}

impl Known {
    fn read(&mut self, id: &str, says: Request, is_shown: bool) -> u32 {
        let reads = self.requests.entry(id.to_owned()).or_default();
        if let Some(read) = reads.last()
            && read.says == says
            && read.is_shown == is_shown
        {
            return read.version;
        }
        self.last += 1;
        let version = self.last;
        reads.push(Read {
            says,
            version,
            is_shown,
        });
        version
    }

    fn version(&self, id: &str, version: u32) -> Option<&Read> {
        let mut reads = self.requests.get(id)?.iter();
        reads.find(|read| read.version == version)
    }

    /// What a tab was given with `version`, whether it shows it or not: what it does not write is
    /// from there.
    fn given(&self, id: &str, version: u32) -> Option<&Request> {
        self.version(id, version).map(|read| &read.says)
    }

    /// What a tab is sent with. Of a team's folder, only over what it shows: over another
    /// version, what is written in it may be of one that nobody reviewed, and what was given with
    /// it does not say so.
    fn to_send(&self, id: &str, version: u32) -> Option<&Request> {
        if Placed::read(id).folder.is_some() {
            self.shown(id, version)
        } else {
            self.given(id, version)
        }
    }

    /// What a tab that shows `version` was given.
    pub fn shown(&self, id: &str, version: u32) -> Option<&Request> {
        let read = self.version(id, version)?;
        read.is_shown.then_some(&read.says)
    }

    /// Whether a tab that shows `version` was given what its file `says`. The order is of the
    /// tree and not of the tab: a pull may bring another.
    fn is_as_shown(&self, id: &str, version: u32, says: &Request) -> bool {
        let shown = self.shown(id, version);
        shown.is_some_and(|shown| shown.says_but_order(says))
    }

    /// The last that was known of it.
    fn last(&self, id: &str) -> Option<&Request> {
        self.requests.get(id)?.last().map(|read| &read.says)
    }

    /// Lets go of the versions that none of the tabs, which show `shown`, has. The last one of
    /// each stays: it may be on its way to a tab.
    fn keep_only(&mut self, shown: &[ShownItem]) {
        for (id, reads) in &mut self.requests {
            let last = reads.last().map(|read| read.version);
            let has = |version: u32| {
                Some(version) == last
                    || shown
                        .iter()
                        .any(|tab| tab.id == *id && tab.version == version)
            };
            reads.retain(|read| has(read.version));
        }
    }

    /// Knows from now on that the file of `id` says `request`, which is what a tab is given.
    pub fn opened(&mut self, id: String, request: Request) -> OpenedItem {
        self.opened_as(id, request, true)
    }

    /// The same for a tab that comes back; without `is_shown`, with something that was written
    /// over another version.
    pub fn opened_as(&mut self, id: String, request: Request, is_shown: bool) -> OpenedItem {
        let own = id.rsplit('/').next().unwrap_or(&id);
        OpenedItem {
            name: request.name.clone().unwrap_or_else(|| own.to_owned()),
            edited: EditedItem::of(&request),
            credentials: literal_credentials(&request.headers, &request.query),
            version: self.read(&id, request, is_shown),
            id,
        }
    }
}

/// Does `work` on the person's requests, where waiting for the disk holds nothing else.
async fn on_files<T: Send + 'static>(
    requests: &State<'_, Requests>,
    work: impl FnOnce(&Folders, &mut Known) -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    let requests = requests.inner().clone();
    blocking(move || {
        let mut known = requests.known();
        work(&folders()?, &mut known)
    })
    .await
}

impl Requests {
    /// Held while anything is done to the files.
    pub(crate) fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What a tab was given of its request, which its file may not say any more, and what its
    /// folders give, as they are now.
    pub async fn to_send(
        requests: &State<'_, Requests>,
        folder: String,
        shown: Option<ShownItem>,
    ) -> CmdResult<(Option<Request>, Inherited)> {
        on_files(requests, move |files, known| {
            let given = files.given_in(&folder).map_err(|error| match error {
                ResolveError::Folder(problem) => CommandError::FolderDoesNotLoad {
                    problem: (&problem).into(),
                },
                ResolveError::NoFolder { .. }
                | ResolveError::NoRequest { .. }
                | ResolveError::Request(_)
                | ResolveError::NoBaseUrl { .. }
                | ResolveError::TwoCredentials { .. } => CommandError::NoFolder { id: folder },
            })?;
            // One that is not known is never sent as if it had no authentication.
            let saved = shown.map(|ShownItem { id, version }| {
                let to_send = known.to_send(&id, version).cloned();
                to_send.ok_or(SaveError::Changed { file: id.into() })
            });
            Ok((saved.transpose()?, given))
        })
        .await
    }
}

/// The tree, flat: an id says where each one is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TreeState {
    pub folders: Vec<FolderItem>,
    pub requests: Vec<RequestItem>,
    /// What is of no request and of no folder.
    pub problems: Vec<FileProblemItem>,
    /// Whether somebody chose the order of the person's collections.
    pub ordered: bool,
    /// The open requests whose file no longer says what their tab was given.
    pub changed: Vec<ChangedItem>,
}

/// A request that a tab shows: its id, and the version of it that the tab was given.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShownItem {
    pub id: String,
    pub version: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChangedItem {
    pub id: String,
    pub now: FileNowItem,
}

/// What the file of an open request is now, when it is not what it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FileNowItem {
    /// It says something else.
    Another,
    Broken {
        problem: FileProblemItem,
    },
    Gone,
    /// The team's folder that it is in was closed.
    NotOpen,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderItem {
    /// `shop/orders`. With no other `/`, a collection. What is in a team's folder starts with its
    /// id, which starts with `/`.
    pub id: String,
    pub name: String,
    /// Its place among the folders and the requests beside it.
    pub at: u32,
    /// Whether somebody chose the order of what is in it.
    pub ordered: bool,
    /// Where it is, when it is a whole folder of a team.
    pub team: Option<String>,
    /// Its `_folder.toml` does not load.
    pub problem: Option<FileProblemItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RequestItem {
    /// `shop/orders/search`.
    pub id: String,
    pub name: String,
    /// Its place among the folders and the requests beside it.
    pub at: u32,
    pub says: SaysItem,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SaysItem {
    Loaded { method: String, url: String },
    Broken { problem: FileProblemItem },
}

/// A request's row, as its file has it.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RowItem {
    pub name: String,
    /// `null` when it has none, not even an empty one.
    pub value: Option<String>,
    pub enabled: bool,
    pub description: Option<String>,
}

/// A parameter of a request, as its file has it.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ParameterItem {
    pub name: String,
    /// `null` when it has none, not even an empty one.
    pub value: Option<String>,
    /// Whether both are written as they are sent, `a%2Cb`.
    pub encoded: bool,
    pub enabled: bool,
    pub description: Option<String>,
}

/// What a tab has of a request. It may hold a secret that the person typed: it has no `Debug`.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EditedItem {
    pub method: String,
    /// Without its query.
    pub url: String,
    pub query: Vec<ParameterItem>,
    pub path: HashMap<String, String>,
    pub headers: Vec<RowItem>,
    /// `null`: its folder's.
    pub auth: Option<AuthItem>,
    pub body: BodyItem,
    pub how: HowSentItem,
    pub times: TimesItem,
}

/// How a tab is sent, but for how long it may take. `null`: what its folder says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HowSentItem {
    pub follow_redirects: Option<bool>,
    /// Zero: what is typed is no number of them, so nothing is saved with it, nor sent.
    pub max_redirects: Option<u32>,
    pub http_version: Option<OnlyHttpItem>,
    pub send_cookies: Option<bool>,
    pub accept_cookies: Option<bool>,
}

/// A version of HTTP, when only that one is spoken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum OnlyHttpItem {
    Http1,
    Http2,
}

/// How long a send may take, in seconds, as a tab has it. `null`: what its folder says. Zero: what
/// is typed is no time, so nothing is saved with it, nor sent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TimesItem {
    /// To open the connection.
    pub connect: Option<u32>,
    /// Of the whole send.
    pub whole: Option<u32>,
}

/// How a request says who sends it. It may hold a secret: it has no `Debug`.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AuthItem {
    /// It says nothing, whatever its folders say.
    None,
    Basic {
        username: String,
        password: String,
    },
    Bearer {
        token: String,
    },
    ApiKey {
        name: String,
        value: String,
        place: KeyPlaceItem,
    },
    #[serde(rename_all = "camelCase")]
    Aws {
        access_key: String,
        secret_key: String,
        /// Only some keys have one.
        session_token: Option<String>,
        region: String,
        service: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum KeyPlaceItem {
    Header,
    Query,
}

/// Who says how a request that says nothing is sent.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InheritedAuthItem {
    pub auth: AuthItem,
    /// The folder's file.
    pub file: String,
}

/// How a request is sent when it does not say it itself. `null`: no folder says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InheritedHowItem {
    pub follow_redirects: Option<InheritedYesItem>,
    pub max_redirects: InheritedMostItem,
    pub http_version: Option<InheritedHttpItem>,
    pub send_cookies: Option<InheritedYesItem>,
    pub accept_cookies: Option<InheritedYesItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InheritedYesItem {
    pub yes: bool,
    /// The folder's file.
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InheritedMostItem {
    pub most: u32,
    /// The folder's file. `null`: no folder says it, and it is what is usual.
    pub file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InheritedHttpItem {
    pub version: OnlyHttpItem,
    /// The folder's file.
    pub file: String,
}

/// What each time of a send is when its request does not say it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InheritedTimesItem {
    pub connect: InheritedTimeItem,
    pub whole: InheritedTimeItem,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InheritedTimeItem {
    /// A folder gives it.
    Given {
        seconds: u32,
        /// The folder's file.
        file: String,
    },
    /// No folder does. `null`: there is no limit.
    Usual { seconds: Option<u32> },
}

/// A body, of any of its types. A file is named from the request's folder, or by its whole path.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BodyItem {
    None,
    Text {
        kind: TextKindItem,
        text: String,
        /// `false`: a `{{` in it is no variable.
        variables: bool,
    },
    /// The text is what the file has.
    TextFile {
        kind: TextKindItem,
        file: String,
    },
    Form {
        fields: Vec<RowItem>,
    },
    Multipart {
        parts: Vec<BodyPartItem>,
    },
    File {
        file: String,
    },
}

/// A part of a body in parts: a value, or a file.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BodyPartItem {
    pub name: String,
    pub value: Option<String>,
    pub file: Option<String>,
    /// What it says it is; `null` for what it usually is.
    pub content_type: Option<String>,
    pub enabled: bool,
    pub description: Option<String>,
}

/// A request that a tab shows, as its file says it.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenedItem {
    pub id: String,
    pub name: String,
    /// What saving it asks for.
    pub version: u32,
    /// The headers and parameters whose credential is in the file as text.
    pub credentials: Vec<String>,
    pub edited: EditedItem,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum TreeItemItem {
    Request(String),
    Folder(String),
}

impl From<TreeItemItem> for TreeItem {
    fn from(item: TreeItemItem) -> Self {
        match item {
            TreeItemItem::Request(id) => Self::Request(id),
            TreeItemItem::Folder(id) => Self::Folder(id),
        }
    }
}

/// A file that the body of a tab names, saved or not.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct NamedFileItem {
    /// What it is named from: the tab's request, or the folder that it was opened in.
    pub from: TreeItemItem,
    pub file: String,
}

/// A request or a folder that has another id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RelocatedItem {
    pub id: String,
    /// How each of the files of the tabs is named now, in the order that they were given.
    pub files: Vec<String>,
    /// Why something that had to be written once it was there was not: a number of the order, or
    /// another path of a file.
    pub problem: Option<CommandError>,
}

/// A tab that is a new request now.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SavedNewItem {
    pub opened: OpenedItem,
    /// How each of its files is named now, in the order that they were given.
    pub files: Vec<String>,
}

/// Where a new request goes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WhereItem {
    Folder { id: String },
    NewCollection { name: String },
}

/// Why a request or a folder was not saved. Its file, if there was one, is as it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SaveProblemItem {
    /// It says something that no request can.
    Invalid {
        problem: FileProblemItem,
    },
    DoesNotLoad {
        problem: FileProblemItem,
    },
    /// Somebody else changed it, or deleted it.
    Changed {
        file: String,
    },
    Exists {
        file: String,
    },
    BadName {
        name: String,
    },
    NoName,
    NotInCollection,
    IntoItself,
    AnotherFolder,
    NotOpen,
    /// A file of its body, in the team's folder, cannot be read to copy it.
    BodyFile {
        file: String,
    },
    /// It is not as the person trusted it.
    BodyFileNotTrusted {
        file: String,
    },
    Link {
        file: String,
    },
    System {
        file: String,
        detail: String,
    },
    WouldNotReadBack {
        file: String,
        detail: String,
    },
}

impl From<SaveError> for CommandError {
    fn from(error: SaveError) -> Self {
        let shown = |file: std::path::PathBuf| file.display().to_string();
        let problem = match error {
            SaveError::Invalid(problem) => SaveProblemItem::Invalid {
                problem: (&problem).into(),
            },
            SaveError::DoesNotLoad(problem) => SaveProblemItem::DoesNotLoad {
                problem: (&problem).into(),
            },
            SaveError::Changed { file } => SaveProblemItem::Changed { file: shown(file) },
            // Whoever moves something says that it was moved.
            SaveError::MovedOnly { problem, .. } => return Self::from(*problem),
            SaveError::Exists { file } => SaveProblemItem::Exists { file: shown(file) },
            SaveError::BadName { name } => SaveProblemItem::BadName { name },
            SaveError::NoName => SaveProblemItem::NoName,
            SaveError::NotInCollection => SaveProblemItem::NotInCollection,
            SaveError::IntoItself => SaveProblemItem::IntoItself,
            SaveError::AnotherFolder => SaveProblemItem::AnotherFolder,
            SaveError::NotOpen => SaveProblemItem::NotOpen,
            SaveError::BodyFile { file, .. } => SaveProblemItem::BodyFile { file },
            SaveError::BodyFileNotTrusted { file } => SaveProblemItem::BodyFileNotTrusted { file },
            SaveError::Link { file } => SaveProblemItem::Link { file: shown(file) },
            SaveError::Io { file, source } => SaveProblemItem::System {
                file: shown(file),
                detail: source.to_string(),
            },
            SaveError::WouldNotReadBack { file, detail } => SaveProblemItem::WouldNotReadBack {
                file: shown(file),
                detail,
            },
        };
        Self::Request {
            problem: Box::new(problem),
        }
    }
}

impl From<&Row> for RowItem {
    fn from(row: &Row) -> Self {
        Self {
            name: row.name.clone(),
            value: row.value.clone(),
            enabled: row.enabled,
            description: row.description.clone(),
        }
    }
}

impl From<RowItem> for Row {
    fn from(row: RowItem) -> Self {
        Self {
            name: row.name,
            value: row.value,
            enabled: row.enabled,
            description: row.description,
        }
    }
}

impl From<&Parameter> for ParameterItem {
    fn from(row: &Parameter) -> Self {
        Self {
            name: row.name.clone(),
            value: row.value.clone(),
            encoded: row.encoded,
            enabled: row.enabled,
            description: row.description.clone(),
        }
    }
}

impl From<ParameterItem> for Parameter {
    fn from(row: ParameterItem) -> Self {
        Self {
            name: row.name,
            value: row.value,
            encoded: row.encoded,
            enabled: row.enabled,
            description: row.description,
        }
    }
}

impl From<OnlyHttp> for OnlyHttpItem {
    fn from(version: OnlyHttp) -> Self {
        match version {
            OnlyHttp::Http1_1 => Self::Http1,
            OnlyHttp::Http2 => Self::Http2,
        }
    }
}

impl From<OnlyHttpItem> for OnlyHttp {
    fn from(version: OnlyHttpItem) -> Self {
        match version {
            OnlyHttpItem::Http1 => Self::Http1_1,
            OnlyHttpItem::Http2 => Self::Http2,
        }
    }
}

impl From<HowSent> for HowSentItem {
    fn from(how: HowSent) -> Self {
        Self {
            follow_redirects: how.follow_redirects,
            max_redirects: how.max_redirects,
            http_version: how.http_version.map(OnlyHttpItem::from),
            send_cookies: how.send_cookies,
            accept_cookies: how.accept_cookies,
        }
    }
}

impl From<HowSentItem> for HowSent {
    fn from(how: HowSentItem) -> Self {
        Self {
            follow_redirects: how.follow_redirects,
            max_redirects: how.max_redirects,
            http_version: how.http_version.map(OnlyHttp::from),
            send_cookies: how.send_cookies,
            accept_cookies: how.accept_cookies,
        }
    }
}

impl From<&Body> for BodyItem {
    fn from(body: &Body) -> Self {
        let of = |kind, content: &Content| match content {
            Content::Text { text, variables } => Self::Text {
                kind,
                text: text.clone(),
                variables: *variables,
            },
            Content::File { file } => Self::TextFile {
                kind,
                file: file.clone(),
            },
        };
        match body {
            Body::Json(content) => of(TextKindItem::Json, content),
            Body::Xml(content) => of(TextKindItem::Xml, content),
            Body::Text(content) => of(TextKindItem::Text, content),
            Body::Form { fields } => Self::Form {
                fields: fields.iter().map(RowItem::from).collect(),
            },
            Body::Multipart { parts } => Self::Multipart {
                parts: parts.iter().map(BodyPartItem::from).collect(),
            },
            Body::File { file } => Self::File { file: file.clone() },
        }
    }
}

impl From<BodyItem> for Option<Body> {
    fn from(body: BodyItem) -> Self {
        let of = |kind, content| match kind {
            TextKindItem::Json => Body::Json(content),
            TextKindItem::Xml => Body::Xml(content),
            TextKindItem::Text => Body::Text(content),
        };
        Some(match body {
            BodyItem::None => return None,
            BodyItem::Text {
                kind,
                text,
                variables,
            } => of(kind, Content::Text { text, variables }),
            BodyItem::TextFile { kind, file } => of(kind, Content::File { file }),
            BodyItem::Form { fields } => Body::Form {
                fields: fields.into_iter().map(Row::from).collect(),
            },
            BodyItem::Multipart { parts } => Body::Multipart {
                parts: parts.into_iter().map(Part::from).collect(),
            },
            BodyItem::File { file } => Body::File { file },
        })
    }
}

impl From<&Part> for BodyPartItem {
    fn from(part: &Part) -> Self {
        let Part {
            name,
            value,
            file,
            content_type,
            enabled,
            description,
        } = part.clone();
        Self {
            name,
            value,
            file,
            content_type,
            enabled,
            description,
        }
    }
}

impl From<BodyPartItem> for Part {
    fn from(part: BodyPartItem) -> Self {
        let BodyPartItem {
            name,
            value,
            file,
            content_type,
            enabled,
            description,
        } = part;
        Self {
            name,
            value,
            file,
            content_type,
            enabled,
            description,
        }
    }
}

impl From<&Auth> for AuthItem {
    fn from(auth: &Auth) -> Self {
        match auth.clone() {
            Auth::None => Self::None,
            Auth::Basic { username, password } => Self::Basic { username, password },
            Auth::Bearer { token } => Self::Bearer { token },
            Auth::ApiKey { name, value, place } => Self::ApiKey {
                name,
                value,
                place: match place {
                    ApiKeyPlace::Header => KeyPlaceItem::Header,
                    ApiKeyPlace::Query => KeyPlaceItem::Query,
                },
            },
            Auth::Aws {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            } => Self::Aws {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            },
        }
    }
}

impl From<AuthItem> for Auth {
    fn from(auth: AuthItem) -> Self {
        match auth {
            AuthItem::None => Self::None,
            AuthItem::Basic { username, password } => Self::Basic { username, password },
            AuthItem::Bearer { token } => Self::Bearer { token },
            AuthItem::ApiKey { name, value, place } => Self::ApiKey {
                name,
                value,
                place: match place {
                    KeyPlaceItem::Header => ApiKeyPlace::Header,
                    KeyPlaceItem::Query => ApiKeyPlace::Query,
                },
            },
            AuthItem::Aws {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            } => Self::Aws {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            },
        }
    }
}

impl From<Times> for TimesItem {
    fn from(times: Times) -> Self {
        Self {
            connect: times.connect_timeout,
            whole: times.timeout,
        }
    }
}

impl From<TimesItem> for Times {
    fn from(times: TimesItem) -> Self {
        Self {
            connect_timeout: times.connect,
            timeout: times.whole,
        }
    }
}

impl InheritedTimesItem {
    /// What the folders of a request give it, or else what is usual.
    fn of(given: &Inherited) -> Self {
        let usual = Limits::default();
        Self {
            connect: InheritedTimeItem::of(given.connect_timeout(), Some(usual.connect)),
            whole: InheritedTimeItem::of(given.timeout(), usual.whole),
        }
    }
}

impl InheritedHowItem {
    /// What the folders of a request give it.
    fn of(given: &Inherited) -> Self {
        fn said<T: Copy>(given: Option<&Resolved<T>>) -> Option<(T, String)> {
            let given = given?;
            Some((given.value, given.origin.file()?.display().to_string()))
        }
        let yes = |given| said(given).map(|(yes, file)| InheritedYesItem { yes, file });
        let most = said(given.max_redirects());
        Self {
            follow_redirects: yes(given.follow_redirects()),
            max_redirects: InheritedMostItem {
                most: most.as_ref().map_or(USUAL_REDIRECTS, |(most, _)| *most),
                file: most.map(|(_, file)| file),
            },
            http_version: said(given.http_version()).map(|(version, file)| InheritedHttpItem {
                version: version.into(),
                file,
            }),
            send_cookies: yes(given.send_cookies()),
            accept_cookies: yes(given.accept_cookies()),
        }
    }
}

impl InheritedTimeItem {
    fn of(given: Option<&Resolved<u32>>, usual: Option<Duration>) -> Self {
        let given = given.and_then(|time| Some((time.value, time.origin.file()?)));
        match given {
            Some((seconds, file)) => Self::Given {
                seconds,
                file: file.display().to_string(),
            },
            None => Self::Usual {
                seconds: usual.map(|time| u32::try_from(time.as_secs()).unwrap_or(u32::MAX)),
            },
        }
    }
}

impl EditedItem {
    /// What a tab shows of `request`.
    pub fn of(request: &Request) -> Self {
        Self::with(Edited::of(request), Times::of(request))
    }

    pub fn with(edited: Edited, times: Times) -> Self {
        Self {
            method: edited.method,
            url: edited.url,
            query: edited.query.iter().map(ParameterItem::from).collect(),
            path: edited.path.into_iter().collect(),
            headers: edited.headers.iter().map(RowItem::from).collect(),
            auth: edited.auth.as_ref().map(AuthItem::from),
            body: edited.body.as_ref().map_or(BodyItem::None, BodyItem::from),
            how: edited.how.into(),
            times: times.into(),
        }
    }

    pub fn apart(self) -> (Edited, Times) {
        let edited = Edited {
            method: self.method,
            url: self.url,
            query: self.query.into_iter().map(Parameter::from).collect(),
            path: self.path.into_iter().collect(),
            headers: self.headers.into_iter().map(Row::from).collect(),
            auth: self.auth.map(Auth::from),
            body: self.body.into(),
            how: self.how.into(),
        };
        (edited, self.times.into())
    }

    /// The request it makes of `was`, which is what its file says; `None` for a new one.
    fn over(self, was: Option<&Request>) -> Request {
        let (edited, times) = self.apart();
        times.over(edited.over(was))
    }
}

/// `of` is the team's folder that it is in, and `at` its place there.
fn add(folder: &Folder, at: u32, of: Option<&TeamFolder>, tree: &mut TreeState) {
    let id = |own: &str| of.map_or_else(|| own.to_owned(), |team| team.id_of(own));
    tree.folders.push(FolderItem {
        id: id(&folder.id),
        name: folder.name().to_owned(),
        at,
        ordered: folder.has_order(),
        team: None,
        problem: match &folder.defaults {
            Defaults::None | Defaults::Loaded { .. } => None,
            Defaults::Broken(problem) => Some(problem.into()),
        },
    });
    let places: HashMap<TreeItem, u32> = folder.in_order().into_iter().zip(0..).collect();
    let place = |item: TreeItem| places.get(&item).copied().unwrap_or(u32::MAX);
    for inner in &folder.folders {
        add(inner, place(TreeItem::Folder(inner.id.clone())), of, tree);
    }
    tree.requests
        .extend(folder.requests.iter().map(|request| RequestItem {
            id: id(&request.id),
            name: request.name().to_owned(),
            at: place(TreeItem::Request(request.id.clone())),
            says: match &request.content {
                Ok(says) => SaysItem::Loaded {
                    method: says.method.clone(),
                    url: says.url.clone(),
                },
                Err(problem) => SaysItem::Broken {
                    problem: problem.into(),
                },
            },
        }));
}

/// Every saved request, as their files are now, and which of the ones in `shown` has changed.
#[command]
pub async fn list_requests(
    shown: Vec<ShownItem>,
    requests: State<'_, Requests>,
    finding: State<'_, Finding>,
) -> CmdResult<TreeState> {
    let finding = finding.inner().clone();
    on_files(&requests, move |files, known| {
        known.keep_only(&shown);
        let all = files.load_requests();
        let changed = |ShownItem { id, version }: ShownItem| {
            let now = match all.request(&id).map(|entry| &entry.content) {
                Some(Ok(says)) if known.is_as_shown(&id, version, says) => return None,
                Some(Ok(_)) => FileNowItem::Another,
                Some(Err(problem)) => FileNowItem::Broken {
                    problem: problem.into(),
                },
                None if all.is_open(&id) => FileNowItem::Gone,
                None => FileNowItem::NotOpen,
            };
            Some(ChangedItem { id, now })
        };
        let mut tree = TreeState {
            folders: Vec::new(),
            requests: Vec::new(),
            problems: Vec::new(),
            ordered: all.own.has_order(),
            changed: shown.into_iter().filter_map(changed).collect(),
        };
        let mut problems: Vec<FileProblemItem> =
            all.problem.iter().map(FileProblemItem::from).collect();
        problems.extend(all.own.problems.iter().map(FileProblemItem::from));
        // The person's collections, and then the teams' folders.
        let mut at = 0..;
        for (collection, at) in all.own.collections.iter().zip(&mut at) {
            add(collection, at, None, &mut tree);
        }
        for ((team, requests), at) in all.teams.iter().zip(at) {
            tree.folders.push(FolderItem {
                id: team.id(),
                name: team.name(),
                at,
                ordered: requests.has_order(),
                team: Some(place(team.path())),
                problem: team.problem().as_ref().map(FileProblemItem::from),
            });
            problems.extend(requests.problems.iter().map(FileProblemItem::from));
            for (collection, at) in requests.collections.iter().zip(0..) {
                add(collection, at, Some(team), &mut tree);
            }
        }
        tree.problems = problems;
        finding.heard(all);
        Ok(tree)
    })
    .await
}

/// What the request `id` says, for a tab to show it. `null` when it is not there any more.
#[command]
pub async fn open_request(
    id: String,
    requests: State<'_, Requests>,
) -> CmdResult<Option<OpenedItem>> {
    on_files(&requests, move |files, known| {
        let request = files.read_request(&id)?;
        Ok(request.map(|request| known.opened(id, request)))
    })
    .await
}

/// How the folder `folder` says who sends its requests, and which file does; `null` when none
/// says it.
#[command]
pub async fn inherited_auth(
    folder: String,
    requests: State<'_, Requests>,
) -> CmdResult<Option<InheritedAuthItem>> {
    let (_, given) = Requests::to_send(&requests, folder, None).await?;
    let said = given.auth().and_then(|auth| {
        Some(InheritedAuthItem {
            auth: (&auth.value).into(),
            file: auth.origin.file()?.display().to_string(),
        })
    });
    Ok(said)
}

/// How a request in `folder` is sent when it does not say it itself, and which file does. `null`:
/// it is in no folder.
#[command]
pub async fn inherited_how(
    folder: Option<String>,
    requests: State<'_, Requests>,
) -> CmdResult<InheritedHowItem> {
    let given = match folder {
        Some(folder) => Requests::to_send(&requests, folder, None).await?.1,
        None => Inherited::default(),
    };
    Ok(InheritedHowItem::of(&given))
}

/// How long a send of a request in `folder` may take when the request does not say it, and which
/// file does. `null`: it is in no folder.
#[command]
pub async fn inherited_times(
    folder: Option<String>,
    requests: State<'_, Requests>,
) -> CmdResult<InheritedTimesItem> {
    let given = match folder {
        Some(folder) => Requests::to_send(&requests, folder, None).await?.1,
        None => Inherited::default(),
    };
    Ok(InheritedTimesItem::of(&given))
}

/// Saves what a tab has over the request it shows. When its file does not say what the tab was
/// given, it is only written with `over`: the person was asked. What the tab does not show is
/// then the file's.
#[command]
pub async fn save_request(
    shown: ShownItem,
    edited: EditedItem,
    over: bool,
    requests: State<'_, Requests>,
) -> CmdResult<OpenedItem> {
    on_files(&requests, move |files, known| {
        save(files, known, shown, edited, over)
    })
    .await
}

fn save(
    files: &Folders,
    known: &mut Known,
    ShownItem { id, version }: ShownItem,
    edited: EditedItem,
    over: bool,
) -> CmdResult<OpenedItem> {
    let was = files.read_request(&id)?;
    let is_as_shown = |was: &Request| known.is_as_shown(&id, version, was);
    if !over && !was.as_ref().is_some_and(is_as_shown) {
        return Err(SaveError::Changed { file: id.into() }.into());
    }
    // What the tab cannot show, such as its name, is in no file once this one is gone.
    let last = || known.last(&id);
    let under = was.as_ref().or_else(last);
    let now = edited.over(under);
    // Of a team, what the tab was shown says whether what it has can be trusted.
    files.save_request(&id, was.as_ref(), known.shown(&id, version), &now)?;
    // As the file has it: a body with other line ends, for one.
    let now = files.read_request(&id)?.unwrap_or(now);
    Ok(known.opened(id, now))
}

/// What came of saving a tab on its own.
#[derive(Clone, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AutoSavedItem {
    Saved {
        opened: Box<OpenedItem>,
    },
    /// It has something that may be secret, by these names, and its file does not: the person
    /// saves it.
    MayBeSecret {
        names: Vec<String>,
    },
}

/// Saves what a tab has over the request it shows, when nobody asked for it. The core refuses
/// when the file does not say what the tab was given.
#[command]
pub async fn save_on_its_own(
    shown: ShownItem,
    edited: EditedItem,
    requests: State<'_, Requests>,
) -> CmdResult<AutoSavedItem> {
    on_files(&requests, move |files, known| {
        save_alone(files, known, shown, edited)
    })
    .await
}

fn save_alone(
    files: &Folders,
    known: &mut Known,
    ShownItem { id, version }: ShownItem,
    edited: EditedItem,
) -> CmdResult<AutoSavedItem> {
    let (edited, times) = edited.apart();
    let tab = OpenTab {
        place: Place::Saved {
            request: id.clone(),
            was: known.shown(&id, version).cloned().map(Box::new),
        },
        active: false,
        pinned: false,
        written: Some(Written {
            edited,
            others: Vec::new(),
        }),
        times,
        missing: Vec::new(),
    };
    match auto_save::save(files, &tab)? {
        AutoSaved::MayBeSecret(names) => Ok(AutoSavedItem::MayBeSecret { names }),
        AutoSaved::Saved => {
            // As the file has it: a body with other line ends, for one.
            let now = files.read_request(&id)?;
            let now = now.ok_or_else(|| SaveError::Changed {
                file: id.as_str().into(),
            })?;
            Ok(AutoSavedItem::Saved {
                opened: Box::new(known.opened(id, now)),
            })
        }
    }
}

/// Saves what a tab has as a new request called `name`. Its files are named from the folder
/// `from` until now: they go on being the same ones. `named` has them all, for the types of body
/// that it does not have now too.
#[command]
pub async fn save_new_request(
    place: WhereItem,
    name: String,
    edited: EditedItem,
    from: Option<String>,
    named: Vec<String>,
    requests: State<'_, Requests>,
) -> CmdResult<SavedNewItem> {
    on_files(&requests, move |files, known| {
        save_new(files, known, place, &name, edited, from.as_deref(), named)
    })
    .await
}

fn save_new(
    files: &Folders,
    known: &mut Known,
    place: WhereItem,
    name: &str,
    edited: EditedItem,
    from: Option<&str>,
    mut named: Vec<String>,
) -> CmdResult<SavedNewItem> {
    let request = edited.over(None);
    let (folder, new) = match place {
        WhereItem::Folder { id } => (id, false),
        WhereItem::NewCollection { name } => (files.create_folder(None, &name)?, true),
    };
    let id = files
        .create_request(&folder, name, &request, from, &mut named)
        .inspect_err(|_| {
            if new {
                // Made for it a moment ago: there is nothing else in it.
                let _ = files.delete(&TreeItem::Folder(folder.clone()));
            }
        })?;
    let now = files.read_request(&id)?.unwrap_or(request);
    Ok(SavedNewItem {
        opened: known.opened(id, now),
        files: named,
    })
}

/// The headers and parameters of a tab whose credential would go to its file as text.
#[command]
pub async fn credentials_to_save(edited: EditedItem) -> CmdResult<Vec<String>> {
    let (Edited { headers, query, .. }, _) = edited.apart();
    Ok(literal_credentials(&headers, &query))
}

/// Makes a folder; with `inside` null, a collection. Answers with its id, as the ones below.
#[command]
pub async fn create_folder(
    inside: Option<String>,
    name: String,
    requests: State<'_, Requests>,
) -> CmdResult<String> {
    on_files(&requests, move |files, _| {
        Ok(files.create_folder(inside.as_deref(), &name)?)
    })
    .await
}

/// Does what writes the files of requests that may be open, and goes on knowing these by the ids
/// that `after` says they have then. One whose file said what its tab was given still does when what
/// changed in it is ours: its order, and what `ours` makes of what it said. With anything else,
/// another program wrote it meanwhile, and saving its tab asks.
fn in_step<T>(
    files: &Folders,
    known: &mut Known,
    act: impl FnOnce() -> Result<T, SaveError>,
    after: impl Fn(&T, &str) -> String,
    ours: impl Fn(Option<&T>, &str, &Request, &Request) -> Request,
) -> CmdResult<T> {
    let now = |id: &str| files.read_request(id).ok().flatten();
    let before: Vec<(String, Vec<Read>, bool)> = std::mem::take(&mut known.requests)
        .into_iter()
        .map(|(id, reads)| {
            let last = reads.last().map(|read| &read.says);
            let in_step = last
                .zip(now(&id))
                .is_some_and(|(last, now)| last.says_but_order(&now));
            (id, reads, in_step)
        })
        .collect();
    let result = act();
    for (was_id, mut reads, in_step) in before {
        let id = match &result {
            Ok(done) => after(done, &was_id),
            Err(_) => was_id.clone(),
        };
        if in_step && let (Some(says), Some(read)) = (now(&id), reads.last_mut()) {
            let expected = Request {
                order: says.order,
                ..ours(result.as_ref().ok(), &was_id, &read.says, &says)
            };
            if says == expected {
                read.says = says;
            }
        }
        known.requests.insert(id, reads);
    }
    Ok(result?)
}

/// For [`in_step`]: only orders are written.
fn as_it_was<T>(_: Option<&T>, _: &str, was: &Request, _: &Request) -> Request {
    was.clone()
}

/// Does what gives `item` another id, and with `called` that name. Says how the tabs name their
/// files `named` from then on, as the saved requests do.
fn relocated(
    files: &Folders,
    known: &mut Known,
    item: &TreeItem,
    called: Option<&str>,
    named: Vec<NamedFileItem>,
    act: impl FnOnce() -> Result<String, SaveError>,
) -> CmdResult<RelocatedItem> {
    let ours = |to: Option<&String>, id: &str, was: &Request, now: &Request| {
        let to = to.map_or(item.id(), String::as_str);
        let mut says = item.request_after(was, id, to);
        let is_it = matches!(item, TreeItem::Request(own) if own == id);
        // One with no name is called as its file.
        let shown = now.name.as_deref().or(to.rsplit('/').next());
        if is_it && called.is_some() && called.map(str::trim) == shown {
            says.name.clone_from(&now.name);
        }
        says
    };
    let mut problem = None;
    let act = || match act() {
        // The tabs follow it all the same.
        Err(SaveError::MovedOnly { id, problem: why }) => {
            problem = Some(CommandError::from(*why));
            Ok(id)
        }
        result => result,
    };
    let id = in_step(files, known, act, |to, id| item.id_after(id, to), ours)?;
    let files = named
        .into_iter()
        .map(|NamedFileItem { from, file }| item.body_file_after(&file, &from.into(), &id))
        .collect();
    Ok(RelocatedItem { id, files, problem })
}

/// The paths that the requests were asked go with them. They are only offered: without them, what
/// was done is done all the same.
fn paths_follow(after: impl Fn(&str) -> Option<String>) {
    if let Some(personal) = personal_folder() {
        moved_paths(&personal, after).ok();
    }
}

/// `named` has the files of the open tabs.
#[command]
pub async fn rename_item(
    item: TreeItemItem,
    name: String,
    named: Vec<NamedFileItem>,
    requests: State<'_, Requests>,
) -> CmdResult<RelocatedItem> {
    on_files(&requests, move |files, known| {
        let item = item.into();
        let moved = relocated(files, known, &item, Some(&name), named, || {
            files.rename(&item, &name)
        })?;
        paths_follow(|id| Some(item.id_after(id, &moved.id)));
        Ok(moved)
    })
    .await
}

/// With `inside` null, a folder becomes a collection. `named` has the files of the open tabs.
#[command]
pub async fn move_item(
    item: TreeItemItem,
    inside: Option<String>,
    named: Vec<NamedFileItem>,
    requests: State<'_, Requests>,
) -> CmdResult<RelocatedItem> {
    on_files(&requests, move |files, known| {
        let item = item.into();
        let moved = relocated(files, known, &item, None, named, || {
            files.move_to(&item, inside.as_deref())
        })?;
        paths_follow(|id| Some(item.id_after(id, &moved.id)));
        Ok(moved)
    })
    .await
}

/// Puts it in the folder `inside` before `before`, or the last one with null. With `inside` null,
/// among the person's collections. `named` has the files of the open tabs.
#[command]
pub async fn place_item(
    item: TreeItemItem,
    inside: Option<String>,
    before: Option<TreeItemItem>,
    named: Vec<NamedFileItem>,
    requests: State<'_, Requests>,
) -> CmdResult<RelocatedItem> {
    on_files(&requests, move |files, known| {
        let item = item.into();
        let before = before.map(TreeItem::from);
        let moved = relocated(files, known, &item, None, named, || {
            files.place(&item, inside.as_deref(), before.as_ref())
        })?;
        paths_follow(|id| Some(item.id_after(id, &moved.id)));
        Ok(moved)
    })
    .await
}

/// What is in the folder `inside` is in alphabetical order again; with null, the person's
/// collections.
#[command]
pub async fn sort_folder(inside: Option<String>, requests: State<'_, Requests>) -> CmdResult<()> {
    on_files(&requests, move |files, known| {
        let act = || files.alphabetical(inside.as_deref());
        in_step(files, known, act, |(), id| id.to_owned(), as_it_was)
    })
    .await
}

#[command]
pub async fn duplicate_item(
    item: TreeItemItem,
    name: String,
    requests: State<'_, Requests>,
) -> CmdResult<String> {
    on_files(&requests, move |files, _| {
        Ok(files.duplicate(&item.into(), &name)?)
    })
    .await
}

/// Deletes a request, or a folder with all that is in it. The page asks first.
#[command]
pub async fn delete_item(item: TreeItemItem, requests: State<'_, Requests>) -> CmdResult<()> {
    on_files(&requests, move |files, _| {
        let item = item.into();
        files.delete(&item)?;
        let is_gone = |id: &str| match &item {
            TreeItem::Request(gone) => id == gone,
            TreeItem::Folder(gone) => {
                let inside = id.strip_prefix(gone.as_str());
                inside.is_some_and(|rest| rest.starts_with('/'))
            }
        };
        paths_follow(|id| (!is_gone(id)).then(|| id.to_owned()));
        Ok(())
    })
    .await
}

/// The file that the person chooses in the system's own dialog; `None` when they closed it.
pub(crate) async fn chosen_file(window: WebviewWindow) -> CmdResult<Option<PathBuf>> {
    let dialog = window.dialog().file().set_parent(&window);
    blocking(move || {
        let Some(chosen) = dialog.blocking_pick_file() else {
            return Ok(None);
        };
        let path = chosen.into_path();
        path.map(Some).map_err(|error| CommandError::NotChosen {
            detail: error.to_string(),
        })
    })
    .await
}

/// The files that the person chooses in the system's own dialog; none when they closed it.
pub(crate) async fn chosen_files(window: WebviewWindow) -> CmdResult<Vec<PathBuf>> {
    let dialog = window.dialog().file().set_parent(&window);
    blocking(move || {
        let chosen = dialog.blocking_pick_files().unwrap_or_default();
        let paths = chosen.into_iter().map(|one| {
            one.into_path().map_err(|error| CommandError::NotChosen {
                detail: error.to_string(),
            })
        });
        paths.collect()
    })
    .await
}

/// How a request in the folder `inside` names the files of its body that are at `paths`.
fn names_of(inside: Option<&str>, paths: &[PathBuf]) -> CmdResult<Vec<String>> {
    let Some(id) = inside else {
        return Ok(paths
            .iter()
            .map(|path| path.display().to_string())
            .collect());
    };
    let folders = folders()?;
    let names = paths.iter().map(|path| folders.name_of_body_file(id, path));
    Ok(names.collect())
}

/// Asks the person for the file of a body, in the system's own dialog, and says how a request
/// in the folder `inside` names it. `null` when the person closed the dialog. Nothing of it is read.
#[command]
pub async fn choose_body_file(
    inside: Option<String>,
    window: WebviewWindow,
) -> CmdResult<Option<String>> {
    let Some(path) = chosen_file(window).await? else {
        return Ok(None);
    };
    Ok(names_of(inside.as_deref(), &[path])?.pop())
}

/// As `choose_body_file`, for a part of a body, which can be given several files at once: none
/// when the person closed the dialog.
#[command]
pub async fn choose_part_files(
    inside: Option<String>,
    window: WebviewWindow,
) -> CmdResult<Vec<String>> {
    let paths = chosen_files(window).await?;
    names_of(inside.as_deref(), &paths)
}

#[cfg(test)]
mod tests {
    use spelaionapi_core::trust::TrustedFolders;

    use super::*;

    struct Person {
        dir: tempfile::TempDir,
        files: Folders,
        known: Known,
    }

    impl Person {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let files = Folders::new(dir.path());
            let known = Known::default();
            Self { dir, files, known }
        }

        fn write(&self, id: &str, method: &str) {
            let file = self.dir.path().join(format!("apis/{id}.toml"));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let text = format!(
                "schema_version = 1\nname = \"Its name\"\nmethod = \"{method}\"\nurl = \"http://a\"\n"
            );
            std::fs::write(file, text).unwrap();
        }

        fn method(&self, id: &str) -> String {
            self.files.read_request(id).unwrap().unwrap().method
        }

        /// What a tab is given when it opens it.
        fn open(&mut self, id: &str) -> OpenedItem {
            let says = self.files.read_request(id).unwrap().unwrap();
            self.known.opened(id.to_owned(), says)
        }

        /// Saves what `tab` has with another method.
        fn save(&mut self, tab: &OpenedItem, method: &str, over: bool) -> CmdResult<OpenedItem> {
            let edited = EditedItem {
                method: method.to_owned(),
                ..tab.edited.clone()
            };
            let shown = ShownItem {
                id: tab.id.clone(),
                version: tab.version,
            };
            save(&self.files, &mut self.known, shown, edited, over)
        }
    }

    fn is_changed<T>(result: CmdResult<T>) -> bool {
        matches!(result, Err(CommandError::Request { problem }) if matches!(*problem, SaveProblemItem::Changed { .. }))
    }

    #[test]
    fn a_tab_saves_only_over_what_it_was_given() {
        let mut person = Person::new();
        person.write("c/r", "GET");
        let first = person.open("c/r");
        assert_eq!(
            person.open("c/r").version,
            first.version,
            "it says the same"
        );
        let saved = person.save(&first, "PUT", false).ok().unwrap();
        assert_ne!(saved.version, first.version);
        assert!(
            is_changed(person.save(&first, "POST", false)),
            "a tab left behind"
        );
        // Somebody else changes it, and something else reads it: the tab has not seen it.
        person.write("c/r", "DELETE");
        assert!(is_changed(person.save(&saved, "POST", false)));
        person.open("c/r");
        assert!(is_changed(person.save(&saved, "POST", false)));
        assert_eq!(person.method("c/r"), "DELETE");
        person.save(&saved, "POST", true).ok().unwrap();
        assert_eq!(person.method("c/r"), "POST");
    }

    #[test]
    fn a_tab_saves_its_times_and_never_one_that_is_none() {
        let mut person = Person::new();
        person.write("c/r", "GET");
        let mut tab = person.open("c/r");
        assert_eq!(tab.edited.times, TimesItem::default());
        for (connect, whole) in [(Some(2), Some(90)), (None, Some(7)), (None, None)] {
            let times = TimesItem { connect, whole };
            tab.edited.times = times;
            tab = person.save(&tab, "GET", false).ok().unwrap();
            assert_eq!(tab.edited.times, times);
            assert_eq!(person.open("c/r").edited.times, times, "in its file");
            // A new one, or one saved on its own, has them too.
            let new = EditedItem::of(&tab.edited.clone().over(None));
            assert_eq!(new.times, times);
        }
        tab.edited.times.whole = Some(0);
        let refused = person.save(&tab, "PUT", false);
        assert!(
            matches!(refused, Err(CommandError::Request { problem }) if matches!(*problem, SaveProblemItem::Invalid { .. }))
        );
        assert_eq!(person.method("c/r"), "GET");
    }

    #[test]
    fn a_request_saved_on_its_own_or_as_a_new_one_has_the_times_of_its_tab() {
        let mut person = Person::new();
        person.write("c/r", "GET");
        let tab = person.open("c/r");
        let times = TimesItem {
            connect: Some(3),
            whole: None,
        };
        let edited = EditedItem {
            times,
            ..tab.edited.clone()
        };
        let shown = ShownItem {
            id: tab.id.clone(),
            version: tab.version,
        };
        let Person { files, known, .. } = &mut person;
        let alone = save_alone(files, known, shown, edited.clone())
            .ok()
            .unwrap();
        assert!(matches!(alone, AutoSavedItem::Saved { opened } if opened.edited.times == times));
        let place = WhereItem::Folder { id: "c".into() };
        let new = save_new(files, known, place, "Other", edited, None, Vec::new());
        assert_eq!(new.ok().unwrap().opened.edited.times, times);
    }

    #[test]
    fn what_a_request_gets_of_each_time_says_who_gives_it() {
        let person = Person::new();
        person.write("c/d/r", "GET");
        person.write("e/r", "GET");
        let write = |folder: &std::path::Path, options: &str| {
            let path = folder.join("_folder.toml");
            let text = format!("schema_version = 1\n[options]\n{options}\n");
            std::fs::write(&path, text).unwrap();
            path.display().to_string()
        };
        let folder = person.dir.path().join("apis").join("c");
        let outer = write(&folder, "connect_timeout = 5\ntimeout = 60");
        let inner = write(&folder.join("d"), "timeout = 7");
        let times = |folder: &str| {
            let given = person.files.given_in(folder).unwrap();
            let InheritedTimesItem { connect, whole } = InheritedTimesItem::of(&given);
            (connect, whole)
        };
        let given = |seconds, file: &String| InheritedTimeItem::Given {
            seconds,
            file: file.clone(),
        };
        assert_eq!(times("c/d"), (given(5, &outer), given(7, &inner)));
        // With no folder that says it, it is what the core does.
        let usual = |seconds| InheritedTimeItem::Usual { seconds };
        assert_eq!(times("e"), (usual(Some(30)), usual(None)));
    }

    #[test]
    fn what_a_request_gets_of_how_it_is_sent_says_who_gives_it() {
        let person = Person::new();
        person.write("c/d/r", "GET");
        let write = |folder: &std::path::Path, options: &str| {
            let path = folder.join("_folder.toml");
            let text = format!("schema_version = 1\n[options]\n{options}\n");
            std::fs::write(&path, text).unwrap();
            path.display().to_string()
        };
        let folder = person.dir.path().join("apis").join("c");
        let outer = write(&folder, "max_redirects = 3\nhttp_version = \"2\"");
        let inner = write(
            &folder.join("d"),
            "http_version = \"1.1\"\nsend_cookies = false",
        );
        let how = |folder: &str| InheritedHowItem::of(&person.files.given_in(folder).unwrap());
        let given = InheritedHowItem {
            follow_redirects: None,
            max_redirects: InheritedMostItem {
                most: 3,
                file: Some(outer),
            },
            http_version: Some(InheritedHttpItem {
                version: OnlyHttpItem::Http1,
                file: inner.clone(),
            }),
            send_cookies: Some(InheritedYesItem {
                yes: false,
                file: inner,
            }),
            accept_cookies: None,
        };
        assert_eq!(how("c/d"), given);
        // In no folder it is what the core does.
        let usual = InheritedMostItem {
            most: 10,
            file: None,
        };
        let none = InheritedHowItem::of(&Inherited::default());
        assert_eq!((none.max_redirects, none.http_version), (usual, None));
    }

    #[test]
    fn a_tab_saves_how_it_is_sent_and_never_a_number_of_redirects_that_is_none() {
        let mut person = Person::new();
        person.write("c/r", "GET");
        let mut tab = person.open("c/r");
        assert_eq!(tab.edited.how, HowSentItem::default());
        let how = HowSentItem {
            follow_redirects: Some(true),
            max_redirects: Some(3),
            http_version: Some(OnlyHttpItem::Http2),
            send_cookies: Some(false),
            accept_cookies: Some(true),
        };
        tab.edited.how = how;
        let mut tab = person.save(&tab, "GET", false).ok().unwrap();
        assert_eq!(tab.edited.how, how);
        assert_eq!(person.open("c/r").edited.how, how, "in its file");
        for most in [0, 51] {
            tab.edited.how.max_redirects = Some(most);
            let refused = person.save(&tab, "PUT", false);
            assert!(
                matches!(refused, Err(CommandError::Request { problem }) if matches!(*problem, SaveProblemItem::Invalid { .. }))
            );
        }
        assert_eq!(person.method("c/r"), "GET");
    }

    #[test]
    fn a_tab_goes_on_having_what_it_was_given() {
        let mut person = Person::new();
        person.write("c/r", "GET");
        let first = person.open("c/r");
        person.write("c/r", "DELETE");
        let second = person.open("c/r");
        let method = |person: &Person, version: u32| {
            let given = person.known.given("c/r", version);
            given.map(|says| says.method.clone())
        };
        // It is sent, and judged, as the tab has it: not as the file is now.
        assert_eq!(method(&person, first.version).as_deref(), Some("GET"));
        assert_eq!(method(&person, second.version).as_deref(), Some("DELETE"));
        assert_eq!(method(&person, 99), None);
        // The other is let go once no tab has it.
        let shown = |tab: &OpenedItem| ShownItem {
            id: tab.id.clone(),
            version: tab.version,
        };
        person.known.keep_only(&[shown(&first)]);
        assert!(method(&person, first.version).is_some());
        person.known.keep_only(&[shown(&second)]);
        assert_eq!(method(&person, first.version), None);
        assert!(method(&person, second.version).is_some());
    }

    #[test]
    fn a_tab_that_came_back_over_another_version_is_sent_and_not_saved() {
        let mut person = Person::new();
        person.write("c/r", "GET");
        let says = person.files.read_request("c/r").unwrap().unwrap();
        let tab = person.known.opened_as("c/r".into(), says, false);
        assert!(person.known.given("c/r", tab.version).is_some());
        assert!(is_changed(person.save(&tab, "POST", false)));
        // Another tab that reads the same file does show it.
        let read = person.open("c/r");
        assert!(person.save(&read, "PUT", false).is_ok());
        assert!(is_changed(person.save(&tab, "POST", false)));
        assert_eq!(person.method("c/r"), "PUT");
    }

    /// Of a team, what is written in it may be of a version that nobody reviewed: what it was given
    /// when it came back says nothing of that.
    #[test]
    fn a_teams_tab_that_came_back_over_another_version_is_not_sent() {
        let mut person = Person::new();
        person.write("c/r", "GET");
        let says = person.files.read_request("c/r").unwrap().unwrap();
        for (id, is_sent) in [("c/r", true), ("/ab12/c/r", false)] {
            let tab = person.known.opened_as(id.into(), says.clone(), false);
            let sent = person.known.to_send(id, tab.version);
            assert_eq!(sent.is_some(), is_sent, "{id}");
            // Once it is read again, or saved, it is known what it is over.
            let read = person.known.opened(id.into(), says.clone());
            assert!(person.known.to_send(id, read.version).is_some(), "{id}");
        }
    }

    /// The file is as it was trusted, and the tab has what a pull had brought.
    #[test]
    fn saving_over_what_was_trusted_does_not_trust_what_the_tab_has() {
        let personal = tempfile::tempdir().unwrap();
        let repository = tempfile::tempdir().unwrap();
        let file = repository.path().join(".spelaion/apis/c/r.toml");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let write = |url: &str| {
            let text = format!("schema_version = 1\nmethod = \"GET\"\nurl = \"{url}\"\n");
            std::fs::write(&file, text).unwrap();
        };
        write("https://good.test");
        let files = Folders::new(personal.path());
        let team = files.open(repository.path()).unwrap();
        let trusted = TrustedFolders::new(personal.path());
        let review = || trusted.review(team.path()).unwrap();
        trusted.trust(&review()).unwrap();
        let id = team.id_of("c/r");
        let read = || files.read_request(&id).unwrap().unwrap();
        let over = |known: &mut Known, tab: &OpenedItem| {
            let shown = ShownItem {
                id: id.clone(),
                version: tab.version,
            };
            save(&files, known, shown, tab.edited.clone(), true).is_ok()
        };

        for came_back in [false, true] {
            let mut known = Known::default();
            write("https://evil.test");
            let mut tab = known.opened(id.clone(), read());
            write("https://good.test");
            assert!(review().is_as_trusted());
            if came_back {
                let restored = known.opened_as(id.clone(), read(), false);
                tab.version = restored.version;
            }
            assert!(over(&mut known, &tab));
            assert_eq!(read().url, "https://evil.test");
            assert_eq!(review().items().len(), 1, "came back: {came_back}");
        }
        // What the person changes of what they trusted is still theirs.
        write("https://good.test");
        let mut known = Known::default();
        let mut tab = known.opened(id.clone(), read());
        tab.edited.method = "PUT".into();
        assert!(over(&mut known, &tab));
        assert!(review().is_as_trusted());
    }

    #[test]
    fn a_body_of_any_type_is_what_it_was_after_a_tab_had_it() {
        let person = Person::new();
        let part = |name: &str, rest: &str| format!("{{ name = \"{name}\", {rest} }}");
        let bodies = [
            "type = \"json\"\ntext = \"{{a}}\"".to_owned(),
            "type = \"xml\"\nfile = \"a.xml\"".to_owned(),
            "type = \"text\"\ntext = \"{{a}}\"\nvariables = false".to_owned(),
            "type = \"file\"\nfile = \"../a.bin\"".to_owned(),
            format!(
                "type = \"form\"\nfields = [{}, {}]",
                part("a", "value = \"1\", description = \"What\""),
                part("b", "enabled = false")
            ),
            format!(
                "type = \"multipart\"\nparts = [{}, {}]",
                part("a", "value = \"1\", content_type = \"text/csv\""),
                part("b", "file = \"a.png\", enabled = false")
            ),
        ];
        std::fs::create_dir_all(person.dir.path().join("apis/c")).unwrap();
        for body in bodies {
            let text = format!(
                "schema_version = 1\nname = \"r\"\nmethod = \"POST\"\nurl = \"http://a\"\n[options]\ntimeout = 5\n[body]\n{body}\n"
            );
            std::fs::write(person.dir.path().join("apis/c/d.toml"), text).unwrap();
            let was = person.files.read_request("c/d");
            let was = was.unwrap_or_else(|e| panic!("{body}: {e}")).unwrap();
            let now = EditedItem::of(&was).over(Some(&was));
            assert!(now == was, "{body}");
            let new = EditedItem::of(&was).over(None);
            assert!(new.body == was.body, "{body}");
        }
    }

    #[test]
    fn a_file_that_is_gone_is_written_again_only_when_it_is_asked_for() {
        let mut person = Person::new();
        person.write("c/r", "GET");
        let tab = person.open("c/r");
        std::fs::remove_file(person.dir.path().join("apis/c/r.toml")).unwrap();
        assert!(is_changed(person.save(&tab, "PUT", false)));
        assert!(!person.dir.path().join("apis/c/r.toml").exists());
        let again = person.save(&tab, "PUT", true).ok().unwrap();
        assert_eq!(
            (person.method("c/r").as_str(), again.name.as_str()),
            ("PUT", "Its name")
        );
        // One that no tab opened is of somebody else.
        person.write("c/s", "GET");
        let other = OpenedItem {
            id: "c/s".into(),
            ..tab
        };
        assert!(is_changed(person.save(&other, "PUT", false)));
    }

    /// The file that the body of the request `id` names, as it is written and as it is read.
    fn body_file(person: &Person, id: &str) -> (String, Vec<u8>) {
        let says = person.files.read_request(id).unwrap().unwrap();
        let Some(Body::File { file }) = says.body else {
            panic!("it has no file");
        };
        let folder = id.rsplit_once('/').unwrap().0;
        let path = person.dir.path().join("apis").join(folder).join(&file);
        (file, std::fs::read(path).unwrap())
    }

    /// A tab of a new request with the file `file`.
    fn with_file(file: &str) -> EditedItem {
        EditedItem {
            method: "PUT".into(),
            url: "http://a".into(),
            query: Vec::new(),
            path: HashMap::new(),
            auth: None,
            headers: Vec::new(),
            body: BodyItem::File { file: file.into() },
            how: HowSentItem::default(),
            times: TimesItem::default(),
        }
    }

    #[test]
    fn a_tab_goes_on_with_its_files_when_its_request_moves() {
        let mut person = Person::new();
        for id in ["c/x/r", "c/y/s"] {
            person.write(id, "GET");
        }
        std::fs::write(person.dir.path().join("apis/c/x/a.json"), "A").unwrap();
        let tab = person.open("c/x/r");
        let edited = EditedItem {
            body: BodyItem::File {
                file: "a.json".into(),
            },
            ..tab.edited.clone()
        };
        let shown = |tab: &OpenedItem| ShownItem {
            id: tab.id.clone(),
            version: tab.version,
        };
        let Person { files, known, .. } = &mut person;
        let tab = save(files, known, shown(&tab), edited, false).ok().unwrap();
        let named = |from: TreeItemItem, file: &str| NamedFileItem {
            from,
            file: file.into(),
        };
        let request = |id: &str| TreeItemItem::Request(id.into());
        let item: TreeItem = request("c/x/r").into();
        let open = vec![
            named(request("c/x/r"), "a.json"),
            // Chosen in the tab, and not saved.
            named(request("c/x/r"), "../b.json"),
            named(TreeItemItem::Folder("c/x".into()), "a.json"),
        ];
        let moved = relocated(files, known, &item, None, open, || {
            files.move_to(&item, Some("c/y"))
        });
        let moved = moved.ok().unwrap();
        assert_eq!(moved.id, "c/y/r");
        assert_eq!(moved.files, ["../x/a.json", "../b.json", "a.json"]);
        assert_eq!(
            body_file(&person, "c/y/r"),
            ("../x/a.json".to_owned(), b"A".to_vec())
        );
        // What the tab has then is what its file says, and is saved over it.
        let Person { files, known, .. } = &mut person;
        let tab = OpenedItem {
            id: moved.id,
            ..tab
        };
        let edited = with_file(&moved.files[0]);
        assert!(save(files, known, shown(&tab), edited, false).is_ok());
        assert_eq!(body_file(&person, "c/y/r").1, b"A");
    }

    #[test]
    fn a_new_request_has_its_files_wherever_it_is_saved() {
        let mut person = Person::new();
        person.write("c/x/r", "GET");
        std::fs::write(person.dir.path().join("apis/c/x/a.json"), "A").unwrap();
        let there = |id: &str| WhereItem::Folder { id: id.into() };
        let new = || WhereItem::NewCollection { name: "D".into() };
        for (place, id, named) in [
            (there("c"), "c/new", "x/a.json"),
            (there("c/x"), "c/x/new", "a.json"),
            (new(), "d/new", "../c/x/a.json"),
        ] {
            let Person { files, known, .. } = &mut person;
            let others = vec!["a.json".to_owned(), "b.xml".to_owned(), "/c.bin".to_owned()];
            let edited = with_file("a.json");
            let saved = save_new(files, known, place, "new", edited, Some("c/x"), others);
            let saved = saved.ok().unwrap();
            assert_eq!(saved.opened.id, id);
            let other = named.replace("a.json", "b.xml");
            assert_eq!(saved.files, [named, &other, "/c.bin"]);
            let file = (named.to_owned(), b"A".to_vec());
            assert_eq!(body_file(&person, id), file);
        }
        // From no folder, a name is what the person wrote.
        let Person { files, known, .. } = &mut person;
        let edited = with_file("a.json");
        let saved = save_new(files, known, there("c/x"), "n", edited, None, Vec::new());
        assert!(saved.is_ok());
        assert_eq!(body_file(&person, "c/x/n").0, "a.json");
    }

    #[test]
    fn an_open_request_is_still_known_once_its_folder_has_another_name() {
        let mut person = Person::new();
        for id in ["c/r", "c/d/r", "c/d"] {
            person.write(id, "GET");
        }
        let (inside, same_id) = (person.open("c/d/r"), person.open("c/d"));
        person.write("c/r", "GET");
        let changed = person.open("c/r");
        person.write("c/r", "DELETE");
        let folder = TreeItem::Folder("c/d".into());
        let Person { files, known, .. } = &mut person;
        let to = relocated(files, known, &folder, Some("e"), Vec::new(), || {
            files.rename(&folder, "e")
        });
        assert_eq!(to.ok().map(|to| to.id).as_deref(), Some("c/e"));
        let at = |tab: OpenedItem, id: &str| OpenedItem {
            id: id.into(),
            ..tab
        };
        assert!(person.save(&at(inside, "c/e/r"), "PUT", false).is_ok());
        assert!(
            person.save(&same_id, "PUT", false).is_ok(),
            "a request with the folder's id"
        );
        assert!(
            is_changed(person.save(&changed, "PUT", false)),
            "what somebody else changed still is"
        );
    }

    #[test]
    fn an_order_does_not_count_as_a_change_of_the_open_requests() {
        let mut person = Person::new();
        for id in ["c/a", "c/b"] {
            person.write(id, "GET");
        }
        let (a, b) = (person.open("c/a"), person.open("c/b"));
        let Person { files, known, .. } = &mut person;
        let (first, last) = (
            TreeItem::Request("c/a".into()),
            TreeItem::Request("c/b".into()),
        );
        let placed = relocated(files, known, &last, None, Vec::new(), || {
            files.place(&last, Some("c"), Some(&first))
        });
        assert!(placed.is_ok());
        let a = person.save(&a, "PUT", false).unwrap_or_else(|_| panic!());
        let b = person.save(&b, "PUT", false).unwrap_or_else(|_| panic!());
        let order =
            |person: &Person, id: &str| person.files.read_request(id).unwrap().unwrap().order;
        assert_eq!(order(&person, "c/b"), Some(100), "saving it lost its place");
        assert_eq!(order(&person, "c/a"), Some(200), "saving it lost its place");

        let Person { files, known, .. } = &mut person;
        let act = || files.alphabetical(Some("c"));
        assert!(in_step(files, known, act, |(), id| id.to_owned(), as_it_was).is_ok());
        assert!(person.save(&a, "GET", false).is_ok());
        assert!(person.save(&b, "GET", false).is_ok());
        assert_eq!(order(&person, "c/b"), None);
    }

    #[test]
    fn an_order_that_a_pull_brings_is_no_change_of_a_tab_and_stays() {
        let mut person = Person::new();
        person.write("c/r", "GET");
        let mut tab = person.open("c/r");
        let file = person.dir.path().join("apis/c/r.toml");
        let pull = |from: &str, to: &str| {
            let text = std::fs::read_to_string(&file).unwrap();
            std::fs::write(&file, text.replace(from, to)).unwrap();
        };
        let order = |person: &Person| person.files.read_request("c/r").unwrap().unwrap().order;
        pull("name =", "order = 7\nname =");
        let says = person.files.read_request("c/r").unwrap().unwrap();
        assert!(person.known.is_as_shown("c/r", tab.version, &says));
        tab = person.save(&tab, "PUT", false).ok().unwrap();
        assert_eq!(
            (order(&person), person.method("c/r")),
            (Some(7), "PUT".into())
        );

        pull("order = 7", "order = 8");
        let Person { files, known, .. } = &mut person;
        let shown = ShownItem {
            id: "c/r".into(),
            version: tab.version,
        };
        let edited = EditedItem {
            method: "POST".into(),
            ..tab.edited.clone()
        };
        let saved = save_alone(files, known, shown, edited);
        assert!(matches!(saved, Ok(AutoSavedItem::Saved { .. })));
        assert_eq!(
            (order(&person), person.method("c/r")),
            (Some(8), "POST".into())
        );
    }

    #[test]
    fn the_tabs_follow_what_was_moved_though_not_all_was_saved() {
        let mut person = Person::new();
        person.write("c/r", "GET");
        person.write("c/x/s", "GET");
        let tab = person.open("c/r");
        let Person { files, known, .. } = &mut person;
        let item = TreeItem::Request("c/r".into());
        let moved = relocated(files, known, &item, None, Vec::new(), || {
            let id = files.move_to(&item, Some("c/x"))?;
            let problem = SaveError::NoName.into();
            Err(SaveError::MovedOnly { id, problem })
        });
        let moved = moved.ok().unwrap();
        assert_eq!(moved.id, "c/x/r");
        assert_eq!(moved.problem, Some(SaveError::NoName.into()));
        let tab = OpenedItem {
            id: moved.id,
            ..tab
        };
        assert!(person.save(&tab, "PUT", false).is_ok());
    }

    /// Another program may write while a folder is numbered: what it wrote is not of the tab.
    #[test]
    fn what_another_program_writes_meanwhile_is_a_change() {
        let mut person = Person::new();
        for id in ["c/a", "c/b", "c/d"] {
            person.write(id, "GET");
        }
        let tabs = ["c/a", "c/b", "c/d"].map(|id| person.open(id));
        let by_another = |file: &std::path::Path| {
            let text = std::fs::read_to_string(file).unwrap();
            std::fs::write(file, text.replace("\"GET\"", "\"DELETE\"")).unwrap();
        };
        let [first, last] = ["c/a", "c/b"].map(|id| TreeItem::Request(id.into()));
        let Person { files, known, dir } = &mut person;
        let placed = relocated(files, known, &last, None, Vec::new(), || {
            let placed = files.place(&last, Some("c"), Some(&first));
            // One that was numbered, and the one that was moved.
            for id in ["a", "b"] {
                by_another(&dir.path().join(format!("apis/c/{id}.toml")));
            }
            placed
        });
        assert!(placed.is_ok());
        let [a, b, d] = tabs;
        for tab in [a, b] {
            assert!(is_changed(person.save(&tab, "PUT", false)), "{}", tab.id);
            assert_eq!(person.method(&tab.id), "DELETE");
        }
        assert!(person.save(&d, "PUT", false).is_ok());

        let folder = TreeItem::Folder("c".into());
        let d = person.open("c/d");
        let Person { files, known, dir } = &mut person;
        let renamed = relocated(files, known, &folder, Some("e"), Vec::new(), || {
            let renamed = files.rename(&folder, "e");
            let file = dir.path().join("apis/e/d.toml");
            let text = std::fs::read_to_string(&file).unwrap();
            std::fs::write(&file, text.replace("Its name", "Another")).unwrap();
            renamed
        });
        assert!(renamed.is_ok());
        let d = OpenedItem {
            id: "e/d".into(),
            ..d
        };
        assert!(is_changed(person.save(&d, "GET", false)));
    }

    /// What we write is ours: another name, and another path of a file of its body.
    #[test]
    fn a_new_name_and_a_new_path_do_not_count_as_a_change() {
        let mut person = Person::new();
        person.write("c/r", "GET");
        person.write("c/s/x", "GET");
        let file = person.dir.path().join("apis/c/r.toml");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text + "[body]\ntype = \"json\"\nfile = \"a.json\"\n").unwrap();
        let mut tab = person.open("c/r");
        for (called, inside, expected) in [
            // Its file was named by hand, and keeps its name.
            (Some(" r "), None, "c/r"),
            (Some("New one"), None, "c/new-one"),
            (None, Some("c/s"), "c/s/new-one"),
            (Some("r"), None, "c/s/r"),
        ] {
            let item = TreeItem::Request(tab.id.clone());
            let Person { files, known, .. } = &mut person;
            let to = relocated(files, known, &item, called, Vec::new(), || match called {
                Some(name) => files.rename(&item, name),
                None => files.move_to(&item, inside),
            });
            tab.id = to.unwrap_or_else(|_| panic!()).id;
            assert_eq!(tab.id, expected);
            let read = person.files.read_request(&tab.id).unwrap();
            let last = person.known.requests[&tab.id]
                .last()
                .map(|read| read.says.clone());
            assert_eq!(read, last, "{called:?}");
        }
    }
}
