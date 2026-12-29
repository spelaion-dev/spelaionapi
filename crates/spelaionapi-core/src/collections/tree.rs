//! The requests of a folder: its collections, their folders and what each file says.

use std::fs::DirEntry;
use std::fs::File;
use std::io;
use std::path::{Component, Path, PathBuf};

use spelaion_files::atomic::NewFileMode;
use spelaion_files::{FileOf, is_hidden_char};

use super::guard::{Beside, BodyFileProblem, is_folder, is_link, link_to_all, open_body_file};
use super::inherit::{Inherited, ResolveError};
use super::model::{Body, Content, FolderDefaults, Request};
use super::reading::{
    RequestProblem, Whose, check_new_defaults, check_new_request, is_reserved, misplaced,
    parse_defaults, parse_request, with_lf,
};
use super::saving::{SaveError, save};
use crate::problem::FileProblem;
use crate::trust::TrustedFolders;

/// What a folder gives to everything below it.
pub(crate) const DEFAULTS_FILE: &str = "_folder.toml";
pub(super) const EXTENSION: &str = ".toml";

/// Where a team folder (`.spelaion/`) or the personal one keeps its requests.
#[derive(Debug, Clone)]
pub struct CollectionsFolder {
    apis: PathBuf,
    of: FileOf,
    /// Of a team's: where what the person changes in it goes on being trusted.
    trusted: Option<TrustedFolders>,
}

/// Every request of a folder, as its files were when they were read. In alphabetical order.
#[derive(Debug, Clone, Default)]
pub struct Collections {
    pub collections: Vec<Folder>,
    /// What is of no request and of no folder: one that could not be read, a file outside any
    /// collection…
    pub problems: Vec<FileProblem>,
}

/// A collection, or a folder in one.
#[derive(Debug, Clone)]
pub struct Folder {
    /// `shop/orders`: its path in `apis`, with `/`.
    pub id: String,
    pub path: PathBuf,
    pub defaults: Defaults,
    pub folders: Vec<Folder>,
    pub requests: Vec<RequestEntry>,
}

/// What a folder's `_folder.toml` says.
#[derive(Debug, Clone)]
pub enum Defaults {
    /// There is none.
    None,
    Loaded {
        file: PathBuf,
        says: FolderDefaults,
    },
    /// It does not load: nothing below it is sent.
    Broken(FileProblem),
}

#[derive(Debug, Clone)]
pub struct RequestEntry {
    /// `shop/orders/search`: its file's path in `apis`, with `/` and no extension. A request
    /// that moves is another one.
    pub id: String,
    pub file: PathBuf,
    /// A file that does not load is still here, with why.
    pub content: Result<Request, FileProblem>,
}

impl Defaults {
    fn says(self) -> Option<FolderDefaults> {
        match self {
            Self::Loaded { says, .. } => Some(says),
            Self::None | Self::Broken(_) => None,
        }
    }
}

impl Folder {
    /// What people see: its `name`, or its folder's.
    pub fn name(&self) -> &str {
        let name = match &self.defaults {
            Defaults::Loaded { says, .. } => says.name.as_deref(),
            Defaults::None | Defaults::Broken(_) => None,
        };
        name.unwrap_or(last_part(&self.id))
    }
}

impl RequestEntry {
    /// What people see: its `name`, or its file's.
    pub fn name(&self) -> &str {
        let name = self.content.as_ref().ok().and_then(|r| r.name.as_deref());
        name.unwrap_or(last_part(&self.id))
    }
}

/// The file of a request called `own`.
pub(super) fn file_of(own: &str) -> String {
    format!("{own}{EXTENSION}")
}

pub(super) fn last_part(id: &str) -> &str {
    id.rsplit('/').next().unwrap_or(id)
}

impl Collections {
    /// The request `id`, and the folders it is in, from the outside in.
    pub(super) fn find(&self, id: &str) -> Option<(Vec<&Folder>, &RequestEntry)> {
        let mut inside = Vec::new();
        let mut folders = &self.collections;
        loop {
            let folder = folders.iter().find(|folder| {
                id.strip_prefix(folder.id.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
            })?;
            inside.push(folder);
            if let Some(request) = folder.requests.iter().find(|request| request.id == id) {
                return Some((inside, request));
            }
            folders = &folder.folders;
        }
    }

    pub fn request(&self, id: &str) -> Option<&RequestEntry> {
        self.find(id).map(|(_, request)| request)
    }
}

impl CollectionsFolder {
    /// Of `folder`, a `.spelaion/` or the personal folder. `of` says which: a team's request
    /// can name no file outside its collection.
    pub fn new(folder: &Path, of: FileOf) -> Self {
        Self {
            apis: folder.join("apis"),
            of,
            trusted: None,
        }
    }

    /// Of a team's `folder`, for the person whose own is `personal`: what they change here in what
    /// they trust goes on being trusted, as they left it.
    pub fn team(folder: &Path, personal: &Path) -> Self {
        Self {
            trusted: Some(TrustedFolders::new(personal)),
            ..Self::new(folder, FileOf::Team)
        }
    }

    /// Tells what is trusted of a change that was made.
    pub(super) fn tell(&self, change: impl FnOnce(&TrustedFolders, &Path)) {
        if let (Some(trusted), Some(folder)) = (&self.trusted, self.apis.parent()) {
            change(trusted, folder);
        }
    }

    /// Reads every request. With no `apis` there are none.
    pub fn load(&self) -> Collections {
        if let Some(link) = link_to_all(&self.apis, self.of) {
            return Collections {
                collections: Vec::new(),
                problems: vec![misplaced(&link, RequestProblem::LinkedFolder)],
            };
        }
        let mut reader = Reader {
            of: self.of,
            problems: Vec::new(),
        };
        let mut collections = Vec::new();
        for found in reader.entries(&self.apis) {
            match found.kind {
                Kind::Folder => collections.push(reader.folder(found.name, found.path)),
                Kind::Defaults | Kind::Request => {
                    let problem = misplaced(&found.path, RequestProblem::NotInCollection);
                    reader.problems.push(problem);
                }
            }
        }
        sort_folders(&mut collections);
        Collections {
            collections,
            problems: reader.problems,
        }
    }

    /// Makes the request `id` say `now`, if its file still says `was`, which is what was read;
    /// `None` for a new one.
    pub fn save_request(
        &self,
        id: &str,
        was: Option<&Request>,
        now: &Request,
    ) -> Result<(), SaveError> {
        self.save_request_shown(id, was, was, now)
    }

    /// The same for what was written over `shown`, which may not be what the file says: `None`
    /// when that is not known. It is only trusted when `shown` was too: what the person did not
    /// write is from there.
    pub fn save_request_shown(
        &self,
        id: &str,
        was: Option<&Request>,
        shown: Option<&Request>,
        now: &Request,
    ) -> Result<(), SaveError> {
        let file = self.request_file(id)?;
        self.could_save(id, now)?;
        let now = with_lf_body(now.clone());
        save(&file, was, &now, self.new_file(), |text| {
            parse_request(&file, text, Whose { of: self.of, id })
        })?;
        // Where there was none, only who made it knows that all of it is the person's.
        if let (Some(was), Some(shown)) = (was, shown) {
            self.tell(|trusted, folder| trusted.wrote_over(folder, id, [was, shown], &now));
        }
        Ok(())
    }

    /// Whether the request `id` could say `now`.
    pub(super) fn could_save(&self, id: &str, now: &Request) -> Result<(), SaveError> {
        let file = self.request_file(id)?;
        check_new_request(&file, now, Whose { of: self.of, id }).map_err(SaveError::Invalid)
    }

    /// What the file of the request `id` says now; `None` when there is none.
    pub fn read_request(&self, id: &str) -> Result<Option<Request>, SaveError> {
        let file = self.request_file(id)?;
        let whose = Whose { of: self.of, id };
        let text = read_if_there(&file).map_err(SaveError::DoesNotLoad)?;
        text.map(|text| parse_request(&file, &text, whose))
            .transpose()
            .map_err(SaveError::DoesNotLoad)
    }

    /// The same for the `_folder.toml` of the folder `id`.
    pub(crate) fn read_folder(&self, id: &str) -> Result<Option<FolderDefaults>, SaveError> {
        let file = self.folder_to_save_in(Some(id))?.join(DEFAULTS_FILE);
        self.check_file(&file, DEFAULTS_FILE)?;
        let text = read_if_there(&file).map_err(SaveError::DoesNotLoad)?;
        text.map(|text| parse_defaults(&file, &text))
            .transpose()
            .map_err(SaveError::DoesNotLoad)
    }

    pub(crate) fn beside(&self, folder: &str) -> Beside {
        Beside {
            apis: self.apis.clone(),
            folder: folder.to_owned(),
            of: self.of,
            vetted: None,
        }
    }

    /// How a request in the folder `id` names the body file that is in `path`: from that folder
    /// when it is in its collection, and by its whole path when it is not.
    pub fn name_of_body_file(&self, id: &str, path: &Path) -> String {
        self.beside(id).name(path)
    }

    /// The file `file`, which the body of a request in the folder `id` names with no variables,
    /// or why it would not be sent. Its path is as it is named.
    pub(crate) fn body_file(
        &self,
        id: &str,
        file: &str,
    ) -> Result<(PathBuf, File), BodyFileProblem> {
        let beside = self.beside(id);
        let (_, opened) = open_body_file(file, Some(&beside))?;
        Ok((beside.at(file), opened))
    }

    /// What the folders give to whatever is in the folder `id`, as their files are now.
    pub fn given_in(&self, id: &str) -> Result<Inherited, ResolveError> {
        let mut given = Inherited::in_folder(self.beside(id));
        let ends = id.match_indices('/').map(|(at, _)| at);
        for end in ends.chain([id.len()]) {
            let folder = self
                .folder_to_save_in(Some(&id[..end]))
                .map_err(|_| ResolveError::NoFolder { id: id.to_owned() })?;
            let file = folder.join(DEFAULTS_FILE);
            // A team's link says that something is there, and is refused with nothing asked of
            // where it goes.
            let is_there = (self.of == FileOf::Team && is_link(&file)) || file.is_file();
            let said = if is_there {
                defaults(file, self.of)
            } else {
                Defaults::None
            };
            given.by(&said)?;
            given.levels.push((id[..end].to_owned(), said.says()));
        }
        Ok(given)
    }

    /// Where the request `id` is, or would be.
    pub(super) fn request_file(&self, id: &str) -> Result<PathBuf, SaveError> {
        let (folder, name) = id.rsplit_once('/').ok_or(SaveError::NotInCollection)?;
        let folder = self.folder_to_save_in(Some(folder))?;
        if !is_read(name) {
            return Err(SaveError::BadName {
                name: name.to_owned(),
            });
        }
        let file = folder.join(file_of(name));
        self.check_file(&file, name)?;
        Ok(file)
    }

    /// The same for the `_folder.toml` of the folder `id`, which is created if there is none.
    pub fn save_folder(
        &self,
        id: &str,
        was: Option<&FolderDefaults>,
        now: &FolderDefaults,
    ) -> Result<(), SaveError> {
        let file = self.folder_to_save_in(Some(id))?.join(DEFAULTS_FILE);
        self.check_file(&file, DEFAULTS_FILE)?;
        check_new_defaults(&file, now).map_err(SaveError::Invalid)?;
        save(&file, was, now, self.new_file(), |text| {
            parse_defaults(&file, text)
        })?;
        self.tell(|trusted, folder| trusted.wrote_folder(folder, id, was, now));
        Ok(())
    }

    /// The path of the folder `id`, which may not be there yet; with `None`, where the
    /// collections are. Never through a link: what is there is not read either.
    pub(crate) fn folder_to_save_in(&self, id: Option<&str>) -> Result<PathBuf, SaveError> {
        if let Some(file) = link_to_all(&self.apis, self.of) {
            return Err(SaveError::Link { file });
        }
        let mut path = self.apis.clone();
        for name in id.into_iter().flat_map(|id| id.split('/')) {
            path.push(name);
            // First: whether it is there would be asked to where it goes.
            if is_read(name) && is_link(&path) {
                return Err(SaveError::Link { file: path });
            }
            if !is_read(name) || !(path.exists() || works_everywhere(name)) {
                return Err(SaveError::BadName {
                    name: name.to_owned(),
                });
            }
        }
        Ok(path)
    }

    /// Whether `file`, called `name` with no extension, can be written. A person may keep their
    /// own files elsewhere and link them; a team's link comes from whoever pushed it.
    fn check_file(&self, file: &Path, name: &str) -> Result<(), SaveError> {
        if is_reserved(&file_of(name)) {
            let problem = misplaced(file, RequestProblem::ReservedFile);
            return Err(SaveError::Invalid(problem));
        }
        if self.of == FileOf::Team && is_link(file) {
            return Err(SaveError::Link {
                file: file.to_path_buf(),
            });
        }
        if file.exists() || works_everywhere(name) {
            return Ok(());
        }
        Err(SaveError::BadName {
            name: name.to_owned(),
        })
    }

    pub(super) fn new_file(&self) -> NewFileMode {
        match self.of {
            FileOf::Person => NewFileMode::OwnerOnly,
            FileOf::Team => NewFileMode::Default,
        }
    }
}

/// A body is sent with LF line ends, and written so.
fn with_lf_body(mut request: Request) -> Request {
    match &mut request.body {
        Some(
            Body::Json(Content::Text { text, .. })
            | Body::Xml(Content::Text { text, .. })
            | Body::Text(Content::Text { text, .. }),
        ) => *text = with_lf(text),
        Some(
            Body::Json(Content::File { .. })
            | Body::Xml(Content::File { .. })
            | Body::Text(Content::File { .. })
            | Body::Form { .. }
            | Body::Multipart { .. }
            | Body::File { .. },
        )
        | None => {}
    }
    request
}

/// Whether what has this name is read, and it is one name: no path, and nothing another system
/// or program hides (`.git`, macOS's `._search.toml`).
pub(crate) fn is_read(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    let one = matches!(parts.next(), Some(Component::Normal(part)) if part == name);
    one && parts.next().is_none() && !name.starts_with(['.', '_']) && !name.contains(['/', '\\'])
}

/// Whether Windows, macOS and Linux can all have a file or a folder of this name.
pub(crate) fn works_everywhere(name: &str) -> bool {
    const LONGEST: usize = 200;
    let device = name.split('.').next().unwrap_or(name).trim_end();
    let device = device.to_ascii_uppercase();
    let numbered = |port: &str| {
        device
            .strip_prefix(port)
            .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
    };
    let is_device = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || numbered("COM")
        || numbered("LPT");
    !name.is_empty()
        && name.len() <= LONGEST
        && !name.ends_with(['.', ' '])
        && !name.starts_with(' ')
        && !name
            .chars()
            .any(|c| is_hidden_char(c) || r#"<>:"/\|?*"#.contains(c))
        && !is_device
}

/// What there is in a folder that is read.
struct Found {
    name: String,
    path: PathBuf,
    kind: Kind,
}

enum Kind {
    Folder,
    Defaults,
    Request,
}

struct Reader {
    of: FileOf,
    problems: Vec<FileProblem>,
}

impl Reader {
    fn folder(&mut self, id: String, path: PathBuf) -> Folder {
        let mut folder = Folder {
            defaults: Defaults::None,
            folders: Vec::new(),
            requests: Vec::new(),
            id,
            path,
        };
        for found in self.entries(&folder.path) {
            let id = format!("{}/{}", folder.id, found.name);
            match found.kind {
                Kind::Folder => folder.folders.push(self.folder(id, found.path)),
                Kind::Defaults => folder.defaults = defaults(found.path, self.of),
                Kind::Request => {
                    let id = id.strip_suffix(EXTENSION).unwrap_or(&id).to_owned();
                    folder.requests.push(RequestEntry {
                        content: self.request(&id, &found.name, &found.path),
                        id,
                        file: found.path,
                    });
                }
            }
        }
        sort_folders(&mut folder.folders);
        folder
            .requests
            .sort_by_cached_key(|request| order(request.name(), &request.id));
        folder
    }

    fn request(&self, id: &str, name: &str, file: &Path) -> Result<Request, FileProblem> {
        if is_reserved(name) {
            return Err(misplaced(file, RequestProblem::ReservedFile));
        }
        parse_request(file, &read(file, self.of)?, Whose { of: self.of, id })
    }

    /// What is read of `folder`, by name.
    fn entries(&mut self, folder: &Path) -> Vec<Found> {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            // With no `apis` there are no requests, and a folder may go while it is read.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => {
                self.problems.push(FileProblem::unreadable(folder, &error));
                return Vec::new();
            }
        };
        let mut found = Vec::new();
        for entry in entries {
            match entry.and_then(|entry| self.entry(&entry)) {
                Ok(entry) => found.extend(entry),
                Err(error) => self.problems.push(FileProblem::unreadable(folder, &error)),
            }
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        found
    }

    fn entry(&mut self, entry: &DirEntry) -> io::Result<Option<Found>> {
        let path = entry.path();
        let kind = entry.file_type()?;
        let is_folder = is_folder(&path);
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            // Another program's, unless it is where a request would be.
            if is_folder || entry.file_name().to_string_lossy().ends_with(EXTENSION) {
                let problem = misplaced(&path, RequestProblem::NameNotText);
                self.problems.push(problem);
            }
            return Ok(None);
        };
        let kind = if name == DEFAULTS_FILE && !is_folder {
            Kind::Defaults
        } else if name.starts_with(['.', '_']) {
            return Ok(None);
        } else if is_folder && kind.is_symlink() {
            // It may lead anywhere, back to here too.
            let problem = misplaced(&path, RequestProblem::LinkedFolder);
            self.problems.push(problem);
            return Ok(None);
        } else if is_folder {
            Kind::Folder
        } else if name.ends_with(EXTENSION) {
            Kind::Request
        } else {
            return Ok(None);
        };
        Ok(Some(Found { name, path, kind }))
    }
}

fn defaults(file: PathBuf, of: FileOf) -> Defaults {
    match read(&file, of).and_then(|text| parse_defaults(&file, &text)) {
        Ok(says) => Defaults::Loaded { file, says },
        Err(problem) => Defaults::Broken(problem),
    }
}

/// A team's file that is a link is not read: a pull can bring one to anything of the person's.
fn read(file: &Path, of: FileOf) -> Result<String, FileProblem> {
    if of == FileOf::Team && is_link(file) {
        return Err(misplaced(file, RequestProblem::LinkedFolder));
    }
    std::fs::read_to_string(file).map_err(|error| FileProblem::unreadable(file, &error))
}

/// The same; `None` when there is no file.
fn read_if_there(file: &Path) -> Result<Option<String>, FileProblem> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(FileProblem::unreadable(file, &error)),
    }
}

fn sort_folders(folders: &mut [Folder]) {
    folders.sort_by_cached_key(|folder| order(folder.name(), &folder.id));
}

/// By what people see, whatever its case; two of the same name, always in the same order.
fn order(name: &str, id: &str) -> (String, String) {
    (name.to_lowercase(), id.to_owned())
}
