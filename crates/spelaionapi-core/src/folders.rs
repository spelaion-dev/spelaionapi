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
use spelaion_files::{FileOf, Secret};

use crate::collections::{
    Collections, CollectionsFolder, Inherited, Request, RequestEntry, ResolveError, SaveError,
    TreeItem, body_file_from, body_files, is_link,
};
use crate::environments::{
    ChangeError, Environment, Environments, EnvironmentsFolder, OpenEnvironment, OpenError, Renamed,
};
use crate::problem::{FileProblem, ProblemReason};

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
        let is_own = path.file_name().is_some_and(|name| name == TEAM_DIR);
        let folder = if is_own {
            path.to_path_buf()
        } else {
            path.join(TEAM_DIR)
        };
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

    /// The files of its body are named from the folder `from`, of any of them.
    pub fn create_request(
        &self,
        inside: &str,
        name: &str,
        request: &Request,
        from: Option<&str>,
    ) -> Result<String, SaveError> {
        let (requests, placed) = self.at(inside)?;
        if placed.id.is_empty() {
            return Err(SaveError::NotInCollection);
        }
        let mut request = request.clone();
        if let Some(from) = from {
            for file in body_files(&mut request) {
                *file = self.body_file_from(file, from, inside);
            }
        }
        let id = requests.create_request(&placed.id, name, &request, None)?;
        Ok(placed.beside(id))
    }

    /// How a request in the folder `to` names the file that is `file` for one in the folder
    /// `from`. From one of the open folders to another, by its whole path.
    pub fn body_file_from(&self, file: &str, from: &str, to: &str) -> String {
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
        Ok(placed.beside(requests.rename(&item, name)?))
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
        Ok(placed.beside(requests.move_to(&item, inside)?))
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

    pub fn delete_environment(&self, id: &str, keychain: &dyn Keychain) -> Result<(), ChangeError> {
        let (environments, placed) = self.environments_to_save(id)?;
        environments.delete(&placed.id, keychain)
    }
}
