//! The folders whose requests and environments the app has: the person's own, and the teams' that
//! they opened. Which ones are open is kept in `api/open-folders.toml` of the personal folder;
//! opening one trusts nothing of it (`trust`).
//!
//! Something of a team is told by an id that starts with its folder: `/<key>/shop/orders` is
//! `shop/orders` there. One of the person's own never starts with `/`. Here is the only place that
//! takes one apart, so that nothing is ever looked for in another folder.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spelaion_files::atomic::{self, NewFileMode};
use spelaion_files::keychain::Keychain;
use spelaion_files::keychain_names::FolderRoot;
use spelaion_files::secret_reading::SecretSources;
use spelaion_files::{FileOf, Secret};

use crate::collections::{
    Beside, BodyFileProblem, Collections, CollectionsFolder, Inherited, InvalidRequest, Request,
    RequestEntry, RequestProblem, ResolveError, SaveError, TreeItem, body_file_from, body_files,
    inside, is_link, link_on_the_way, open_body_file, real_path,
};
use crate::environments::{
    ChangeError, Column, Environment, Environments, EnvironmentsFolder, NewSecrets,
    OpenEnvironment, OpenError, Renamed, SecretsInCopy, SecretsToCopy, UntilItFails,
};
use crate::problem::{FileProblem, ProblemReason};
use crate::trust::{TrustedFolders, body_item};

mod profiles;

pub use profiles::ProfileUsers;

/// In the personal folder.
const FILE: &str = "api/open-folders.toml";
const VERSION: u32 = 1;
/// What a repository keeps its team's files in.
const TEAM_DIR: &str = ".spelaion";

/// The id of something of any of the open folders: which one, and its id there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    /// `None`: the person's own.
    pub folder: Option<String>,
    pub id: String,
}

impl Placed {
    pub fn read(id: &str) -> Self {
        let Some(rest) = id.strip_prefix('/') else {
            return Self {
                folder: None,
                id: id.to_owned(),
            };
        };
        let (folder, id) = rest.split_once('/').unwrap_or((rest, ""));
        Self {
            folder: Some(folder.to_owned()),
            id: id.to_owned(),
        }
    }

    /// `id` in the same folder.
    fn beside(&self, id: String) -> String {
        let folder = self.folder.clone();
        Self { folder, id }.to_string()
    }

    /// The same for what came of moving something in it.
    fn of_moved(&self, moved: Result<String, SaveError>) -> Result<String, SaveError> {
        match moved {
            Ok(id) => Ok(self.beside(id)),
            Err(SaveError::MovedOnly { id, problem }) => Err(SaveError::MovedOnly {
                id: self.beside(id),
                problem,
            }),
            Err(error) => Err(error),
        }
    }
}

impl fmt::Display for Placed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.folder, self.id.as_str()) {
            (None, id) => f.write_str(id),
            (Some(folder), "") => write!(f, "/{folder}"),
            (Some(folder), id) => write!(f, "/{folder}/{id}"),
        }
    }
}

/// What tells the team's folder that is in `root` from any other, each time that it is opened.
fn key_of(root: &str) -> String {
    let digest = Sha256::digest(root.as_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// The id that `id`, of the team's folder `folder`, has among all.
pub(crate) fn id_in_team(folder: &Path, id: &str) -> String {
    Placed {
        folder: Some(key_of(&folder.to_string_lossy())),
        id: id.to_owned(),
    }
    .to_string()
}

/// The team's folder of the repository in `path`, or the `.spelaion/` that `path` is.
pub(crate) fn team_folder_in(path: &Path) -> PathBuf {
    if path.file_name().is_some_and(|name| name == TEAM_DIR) {
        path.to_path_buf()
    } else {
        path.join(TEAM_DIR)
    }
}

/// The name of the repository of the team's folder `folder`.
pub(crate) fn name_of_team(folder: &Path) -> String {
    let repository = folder.parent().unwrap_or(folder);
    let name = repository.file_name().unwrap_or(repository.as_os_str());
    name.to_string_lossy().into_owned()
}

/// A team's folder that is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamFolder {
    root: PathBuf,
    key: String,
}

impl TeamFolder {
    fn new(root: &str) -> Self {
        Self {
            root: PathBuf::from(root),
            key: key_of(root),
        }
    }

    /// Its `.spelaion/`.
    pub fn path(&self) -> &Path {
        &self.root
    }

    /// What people see: its repository's.
    pub fn name(&self) -> String {
        name_of_team(&self.root)
    }

    /// Its own id.
    pub fn id(&self) -> String {
        self.id_of("")
    }

    /// The id among all of what is `id` in it.
    pub fn id_of(&self, id: &str) -> String {
        Placed {
            folder: Some(self.key.clone()),
            id: id.to_owned(),
        }
        .to_string()
    }

    /// Why nothing of it can be read, when it cannot.
    pub fn problem(&self) -> Option<FileProblem> {
        // There was none when it was opened, and a pull can put one there.
        if let Some(link) = link_on_the_way(&self.root) {
            let reason = ProblemReason::Request(InvalidRequest {
                field: String::new(),
                problem: RequestProblem::LinkedFolder,
            });
            return Some(FileProblem::new(&link, reason));
        }
        std::fs::read_dir(&self.root)
            .err()
            .map(|error| FileProblem::unreadable(&self.root, &error))
    }
}

/// Why a team's folder was not opened or closed.
#[derive(Debug, thiserror::Error)]
pub enum FoldersError {
    #[error("{} has no `.spelaion` folder", folder.display())]
    NoTeamFolder { folder: PathBuf },
    /// What is behind it is not of the repository: a pull can bring it as a link to anywhere.
    #[error("{} is a link", folder.display())]
    Link { folder: PathBuf },
    /// The file of the ones that are open does not load. It is not written over.
    #[error("{0}")]
    DoesNotLoad(FileProblem),
    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    schema_version: u32,
    /// Each one's `.spelaion/`, where it really is.
    #[serde(default)]
    folders: Vec<String>,
}

/// All the folders of the person whose own is `personal`.
#[derive(Debug, Clone)]
pub struct Folders {
    personal: PathBuf,
}

/// What each of the open folders has.
#[derive(Debug, Clone)]
pub struct All<T> {
    pub own: T,
    /// In alphabetical order.
    pub teams: Vec<(TeamFolder, T)>,
    /// Which ones are open is not known.
    pub problem: Option<FileProblem>,
}

impl All<Collections> {
    /// The request `id`, of any of them.
    pub fn request(&self, id: &str) -> Option<&RequestEntry> {
        let placed = Placed::read(id);
        let all = match placed.folder {
            None => &self.own,
            Some(key) => &self.teams.iter().find(|(team, _)| team.key == key)?.1,
        };
        all.request(&placed.id)
    }

    /// Whether the folder that `id` is in is open.
    pub fn is_open(&self, id: &str) -> bool {
        let key = Placed::read(id).folder;
        key.is_none_or(|key| self.teams.iter().any(|(team, _)| team.key == key))
    }
}

impl Folders {
    pub fn new(personal: &Path) -> Self {
        Self {
            personal: personal.to_path_buf(),
        }
    }

    fn kept(&self) -> Result<Kept, FileProblem> {
        let file = self.personal.join(FILE);
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Kept::default()),
            Err(error) => return Err(FileProblem::unreadable(&file, &error)),
        };
        let kept: Kept =
            toml::from_str(&text).map_err(|error| FileProblem::from_toml(&file, &text, &error))?;
        if kept.schema_version == VERSION {
            return Ok(kept);
        }
        let found = i64::from(kept.schema_version);
        let reason = if kept.schema_version > VERSION {
            ProblemReason::NewerVersion {
                found,
                reads: VERSION,
            }
        } else {
            ProblemReason::WrongSchemaVersion {
                expected: VERSION,
                found,
            }
        };
        Err(FileProblem::new(&file, reason))
    }

    fn change(&self, work: impl FnOnce(&mut Vec<String>)) -> Result<(), FoldersError> {
        let file = self.personal.join(FILE);
        let lock = || {
            std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
            let lock = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(file.with_extension("lock"))?;
            lock.lock()?;
            Ok(lock)
        };
        // Until this ends, or the program does: of two at once, one would undo the other.
        let _lock = lock().map_err(|source| FoldersError::Io {
            file: file.clone(),
            source,
        })?;
        let mut kept = self.kept().map_err(FoldersError::DoesNotLoad)?;
        work(&mut kept.folders);
        kept.schema_version = VERSION;
        let write = || {
            let text = toml::to_string(&kept).map_err(io::Error::other)?;
            atomic::replace(&file, text.as_bytes(), NewFileMode::OwnerOnly)
        };
        write().map_err(|source| FoldersError::Io {
            file: file.clone(),
            source,
        })
    }

    /// The teams' folders that are open, in alphabetical order.
    pub fn teams(&self) -> Result<Vec<TeamFolder>, FileProblem> {
        let kept = self.kept()?.folders;
        let mut teams: Vec<TeamFolder> = kept.iter().map(|root| TeamFolder::new(root)).collect();
        teams.sort_by_cached_key(|team| (team.name().to_lowercase(), team.root.clone()));
        Ok(teams)
    }

    /// Opens the team's folder of the repository in `path`, or the `.spelaion/` that `path` is.
    /// Nothing of it is trusted for that.
    pub fn open(&self, path: &Path) -> Result<TeamFolder, FoldersError> {
        let folder = team_folder_in(path);
        if is_link(&folder) {
            return Err(FoldersError::Link { folder });
        }
        if !folder.is_dir() {
            return Err(FoldersError::NoTeamFolder {
                folder: path.to_path_buf(),
            });
        }
        let root = FolderRoot::of(&folder).map_err(|source| FoldersError::Io {
            file: folder.clone(),
            source,
        })?;
        let root = root.as_str().to_owned();
        let team = TeamFolder::new(&root);
        self.change(|folders| {
            if !folders.contains(&root) {
                folders.push(root);
            }
        })?;
        Ok(team)
    }

    /// Closes the folder that `id` is of. Its files stay as they are, and so does what is trusted
    /// of it.
    pub fn close(&self, id: &str) -> Result<(), FoldersError> {
        let Some(key) = Placed::read(id).folder else {
            return Ok(());
        };
        self.change(|folders| folders.retain(|root| key_of(root) != key))
    }

    /// The team's folder that `id` is of, when it is open.
    pub fn team(&self, id: &str) -> Option<TeamFolder> {
        let key = Placed::read(id).folder?;
        self.teams().ok()?.into_iter().find(|team| team.key == key)
    }

    fn all<T>(&self, own: T, of: impl Fn(&TeamFolder) -> T) -> All<T> {
        let (teams, problem) = match self.teams() {
            Ok(teams) => (teams, None),
            Err(problem) => (Vec::new(), Some(problem)),
        };
        let teams = teams.into_iter().map(|team| {
            let has = of(&team);
            (team, has)
        });
        All {
            own,
            teams: teams.collect(),
            problem,
        }
    }
}

/// The files that a request takes with it from a team's folder to one of the person's.
struct Brought<'a> {
    team: &'a TeamFolder,
    /// Where the request was.
    theirs: Beside,
    trusted: TrustedFolders,
    to: PathBuf,
    /// How each one is named now, by how it was.
    names: BTreeMap<String, String>,
    copies: Vec<PathBuf>,
}

impl Brought<'_> {
    /// Whether `file` is one of the team's folder. One with a variable is known when it is sent:
    /// it is looked for beside the request, and no more in the team's folder.
    fn is_theirs(&self, file: &str) -> bool {
        if file.trim().is_empty() || file.contains("{{") {
            return false;
        }
        // The person may have chosen one of theirs, by its whole path.
        !Path::new(file).is_absolute() || self.item_of_whole(Path::new(file)).is_some()
    }

    /// The item of the team's that the whole path `file` is, also when it is not there.
    fn item_of_whole(&self, file: &Path) -> Option<String> {
        let real = |path: &Path| real_path(path, &self.team.root);
        let real = real(file).or_else(|error| {
            let (Some(folder), Some(own)) = (file.parent(), file.file_name()) else {
                return Err(error);
            };
            Ok(real(folder)?.map(|folder| folder.join(own)))
        });
        // One of another machine is not of the team's, and is not looked for.
        let real = real.unwrap_or_else(|_| Some(file.to_path_buf()))?;
        let item = inside(&real, &self.team.root)?;
        let parts = item.iter().map(|part| part.to_string_lossy());
        Some(parts.collect::<Vec<_>>().join("/"))
    }

    /// Whether the whole path `file` goes through the team's folder: when it is not of it, a link
    /// that is there leads out.
    fn goes_through_theirs(&self, file: &str) -> bool {
        let is_in_it = |path: &Path| {
            let real = real_path(path, &self.team.root);
            matches!(real, Ok(Some(real)) if inside(&real, &self.team.root).is_some())
        };
        !file.contains("{{") && Path::new(file).ancestors().any(is_in_it)
    }

    /// Copies `file` beside the new request, as it is trusted, and gives its name there.
    fn bring(&mut self, file: &str) -> Result<String, SaveError> {
        if !self.is_theirs(file) {
            // Kept as it is, the person's own request would go where the link does.
            if self.goes_through_theirs(file) {
                return Err(SaveError::BodyFile {
                    file: file.to_owned(),
                    problem: BodyFileProblem::Outside,
                });
            }
            return Ok(file.to_owned());
        }
        if let Some(name) = self.names.get(file) {
            return Ok(name.clone());
        }
        let not_read = |problem| SaveError::BodyFile {
            file: file.to_owned(),
            problem,
        };
        let (item, beside) = match self.item_of_whole(Path::new(file)) {
            Some(item) if Path::new(file).is_absolute() => (item, None),
            Some(_) | None => (body_item(&self.theirs, file), Some(&self.theirs)),
        };
        let (_, mut opened) = open_body_file(file, beside).map_err(not_read)?;
        let own = file.rsplit(['/', '\\']).next().unwrap_or(file);
        let (name, path, mut copy) = new_beside(&self.to, own)?;
        self.copies.push(path);
        let is_trusted = self
            .trusted
            .copy_as_trusted(&self.team.root, &item, &mut opened, &mut copy)
            .map_err(|error| not_read(BodyFileProblem::from(&error)))?;
        if !is_trusted {
            return Err(SaveError::BodyFileNotTrusted {
                file: file.to_owned(),
            });
        }
        self.names.insert(file.to_owned(), name.clone());
        Ok(name)
    }
}

/// A new file in `folder`, called `name` or, when there is one, `name-2`… before its extension.
fn new_beside(folder: &Path, name: &str) -> Result<(String, PathBuf, File), SaveError> {
    // A `.toml` there is a request, or what its folder gives.
    let name = match Path::new(&name.to_lowercase()).extension() {
        Some(extension) if extension == "toml" => format!("{name}.txt"),
        Some(_) | None => name.to_owned(),
    };
    let (start, end) = match name.rfind('.').filter(|at| *at > 0) {
        Some(at) => name.split_at(at),
        None => (name.as_str(), ""),
    };
    let mut n = 1;
    loop {
        let own = match n {
            1 => name.clone(),
            n => format!("{start}-{n}{end}"),
        };
        n += 1;
        let path = folder.join(&own);
        if std::fs::symlink_metadata(&path).is_ok() {
            continue;
        }
        let mut new = File::options();
        new.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
        return match new.open(&path) {
            Ok(file) => Ok((own, path, file)),
            // Somebody else made it a moment ago.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(source) => Err(SaveError::Io { file: path, source }),
        };
    }
}

/// The requests of all the open folders, by their ids among all.
impl Folders {
    fn own_requests(&self) -> CollectionsFolder {
        CollectionsFolder::new(&self.personal, FileOf::Person)
    }

    fn requests_of(&self, team: &TeamFolder) -> CollectionsFolder {
        CollectionsFolder::team(&team.root, &self.personal)
    }

    /// The folder that `placed` is in. One that is not open has nothing that can be read.
    fn requests(&self, placed: &Placed) -> Result<CollectionsFolder, SaveError> {
        let Some(key) = &placed.folder else {
            return Ok(self.own_requests());
        };
        let teams = self.teams().map_err(SaveError::DoesNotLoad)?;
        let team = teams.iter().find(|team| team.key == *key);
        Ok(self.requests_of(team.ok_or(SaveError::NotOpen)?))
    }

    fn at(&self, id: &str) -> Result<(CollectionsFolder, Placed), SaveError> {
        let placed = Placed::read(id);
        Ok((self.requests(&placed)?, placed))
    }

    fn item(&self, item: &TreeItem) -> Result<(CollectionsFolder, Placed, TreeItem), SaveError> {
        let (requests, placed) = self.at(item.id())?;
        // A whole folder of a team is no item of its tree.
        if placed.id.is_empty() {
            return Err(SaveError::NotInCollection);
        }
        let own = match item {
            TreeItem::Request(_) => TreeItem::Request(placed.id.clone()),
            TreeItem::Folder(_) => TreeItem::Folder(placed.id.clone()),
        };
        Ok((requests, placed, own))
    }

    pub fn load_requests(&self) -> All<Collections> {
        self.all(self.own_requests().load(), |team| {
            self.requests_of(team).load()
        })
    }

    pub fn read_request(&self, id: &str) -> Result<Option<Request>, SaveError> {
        let (requests, placed) = self.at(id)?;
        requests.read_request(&placed.id)
    }

    /// As `CollectionsFolder::save_request_shown`.
    pub fn save_request(
        &self,
        id: &str,
        was: Option<&Request>,
        shown: Option<&Request>,
        now: &Request,
    ) -> Result<(), SaveError> {
        let (requests, placed) = self.at(id)?;
        requests.save_request_shown(&placed.id, was, shown, now)
    }

    /// The documentation of the folder `id`: what its `_folder.toml` says in `description`.
    pub fn read_folder_description(&self, id: &str) -> Result<Option<String>, SaveError> {
        let item = TreeItem::Folder(id.to_owned());
        let (requests, _, own) = self.item(&item)?;
        requests.folder_description(own.id())
    }

    /// Writes it, if the file still says `was`.
    pub fn save_folder_description(
        &self,
        id: &str,
        was: Option<&str>,
        now: Option<&str>,
    ) -> Result<(), SaveError> {
        let item = TreeItem::Folder(id.to_owned());
        let (requests, _, own) = self.item(&item)?;
        requests.save_folder_description(own.id(), was, now)
    }

    /// The picture that the documentation of the folder `id`, or of a request in it, names `file`.
    /// The person's own opens none from outside its collection either: what an import wrote in it
    /// is somebody else's.
    pub(crate) fn open_picture(&self, id: &str, file: &str) -> Result<File, BodyFileProblem> {
        let item = TreeItem::Folder(id.to_owned());
        let (requests, _, own) = self.item(&item).map_err(|_| BodyFileProblem::NotThere)?;
        let beside = Beside {
            of: FileOf::Team,
            ..requests.beside(own.id())
        };
        open_body_file(file, Some(&beside)).map(|(_, opened)| opened)
    }

    /// What the folders give to whatever is in the folder `id`.
    pub fn given_in(&self, id: &str) -> Result<Inherited, ResolveError> {
        let none = || ResolveError::NoFolder { id: id.to_owned() };
        let (requests, placed) = self.at(id).map_err(|_| none())?;
        if placed.id.is_empty() {
            return Err(none());
        }
        requests.given_in(&placed.id)
    }

    /// With `inside` `None`, a collection of the person's; in a team's folder itself, one of the
    /// team's.
    pub fn create_folder(&self, inside: Option<&str>, name: &str) -> Result<String, SaveError> {
        let (requests, placed) = self.at(inside.unwrap_or_default())?;
        let inside = Some(placed.id.as_str()).filter(|id| !id.is_empty());
        Ok(placed.beside(requests.create_folder(inside, name)?))
    }

    /// The files of its body are named from the folder `from`, of any of them. So are the ones of
    /// `named`, which it does not send now: this writes there how each one is named from it.
    ///
    /// One that goes from a team's folder to the person's own takes a copy of its files with it:
    /// what a pull writes later in the team's would be sent with nobody having reviewed it.
    pub fn create_request(
        &self,
        inside: &str,
        name: &str,
        request: &Request,
        from: Option<&str>,
        named: &mut [String],
    ) -> Result<String, SaveError> {
        let (requests, placed) = self.at(inside)?;
        if placed.id.is_empty() {
            return Err(SaveError::NotInCollection);
        }
        let mut request = request.clone();
        let Some(from) = from else {
            let id = requests.create_request(&placed.id, name, &request, None)?;
            return Ok(placed.beside(id));
        };
        let team = self.team(from).filter(|_| placed.folder.is_none());
        let Some(team) = team else {
            for file in body_files(&mut request).into_iter().chain(named) {
                *file = self.body_file_from(file, from, inside);
            }
            let id = requests.create_request(&placed.id, name, &request, None)?;
            return Ok(placed.beside(id));
        };
        // Whether a file is of the team's would be asked to where it goes.
        if let Some(file) = link_on_the_way(&team.root) {
            return Err(SaveError::Link { file });
        }
        let mut brought = Brought {
            team: &team,
            theirs: self.requests_of(&team).beside(&Placed::read(from).id),
            trusted: TrustedFolders::new(&self.personal),
            to: requests.folder_to_save_in(Some(&placed.id))?,
            names: BTreeMap::new(),
            copies: Vec::new(),
        };
        let made = (|| {
            for file in body_files(&mut request) {
                *file = brought.bring(file)?;
            }
            requests.create_request(&placed.id, name, &request, None)
        })();
        let id = made.inspect_err(|_| {
            for copy in &brought.copies {
                drop(std::fs::remove_file(copy));
            }
        })?;
        for file in named {
            *file = match brought.names.get(file) {
                Some(copy) => copy.clone(),
                // It was not copied, and here it would be another one.
                None if brought.is_theirs(file) => String::new(),
                None => file.clone(),
            };
        }
        Ok(placed.beside(id))
    }

    /// How a request in the folder `to` names the file that is `file` for one in the folder
    /// `from`. From one of the open folders to another, by its whole path.
    fn body_file_from(&self, file: &str, from: &str, to: &str) -> String {
        let (was, now) = (Placed::read(from), Placed::read(to));
        if was.folder == now.folder {
            return body_file_from(file, &was.id, &now.id);
        }
        match self.requests(&was) {
            // A variable that starts it may give a whole one.
            Ok(requests) if !file.trim().is_empty() && !file.starts_with("{{") => {
                let path = requests.beside(&was.id).at(file);
                self.name_of_body_file(to, &path)
            }
            Ok(_) | Err(_) => file.to_owned(),
        }
    }

    pub fn name_of_body_file(&self, id: &str, path: &Path) -> String {
        match self.at(id) {
            Ok((requests, placed)) => requests.name_of_body_file(&placed.id, path),
            Err(_) => path.display().to_string(),
        }
    }

    pub fn rename(&self, item: &TreeItem, name: &str) -> Result<String, SaveError> {
        let (requests, placed, item) = self.item(item)?;
        placed.of_moved(requests.rename(&item, name))
    }

    pub fn duplicate(&self, item: &TreeItem, name: &str) -> Result<String, SaveError> {
        let (requests, placed, item) = self.item(item)?;
        Ok(placed.beside(requests.duplicate(&item, name)?))
    }

    /// Only inside the same one of the open folders: what a team shares does not leave it, nor
    /// comes in, by being dragged.
    pub fn move_to(&self, item: &TreeItem, inside: Option<&str>) -> Result<String, SaveError> {
        let (requests, placed, item) = self.item(item)?;
        let to = Placed::read(inside.unwrap_or_default());
        if to.folder != placed.folder {
            return Err(SaveError::AnotherFolder);
        }
        let inside = Some(to.id.as_str()).filter(|id| !id.is_empty());
        placed.of_moved(requests.move_to(&item, inside))
    }

    /// As `CollectionsFolder::place`, also only inside the same one of the open folders.
    pub fn place(
        &self,
        item: &TreeItem,
        inside: Option<&str>,
        before: Option<&TreeItem>,
    ) -> Result<String, SaveError> {
        let (requests, placed, item) = self.item(item)?;
        let to = Placed::read(inside.unwrap_or_default());
        let before = before.map(|before| (Placed::read(before.id()), before));
        let is_elsewhere = |other: &Placed| other.folder != placed.folder;
        if is_elsewhere(&to) || before.as_ref().is_some_and(|(at, _)| is_elsewhere(at)) {
            return Err(SaveError::AnotherFolder);
        }
        let inside = Some(to.id.as_str()).filter(|id| !id.is_empty());
        let before = before.map(|(at, before)| before.called(at.id));
        placed.of_moved(requests.place(&item, inside, before.as_ref()))
    }

    /// As `CollectionsFolder::alphabetical`; with `None`, of the person's collections.
    pub fn alphabetical(&self, inside: Option<&str>) -> Result<(), SaveError> {
        let (requests, placed) = self.at(inside.unwrap_or_default())?;
        requests.alphabetical(Some(placed.id.as_str()).filter(|id| !id.is_empty()))
    }

    pub fn delete(&self, item: &TreeItem) -> Result<(), SaveError> {
        let (requests, _, item) = self.item(item)?;
        requests.delete(&item)
    }
}

/// The environments of all of them, by their ids among all.
impl Folders {
    fn environments(&self, id: &str) -> Result<(EnvironmentsFolder, Placed), OpenError> {
        let placed = Placed::read(id);
        let Some(key) = &placed.folder else {
            return Ok((EnvironmentsFolder::personal(&self.personal), placed));
        };
        let teams = self.teams().map_err(OpenError::DoesNotLoad)?;
        let team = teams.iter().find(|team| team.key == *key);
        let team = team.ok_or_else(|| OpenError::NoEnvironment { id: id.to_owned() })?;
        let environments = EnvironmentsFolder::team(&team.root, &self.personal);
        Ok((environments, placed))
    }

    /// To change it: one whose folder is not open is not there.
    fn environments_to_save(&self, id: &str) -> Result<(EnvironmentsFolder, Placed), SaveError> {
        self.environments(id).map_err(|error| match error {
            OpenError::NoEnvironment { .. } => SaveError::NotOpen,
            OpenError::DoesNotLoad(problem) => SaveError::DoesNotLoad(problem),
        })
    }

    pub fn load_environments(&self) -> All<Environments> {
        let own = EnvironmentsFolder::personal(&self.personal).load();
        self.all(own, |team| {
            EnvironmentsFolder::team(&team.root, &self.personal).load()
        })
    }

    /// The network profiles that an environment `inside` a team's folder can name, or with nothing
    /// one of the person's. None for one that is not open.
    pub fn tunnels(&self, inside: &str) -> Vec<String> {
        let found = self.environments(inside);
        found.map_or_else(|_| Vec::new(), |(environments, _)| environments.tunnels())
    }

    pub fn open_environment(&self, id: &str) -> Result<OpenEnvironment, OpenError> {
        let (environments, placed) = self.environments(id)?;
        environments.open(&placed.id).map_err(|error| match error {
            OpenError::NoEnvironment { .. } => OpenError::NoEnvironment { id: id.to_owned() },
            problem @ OpenError::DoesNotLoad(_) => problem,
        })
    }

    /// What its file says, to be edited: whatever its types are.
    pub fn read_environment(&self, id: &str) -> Result<Environment, OpenError> {
        let (environments, placed) = self.environments(id)?;
        let mut all = environments.load().environments.into_iter();
        match all.find(|one| one.id == placed.id) {
            Some(entry) => entry.content.map_err(OpenError::DoesNotLoad),
            None => Err(OpenError::NoEnvironment { id: id.to_owned() }),
        }
    }

    /// What tells the environment `id` from any other, for its cookies.
    pub fn environment_key(&self, id: &str) -> Result<String, OpenError> {
        let (environments, placed) = self.environments(id)?;
        Ok(environments.key(&placed.id))
    }

    /// Makes one in the team's folder `inside`; with `None`, one of the person's.
    pub fn create_environment(
        &self,
        inside: Option<&str>,
        name: &str,
    ) -> Result<String, SaveError> {
        let (environments, placed) = self.environments_to_save(inside.unwrap_or_default())?;
        Ok(placed.beside(environments.create(name)?))
    }

    /// As `EnvironmentsFolder::secrets_to_copy`.
    pub fn secrets_to_copy(
        &self,
        id: &str,
        keychain: &dyn Keychain,
    ) -> Result<SecretsToCopy, ChangeError> {
        let (environments, placed) = self.environments_to_save(id)?;
        environments.secrets_to_copy(&placed.id, keychain)
    }

    /// As `EnvironmentsFolder::duplicate`: the copy is in the same folder.
    pub fn duplicate_environment(
        &self,
        id: &str,
        name: &str,
        secrets: SecretsInCopy,
        keychain: &dyn Keychain,
    ) -> Result<String, ChangeError> {
        let (environments, placed) = self.environments_to_save(id)?;
        Ok(placed.beside(environments.duplicate(&placed.id, name, secrets, keychain)?))
    }

    /// What each of the environments `ids` has, in that order. One that is not there, or does not
    /// load, is not here either.
    pub fn environments_side_by_side(
        &self,
        ids: &[String],
        sources: &SecretSources,
    ) -> Vec<Column> {
        let keychain = UntilItFails::new(sources.keychain.as_ref());
        let column = |id: &String| {
            let (environments, placed) = self.environments(id).ok()?;
            let id = id.clone();
            Some(Column {
                id,
                ..environments.column(&placed.id, sources, &keychain)?
            })
        };
        ids.iter().filter_map(column).collect()
    }

    /// As `EnvironmentsFolder::save`.
    pub fn save_environment(
        &self,
        id: &str,
        was: &Environment,
        now: &Environment,
        typed: &BTreeMap<String, Secret>,
        renamed: &[Renamed],
        keychain: &dyn Keychain,
    ) -> Result<(), ChangeError> {
        let (environments, placed) = self.environments_to_save(id)?;
        environments.save(&placed.id, was, now, typed, renamed, keychain)
    }

    /// As `EnvironmentsFolder::save_with`.
    pub fn save_environment_with(
        &self,
        id: &str,
        was: &Environment,
        now: &Environment,
        new: &NewSecrets,
        keychain: &dyn Keychain,
    ) -> Result<(), ChangeError> {
        let (environments, placed) = self.environments_to_save(id)?;
        environments.save_with(&placed.id, was, now, new, keychain)
    }

    pub fn delete_environment(&self, id: &str, keychain: &dyn Keychain) -> Result<(), ChangeError> {
        let (environments, placed) = self.environments_to_save(id)?;
        environments.delete(&placed.id, keychain)
    }
}
