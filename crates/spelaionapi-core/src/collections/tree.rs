//! The requests of a folder: its collections, their folders and what each file says.

use std::fs::DirEntry;
use std::io;
use std::path::{Component, Path, PathBuf};

use spelaion_files::atomic::NewFileMode;
use spelaion_files::{FileOf, is_hidden_char};

use super::guard::{is_link, link_to_all};
use super::model::{Body, Content, FolderDefaults, Request};
use super::reading::{
    RequestProblem, Whose, check_new_defaults, check_new_request, is_reserved, misplaced,
    parse_defaults, parse_request, with_lf,
};
use super::saving::{SaveError, save};
use crate::problem::FileProblem;

/// What a folder gives to everything below it.
const DEFAULTS_FILE: &str = "_folder.toml";
const EXTENSION: &str = ".toml";

/// Where a team folder (`.spelaion/`) or the personal one keeps its requests.
#[derive(Debug, Clone)]
pub struct CollectionsFolder {
    apis: PathBuf,
    of: FileOf,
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

fn last_part(id: &str) -> &str {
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
        let (folder, name) = id.rsplit_once('/').ok_or(SaveError::NotInCollection)?;
        let folder = self.folder_to_save_in(folder)?;
        if !is_read(name) {
            return Err(SaveError::BadName {
                name: name.to_owned(),
            });
        }
        let file = folder.join(format!("{name}{EXTENSION}"));
        self.check_file(&file, name)?;
        let whose = Whose { of: self.of, id };
        let now = with_lf_body(now.clone());
        check_new_request(&file, &now, whose).map_err(SaveError::Invalid)?;
        save(&file, was, &now, self.new_file(), |text| {
            parse_request(&file, text, whose)
        })
    }

    /// The same for the `_folder.toml` of the folder `id`, which is created if there is none.
    pub fn save_folder(
        &self,
        id: &str,
        was: Option<&FolderDefaults>,
        now: &FolderDefaults,
    ) -> Result<(), SaveError> {
        let file = self.folder_to_save_in(id)?.join(DEFAULTS_FILE);
        self.check_file(&file, DEFAULTS_FILE)?;
        check_new_defaults(&file, now).map_err(SaveError::Invalid)?;
        save(&file, was, now, self.new_file(), |text| {
            parse_defaults(&file, text)
        })
    }

    /// The path of the folder `id`, which may not be there yet. Never through a link: what is
    /// there is not read either.
    fn folder_to_save_in(&self, id: &str) -> Result<PathBuf, SaveError> {
        if let Some(file) = link_to_all(&self.apis, self.of) {
            return Err(SaveError::Link { file });
        }
        let mut path = self.apis.clone();
        for name in id.split('/') {
            path.push(name);
            if !is_read(name) || !(path.exists() || works_everywhere(name)) {
                return Err(SaveError::BadName {
                    name: name.to_owned(),
                });
            }
            if is_link(&path) {
                return Err(SaveError::Link { file: path });
            }
        }
        Ok(path)
    }

    /// Whether `file`, called `name` with no extension, can be written. A person may keep their
    /// own files elsewhere and link them; a team's link comes from whoever pushed it.
    fn check_file(&self, file: &Path, name: &str) -> Result<(), SaveError> {
        if is_reserved(&format!("{name}{EXTENSION}")) {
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

    fn new_file(&self) -> NewFileMode {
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
fn is_read(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    let one = matches!(parts.next(), Some(Component::Normal(part)) if part == name);
    one && parts.next().is_none() && !name.starts_with(['.', '_']) && !name.contains(['/', '\\'])
}

/// Whether Windows, macOS and Linux can all have a file or a folder of this name.
fn works_everywhere(name: &str) -> bool {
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
                Kind::Defaults => folder.defaults = defaults(found.path),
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
        parse_request(file, &read(file)?, Whose { of: self.of, id })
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
        let is_folder = path.is_dir();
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

fn defaults(file: PathBuf) -> Defaults {
    match read(&file).and_then(|text| parse_defaults(&file, &text)) {
        Ok(says) => Defaults::Loaded { file, says },
        Err(problem) => Defaults::Broken(problem),
    }
}

fn read(file: &Path) -> Result<String, FileProblem> {
    std::fs::read_to_string(file).map_err(|error| FileProblem::unreadable(file, &error))
}

fn sort_folders(folders: &mut [Folder]) {
    folders.sort_by_cached_key(|folder| order(folder.name(), &folder.id));
}

/// By what people see, whatever its case; two of the same name, always in the same order.
fn order(name: &str, id: &str) -> (String, String) {
    (name.to_lowercase(), id.to_owned())
}
