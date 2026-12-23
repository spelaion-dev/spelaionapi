//! The saved requests: the tree of the side panel, and the ones that are open in a tab. The core
//! reads and writes their files; here each open one keeps what its file said, so that a file
//! somebody else changed is never written over without asking.
//!
//! Only the person's own: a team's folder is opened once the app can show its review (`trust`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaion_files::FileOf;
use spelaionapi_core::collections::{
    ApiKeyPlace, Auth, Body, CollectionsFolder, Content, Defaults, Edited, Folder, Inherited, Part,
    Request, ResolveError, Row, SaveError, TreeItem, body_file_from,
};
use spelaionapi_core::{literal_credentials, personal_folder};
use spelaionapi_desktop_macros::command;
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::problems::FileProblemItem;
use crate::sends::TextKindItem;

/// The open requests, by their id. Held while anything is done to the files: one thing at a time.
#[derive(Clone, Default)]
pub struct Requests {
    known: Arc<Mutex<Known>>,
}

#[derive(Default)]
pub(crate) struct Known {
    requests: HashMap<String, Read>,
    last: u32,
}

/// What a request's file said when it was last read or saved.
struct Read {
    says: Request,
    /// Another one each time that the file said something else. A tab saves over the one it
    /// shows, never over one that it has not shown.
    version: u32,
}

impl Known {
    /// The version of what no tab was given.
    pub const NOT_SHOWN: u32 = 0;

    fn read(&mut self, id: &str, says: Request) -> u32 {
        if let Some(read) = self.requests.get(id)
            && read.says == says
        {
            return read.version;
        }
        self.last += 1;
        let version = self.last;
        self.requests.insert(id.to_owned(), Read { says, version });
        version
    }

    /// What a tab that shows `version` was given.
    pub fn shown(&self, id: &str, version: u32) -> Option<&Request> {
        let read = self.requests.get(id)?;
        (read.version == version).then_some(&read.says)
    }

    /// Knows from now on that the file of `id` says `request`, which is what a tab is given.
    pub fn opened(&mut self, id: String, request: Request) -> OpenedItem {
        let own = id.rsplit('/').next().unwrap_or(&id);
        OpenedItem {
            name: request.name.clone().unwrap_or_else(|| own.to_owned()),
            edited: Edited::of(&request).into(),
            credentials: literal_credentials(request.headers.iter().chain(&request.query)),
            version: self.read(&id, request),
            id,
        }
    }
}

/// Does `work` on the person's requests, where waiting for the disk holds nothing else.
async fn on_files<T: Send + 'static>(
    requests: &State<'_, Requests>,
    work: impl FnOnce(&CollectionsFolder, &mut Known) -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    let requests = requests.inner().clone();
    blocking(move || {
        let mut known = requests.known();
        work(&folder()?, &mut known)
    })
    .await
}

pub(crate) fn folder() -> CmdResult<CollectionsFolder> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    Ok(CollectionsFolder::new(&personal, FileOf::Person))
}

impl Requests {
    /// Held while anything is done to the files.
    pub(crate) fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The request `id` as its file said, and what its folders give, as they are now.
    pub async fn to_send(
        requests: &State<'_, Requests>,
        folder: String,
        id: Option<String>,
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
            let saved = id.map(|id| match known.requests.get(&id) {
                Some(read) => Ok(read.says.clone()),
                None => Err(CommandError::from(SaveError::Changed { file: id.into() })),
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderItem {
    /// `shop/orders`. With no `/`, a collection.
    pub id: String,
    pub name: String,
    /// Its `_folder.toml` does not load.
    pub problem: Option<FileProblemItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RequestItem {
    /// `shop/orders/search`.
    pub id: String,
    pub name: String,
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

/// What a tab has of a request. It may hold a secret that the person typed: it has no `Debug`.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EditedItem {
    pub method: String,
    /// Without its query.
    pub url: String,
    pub query: Vec<RowItem>,
    pub path: HashMap<String, String>,
    pub headers: Vec<RowItem>,
    /// `null`: its folder's.
    pub auth: Option<AuthItem>,
    pub body: BodyItem,
    /// Whether redirects are followed. `null`: what its folder says.
    pub follow_redirects: Option<bool>,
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

/// Whether the redirects of a request that says nothing are followed, and who says it.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct InheritedRedirectsItem {
    pub follow: bool,
    /// The folder's file.
    pub file: String,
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
            SaveError::Exists { file } => SaveProblemItem::Exists { file: shown(file) },
            SaveError::BadName { name } => SaveProblemItem::BadName { name },
            SaveError::NoName => SaveProblemItem::NoName,
            SaveError::NotInCollection => SaveProblemItem::NotInCollection,
            SaveError::IntoItself => SaveProblemItem::IntoItself,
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
        }
    }
}

impl From<Edited> for EditedItem {
    fn from(edited: Edited) -> Self {
        Self {
            method: edited.method,
            url: edited.url,
            query: edited.query.iter().map(RowItem::from).collect(),
            path: edited.path.into_iter().collect(),
            headers: edited.headers.iter().map(RowItem::from).collect(),
            auth: edited.auth.as_ref().map(AuthItem::from),
            body: edited.body.as_ref().map_or(BodyItem::None, BodyItem::from),
            follow_redirects: edited.follow_redirects,
        }
    }
}

impl From<EditedItem> for Edited {
    fn from(edited: EditedItem) -> Self {
        Self {
            method: edited.method,
            url: edited.url,
            query: edited.query.into_iter().map(Row::from).collect(),
            path: edited.path.into_iter().collect(),
            headers: edited.headers.into_iter().map(Row::from).collect(),
            auth: edited.auth.map(Auth::from),
            body: edited.body.into(),
            follow_redirects: edited.follow_redirects,
        }
    }
}

fn add(folder: &Folder, tree: &mut TreeState) {
    tree.folders.push(FolderItem {
        id: folder.id.clone(),
        name: folder.name().to_owned(),
        problem: match &folder.defaults {
            Defaults::None | Defaults::Loaded { .. } => None,
            Defaults::Broken(problem) => Some(problem.into()),
        },
    });
    for inner in &folder.folders {
        add(inner, tree);
    }
    tree.requests
        .extend(folder.requests.iter().map(|request| RequestItem {
            id: request.id.clone(),
            name: request.name().to_owned(),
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
) -> CmdResult<TreeState> {
    on_files(&requests, move |files, known| {
        let all = files.load();
        let changed = |ShownItem { id, version }: ShownItem| {
            let now = match all.request(&id).map(|entry| &entry.content) {
                Some(Ok(says)) if known.shown(&id, version) == Some(says) => return None,
                Some(Ok(_)) => FileNowItem::Another,
                Some(Err(problem)) => FileNowItem::Broken {
                    problem: problem.into(),
                },
                None => FileNowItem::Gone,
            };
            Some(ChangedItem { id, now })
        };
        let mut tree = TreeState {
            folders: Vec::new(),
            requests: Vec::new(),
            problems: all.problems.iter().map(FileProblemItem::from).collect(),
            changed: shown.into_iter().filter_map(changed).collect(),
        };
        for collection in &all.collections {
            add(collection, &mut tree);
        }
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

/// Whether the folder `folder` says that redirects are followed, and which file does; `null` when
/// none says it.
#[command]
pub async fn inherited_redirects(
    folder: String,
    requests: State<'_, Requests>,
) -> CmdResult<Option<InheritedRedirectsItem>> {
    let (_, given) = Requests::to_send(&requests, folder, None).await?;
    let said = given.follow_redirects().and_then(|follow| {
        Some(InheritedRedirectsItem {
            follow: follow.value,
            file: follow.origin.file()?.display().to_string(),
        })
    });
    Ok(said)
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
    files: &CollectionsFolder,
    known: &mut Known,
    ShownItem { id, version }: ShownItem,
    edited: EditedItem,
    over: bool,
) -> CmdResult<OpenedItem> {
    let was = files.read_request(&id)?;
    if !over && (was.is_none() || was.as_ref() != known.shown(&id, version)) {
        return Err(SaveError::Changed { file: id.into() }.into());
    }
    // What the tab cannot show, such as its name, is in no file once this one is gone.
    let last = || known.requests.get(&id).map(|read| &read.says);
    let under = was.as_ref().or_else(last);
    let now = Edited::from(edited).over(under);
    files.save_request(&id, was.as_ref(), &now)?;
    // As the file has it: a body with other line ends, for one.
    let now = files.read_request(&id)?.unwrap_or(now);
    Ok(known.opened(id, now))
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
    files: &CollectionsFolder,
    known: &mut Known,
    place: WhereItem,
    name: &str,
    edited: EditedItem,
    from: Option<&str>,
    mut named: Vec<String>,
) -> CmdResult<SavedNewItem> {
    let request = Edited::from(edited).over(None);
    let (folder, new) = match place {
        WhereItem::Folder { id } => (id, false),
        WhereItem::NewCollection { name } => (files.create_folder(None, &name)?, true),
    };
    let id = files
        .create_request(&folder, name, &request, from)
        .inspect_err(|_| {
            if new {
                // Made for it a moment ago: there is nothing else in it.
                let _ = files.delete(&TreeItem::Folder(folder.clone()));
            }
        })?;
    if let Some(from) = from {
        for file in &mut named {
            *file = body_file_from(file, from, &folder);
        }
    }
    let now = files.read_request(&id)?.unwrap_or(request);
    Ok(SavedNewItem {
        opened: known.opened(id, now),
        files: named,
    })
}

/// The headers and parameters of a tab whose credential would go to its file as text.
#[command]
pub async fn credentials_to_save(edited: EditedItem) -> CmdResult<Vec<String>> {
    let Edited { headers, query, .. } = edited.into();
    Ok(literal_credentials(headers.iter().chain(&query)))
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

/// Does what gives `item` another id, and goes on knowing the open requests by theirs. One whose
/// file said what its tab was given still does: what changed in it is ours. Says how the tabs
/// name their files `named` from then on, as the saved requests do.
fn relocated(
    files: &CollectionsFolder,
    known: &mut Known,
    item: &TreeItem,
    named: Vec<NamedFileItem>,
    act: impl FnOnce() -> Result<String, SaveError>,
) -> CmdResult<RelocatedItem> {
    let now = |id: &str| files.read_request(id).ok().flatten();
    let before: Vec<(String, Read, bool)> = std::mem::take(&mut known.requests)
        .into_iter()
        .map(|(id, read)| {
            let in_step = now(&id).as_ref() == Some(&read.says);
            (id, read, in_step)
        })
        .collect();
    let result = act();
    let to = result.as_deref().unwrap_or(item.id());
    for (id, mut read, in_step) in before {
        let id = item.id_after(&id, to);
        if in_step && let Some(says) = now(&id) {
            read.says = says;
        }
        known.requests.insert(id, read);
    }
    let id = result?;
    let files = named
        .into_iter()
        .map(|NamedFileItem { from, file }| item.body_file_after(&file, &from.into(), &id))
        .collect();
    Ok(RelocatedItem { id, files })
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
        relocated(files, known, &item, named, || files.rename(&item, &name))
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
        relocated(files, known, &item, named, || {
            files.move_to(&item, inside.as_deref())
        })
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
    on_files(&requests, move |files, _| Ok(files.delete(&item.into())?)).await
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
    Ok(Some(match inside {
        Some(id) => folder()?.name_of_body_file(&id, &path),
        None => path.display().to_string(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Person {
        dir: tempfile::TempDir,
        files: CollectionsFolder,
        known: Known,
    }

    impl Person {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let files = CollectionsFolder::new(dir.path(), FileOf::Person);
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
                "schema_version = 1\nname = \"r\"\nmethod = \"POST\"\nurl = \"http://a\"\n[body]\n{body}\n"
            );
            std::fs::write(person.dir.path().join("apis/c/d.toml"), text).unwrap();
            let was = person.files.read_request("c/d");
            let was = was.unwrap_or_else(|e| panic!("{body}: {e}")).unwrap();
            let now = Edited::from(EditedItem::from(Edited::of(&was))).over(Some(&was));
            assert!(now == was, "{body}");
            let new = Edited::from(EditedItem::from(Edited::of(&was))).over(None);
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
            follow_redirects: None,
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
        let moved = relocated(files, known, &item, open, || {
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
        let to = relocated(files, known, &folder, Vec::new(), || {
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
}
