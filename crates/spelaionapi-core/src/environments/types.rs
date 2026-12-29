//! Environment types, as SpelaionDB has them (its ADR-029): `dev`, `test` and `prod`, the team's
//! and the person's own `connection-types.toml`. How a type looks comes from the person, then the
//! team. What it asks before a send only adds up: no file turns it off, but the person's, for
//! themselves, where no team says what the type is.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use spelaion_files::FileOf;
use spelaion_files::types::{
    CONNECTION_TYPES_FILE, PRODUCTION, Tone, TypeConfig, TypesFile, parse_types, type_id,
};

use super::reading::{EnvironmentProblem, invalid};
use crate::collections::is_link;
use crate::problem::FileProblem;

/// The ones that are there with no file: their tone.
const BUILT_IN: [(&str, Tone); 3] = [
    ("dev", Tone::Green),
    ("test", Tone::Amber),
    (PRODUCTION, Tone::Red),
];

/// What an environment's `env` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentType {
    pub id: String,
    /// `None`: no file gives it one.
    pub name: Option<String>,
    pub tone: Tone,
    pub asks: Asks,
}

/// What asks the person before a send.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Asks {
    /// Anything but a read.
    pub before_changes: bool,
    /// Every send.
    pub before_every_send: bool,
}

/// The types that an environment of a folder can name.
#[derive(Debug, Clone, Default)]
pub(super) struct Types {
    team: TypesFile,
    person: TypesFile,
}

impl Types {
    /// A file that does not load may be the one that guards an environment: it is an error, and
    /// not the lack of a type.
    pub fn load(personal: &Path, team: Option<&Path>) -> Result<Self, FileProblem> {
        Ok(Self {
            team: team.map_or_else(|| Ok(TypesFile::default()), |f| read(f, FileOf::Team))?,
            person: read(personal, FileOf::Person)?,
        })
    }

    /// The ones of the team in `folder` alone, as nobody in particular sees them.
    pub fn of_the_team(folder: &Path) -> Result<Self, FileProblem> {
        Ok(Self {
            team: read(folder, FileOf::Team)?,
            person: TypesFile::default(),
        })
    }

    /// What the team says of the type that `label` names.
    pub fn of_team(&self, label: &str) -> Option<&TypeConfig> {
        self.team.types.get(&type_id(label))
    }

    pub fn teams(self) -> BTreeMap<String, TypeConfig> {
        self.team.types.into_iter().collect()
    }

    /// `None`: `label` names no type, and is only a label.
    pub fn named(&self, label: &str) -> Option<EnvironmentType> {
        let id = type_id(label);
        let built_in = BUILT_IN.iter().find(|(own, _)| *own == id);
        let team = self.team.types.get(&id);
        let person = self.person.types.get(&id);
        if built_in.is_none() && team.is_none() && person.is_none() {
            return None;
        }
        let layers = || person.into_iter().chain(team);
        let waives = |waived: fn(&TypeConfig) -> bool| team.is_none() && person.is_some_and(waived);
        let asks = |on: fn(&TypeConfig) -> bool| layers().any(on);
        Some(EnvironmentType {
            name: layers()
                .find_map(|config| config.name.as_deref())
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty()),
            tone: layers()
                .find_map(|config| config.tone)
                .or(built_in.map(|(_, tone)| *tone))
                .unwrap_or_default(),
            asks: Asks {
                before_changes: (id == PRODUCTION || asks(|c| c.confirm_data_changes))
                    && !waives(|c| c.waive_confirm_data_changes),
                before_every_send: asks(|c| c.confirm_execution)
                    && !waives(|c| c.waive_confirm_execution),
            },
            id,
        })
    }

    /// Every one, by its id: the ones that are always there first.
    pub fn all(&self) -> Vec<EnvironmentType> {
        let built_in = BUILT_IN.iter().map(|(id, _)| *id);
        let mut own: Vec<&str> = self.team.types.keys().map(String::as_str).collect();
        own.extend(self.person.types.keys().map(String::as_str));
        own.sort_unstable();
        own.dedup();
        own.retain(|id| !BUILT_IN.iter().any(|(built_in, _)| built_in == id));
        built_in
            .chain(own)
            .filter_map(|id| self.named(id))
            .collect()
    }
}

fn read(folder: &Path, of: FileOf) -> Result<TypesFile, FileProblem> {
    let file = folder.join(CONNECTION_TYPES_FILE);
    // A pull can bring one to anything of the person's, or to another machine. The folder first:
    // what is in it is looked at through it.
    if of == FileOf::Team && (is_link(folder) || is_link(&file)) {
        let reason = invalid("", EnvironmentProblem::Link);
        return Err(FileProblem::new(&file, reason));
    }
    match std::fs::read_to_string(&file) {
        Ok(text) => parse_types(&file, &text, of).map_err(FileProblem::from),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(TypesFile::default()),
        Err(error) => Err(FileProblem::unreadable(&file, &error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folders {
        dir: tempfile::TempDir,
    }

    impl Folders {
        fn new(team: &str, person: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            for (folder, text) in [("team", team), ("person", person)] {
                let folder = dir.path().join(folder);
                std::fs::create_dir(&folder).unwrap();
                if !text.is_empty() {
                    let text = format!("schema_version = 1\n{text}");
                    std::fs::write(folder.join(CONNECTION_TYPES_FILE), text).unwrap();
                }
            }
            Self { dir }
        }

        fn load(&self) -> Result<Types, FileProblem> {
            let team = self.dir.path().join("team");
            Types::load(&self.dir.path().join("person"), Some(&team))
        }

        fn asks(&self, label: &str) -> (bool, bool) {
            let asks = self.load().unwrap().named(label).unwrap().asks;
            (asks.before_changes, asks.before_every_send)
        }
    }

    #[test]
    fn production_asks_before_changes_with_no_file() {
        let none = Folders::new("", "");
        for label in ["prod", "Production", " PROD "] {
            assert_eq!(none.asks(label), (true, false), "{label}");
        }
        assert_eq!(none.asks("dev"), (false, false));
        assert_eq!(none.load().unwrap().named("prodlike"), None);
    }

    #[test]
    fn what_a_type_asks_only_adds_up() {
        let calm = "[types.prod]\nconfirm_data_changes = false\nconfirm_execution = false\n";
        let strict = "[types.live]\nconfirm_execution = true\n";
        assert_eq!(Folders::new(calm, calm).asks("prod"), (true, false));
        assert_eq!(Folders::new(strict, "").asks("live"), (false, true));
        assert_eq!(Folders::new("", strict).asks("live"), (false, true));
        let more = "[types.live]\nconfirm_data_changes = true\n";
        assert_eq!(Folders::new(strict, more).asks("live"), (true, true));
    }

    #[test]
    fn the_person_waives_it_only_where_no_team_says_what_it_is() {
        let waives =
            "[types.prod]\nwaive_confirm_data_changes = true\nwaive_confirm_execution = true\n";
        assert_eq!(Folders::new("", waives).asks("prod"), (false, false));
        let team = "[types.prod]\nconfirm_execution = true\n";
        assert_eq!(Folders::new(team, waives).asks("prod"), (true, true));
        // A team waives nothing for anybody: its file does not load.
        assert!(Folders::new(waives, "").load().is_err());
    }

    #[test]
    fn a_file_that_does_not_load_is_not_the_lack_of_one() {
        assert!(Folders::new("nonsense", "").load().is_err());
        assert!(
            Folders::new("", "[types.prod]\nconfirm = 1")
                .load()
                .is_err()
        );
    }

    #[test]
    fn the_person_says_how_it_looks() {
        let team = "[types.prod]\nname = \"Live\"\ntone = \"blue\"\n[types.a]\n";
        let folders = Folders::new(team, "[types.prod]\ntone = \"amber\"\n");
        let types = folders.load().unwrap();
        let prod = types.named("prod").unwrap();
        assert_eq!(
            (prod.name.as_deref(), prod.tone),
            (Some("Live"), Tone::Amber)
        );
        let all: Vec<String> = types.all().into_iter().map(|one| one.id).collect();
        assert_eq!(all, ["dev", "test", "prod", "a"]);
    }
}
