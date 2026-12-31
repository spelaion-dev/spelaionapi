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

/// The ids among all of the environments that agents can use in some collection, there or not.
/// With a file that does not load they have none.
pub(crate) fn environments_of_agents(personal: &Path) -> BTreeSet<String> {
    let granted = Access::load(personal).unwrap_or_default().granted;
    granted.into_iter().map(|one| one.environment).collect()
}

/// All that agents can use now.
#[derive(Debug, Clone, Default)]
pub(super) struct Access {
    granted: Vec<Granted>,
}

impl Access {
    /// As the file is now. A team's folder that is not open gives nothing.
    pub fn load(personal: &Path) -> Result<Self, FileProblem> {
        let file = personal.join(ACCESS_FILE);
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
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
        let teams = Folders::new(personal).teams()?;
        let granted = written.access.into_iter();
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

impl Entry {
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
