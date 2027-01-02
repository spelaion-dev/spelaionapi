//! What the person lets agents use: `api/agents.toml` of the personal folder, which only they
//! write. A repository has no place to say any of it. What it does not name, agents do not have,
//! and with a file that does not load they have nothing.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use spelaion_files::keychain_names::FolderRoot;

use crate::collections::{is_link, real_path_by_own_links};
use crate::folders::{Folders, Placed, TeamFolder, team_folder_in};
use crate::problem::{FileProblem, ProblemReason};

/// In the personal folder.
pub const ACCESS_FILE: &str = "api/agents.toml";
const VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    schema_version: u32,
    #[serde(default)]
    access: Vec<Entry>,
}

/// One collection, in one environment.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    /// The repository of a team, or its `.spelaion/`. Without it, the person's own.
    folder: Option<PathBuf>,
    /// The collection's folder.
    collection: String,
    /// The name of the environment's file, with no extension.
    environment: String,
    /// The environment is the person's own, and not one of the team's.
    #[serde(default)]
    own_environment: bool,
}

/// A collection that agents can use in an environment.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Granted {
    /// The team's folder that it is in.
    folder: Option<String>,
    collection: String,
    /// Its id among all.
    environment: String,
}

/// The names that environments, or collections, have for agents in one place, there or not: which
/// folders are open can change later.
#[derive(Default)]
pub(crate) struct NamesOfAgents(BTreeSet<String>);

impl NamesOfAgents {
    /// Those of the person's own environments, or of the ones in the team's folder `team`. With a
    /// file that does not load, which they are is not known.
    pub fn of_environments(personal: &Path, team: Option<&Path>) -> Result<Self, FileProblem> {
        let is_here = |one: &Entry| match team {
            None => one.folder.is_none() || one.own_environment,
            Some(team) => !one.own_environment && one.may_be_in(team),
        };
        let entries = entries(personal)?.into_iter().filter(is_here);
        Ok(Self(
            entries.map(|one| in_one_case(&one.environment)).collect(),
        ))
    }

    /// The same, of the collections.
    pub fn of_collections(personal: &Path, team: Option<&Path>) -> Result<Self, FileProblem> {
        let is_here = |one: &Entry| match team {
            None => one.folder.is_none(),
            Some(team) => one.may_be_in(team),
        };
        let entries = entries(personal)?.into_iter().filter(is_here);
        Ok(Self(
            entries.map(|one| in_one_case(&one.collection)).collect(),
        ))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.contains(&in_one_case(name))
    }
}

/// `name` as any other that Windows or macOS could take for it, which do not tell `A` from `a`.
/// Through the capitals: `ς` and `σ` have the same one.
fn in_one_case(name: &str) -> String {
    name.to_lowercase().to_uppercase().to_lowercase()
}

/// All that agents can use now.
#[derive(Debug, Clone, Default)]
pub(super) struct Access {
    granted: Vec<Granted>,
}

impl Access {
    /// As the file is now. A team's folder that is not open gives nothing.
    pub fn load(personal: &Path) -> Result<Self, FileProblem> {
        let entries = entries(personal)?;
        if entries.is_empty() {
            return Ok(Self::default());
        }
        let teams = Folders::new(personal).teams()?;
        let granted = entries.into_iter();
        Ok(Self {
            granted: granted.filter_map(|one| one.granted(&teams)).collect(),
        })
    }

    /// Whether agents can use the request `request` in `environment`, both by their ids among
    /// all.
    pub fn allows(&self, request: &str, environment: &str) -> bool {
        self.environments(request).any(|one| one == environment)
    }

    /// The environments that they can use it in.
    pub fn environments(&self, request: &str) -> impl Iterator<Item = &str> {
        let placed = Placed::read(request);
        let collection = placed.id.split_once('/').map(|(first, _)| first.to_owned());
        self.granted
            .iter()
            .filter(move |one| {
                one.folder == placed.folder && Some(&one.collection) == collection.as_ref()
            })
            .map(|one| one.environment.as_str())
    }
}

/// All that the file has. With no file, nothing.
fn entries(personal: &Path) -> Result<Vec<Entry>, FileProblem> {
    let file = personal.join(ACCESS_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(FileProblem::unreadable(&file, &error)),
    };
    let written: Written =
        toml::from_str(&text).map_err(|error| FileProblem::from_toml(&file, &text, &error))?;
    if written.schema_version != VERSION {
        let found = i64::from(written.schema_version);
        let reason = if written.schema_version > VERSION {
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
        return Err(FileProblem::new(&file, reason));
    }
    Ok(written.access)
}

impl Entry {
    /// Whether its folder is the team's folder `team`, or is not known to be another one: it is not
    /// found, or it is not followed ([`really_in`]). One whose path is not whole is of nobody.
    fn may_be_in(&self, team: &Path) -> bool {
        let Some(folder) = self.folder.as_ref().filter(|folder| folder.is_absolute()) else {
            return false;
        };
        let written = really_in(folder).and_then(|folder| FolderRoot::of(&folder).ok());
        match (written, FolderRoot::of(team).ok()) {
            (Some(written), Some(team)) => written == team,
            (None, _) | (_, None) => true,
        }
    }

    /// `None`: it is of a folder that is not open, or that is not the one that was written.
    fn granted(self, teams: &[TeamFolder]) -> Option<Granted> {
        let team = match &self.folder {
            None => None,
            Some(folder) if folder.is_absolute() => {
                let root = FolderRoot::of(&really_in(folder)?).ok()?;
                let root = Path::new(root.as_str());
                Some(teams.iter().find(|team| team.path() == root)?)
            }
            Some(_) => return None,
        };
        // An id says whose it is: here only a name is written.
        if self.environment.contains('/') {
            return None;
        }
        Some(Granted {
            folder: team.and_then(|team| Placed::read(&team.id()).folder),
            collection: self.collection,
            environment: match team {
                Some(team) if !self.own_environment => team.id_of(&self.environment),
                Some(_) | None => self.environment,
            },
        })
    }
}

/// The team's folder of the repository in `written`, or that it is. What the person lets agents use
/// is of that one: `None` when a pull can have made it another one, with a link.
fn really_in(written: &Path) -> Option<PathBuf> {
    let folder = team_folder_in(written);
    let repository = real_path_by_own_links(folder.parent()?).ok()??;
    let folder = repository.join(folder.file_name()?);
    (!is_link(&folder)).then_some(folder)
}
