//! What agents may use, as the person sees it and changes it in the app: each collection in each
//! environment that it can be sent in. It is `api/agents.toml` (`access`) that is changed, never one
//! that does not load, and all that the person wrote in it stays as it was. Where an environment asks
//! the person before a send, access is given only once they were asked about it.

use std::io;
use std::path::{Path, PathBuf};

use spelaion_files::atomic::{self, NewFileMode};
use toml_edit::{Array, DocumentMut, Item, Table};

use super::access::{ACCESS_FILE, Entry, Granted, VERSION, entries, entries_in, text_of};
use crate::collections::Collections;
use crate::environments::{EnvironmentEntry, Environments};
use crate::folders::{Folders, Placed, TeamFolder, lock_changes};
use crate::problem::FileProblem;

/// All that agents may be let use, and what they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForAgents {
    /// The person's own, and then each team's folder that is open.
    pub places: Vec<PlaceForAgents>,
    /// What is written and is of nothing that is there now. It would count again if it came back.
    pub of_nothing: Vec<Entry>,
}

/// A folder with its collections, and the environments that they can be sent in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceForAgents {
    /// The team's folder. `None`: the person's own.
    pub team: Option<TeamFolder>,
    pub collections: Vec<CollectionForAgents>,
    pub environments: Vec<EnvironmentForAgents>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionForAgents {
    /// Among all.
    pub id: String,
    pub name: String,
    /// The environments that agents may use it in, by their ids among all.
    pub given: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentForAgents {
    /// Among all.
    pub id: String,
    pub name: String,
    /// It is the person's own.
    pub is_persons: bool,
    /// The person is asked before access is given in it.
    pub is_guarded: bool,
    pub agents: AgentsIn,
}

/// What agents can do in an environment, once they are let.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentsIn {
    Read,
    /// Nothing: it does not say where they may send.
    NoHosts,
    /// Nothing: it asks the person before every send.
    AsksFirst,
    /// Nothing: its file does not load.
    DoesNotLoad,
}

/// Why what agents may use was not changed. The file is as it was.
#[derive(Debug, thiserror::Error)]
pub enum NotGiven {
    #[error("the collection or the environment is not there any more")]
    NotThere,
    /// It is given only once the person says so to that.
    #[error("the environment asks before a send, and the person was not asked about this")]
    Guarded,
    #[error("not changed: {0}")]
    DoesNotLoad(FileProblem),
    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },
    /// A fault of this program, refused rather than written.
    #[error("{}: not changed, the new file would not say it", file.display())]
    WouldNotReadBack { file: PathBuf },
}

/// What agents may use now, and what they may be let use. With a file that does not load they have
/// nothing.
pub fn for_agents(personal: &Path) -> Result<ForAgents, FileProblem> {
    let written = entries(personal)?;
    let folders = Folders::new(personal);
    let teams = folders.teams()?;
    let mut given: Vec<(Entry, Option<Granted>)> = Vec::new();
    for entry in written {
        let granted = entry.granted(&teams);
        given.push((entry, granted));
    }
    let requests = folders.load_requests();
    let environments = folders.load_environments();
    let own = environments_of(&environments.own, None);
    let mut places = vec![place(None, &requests.own, own.clone(), &given)];
    for team in teams {
        // The same folders, read just now: one that was closed meanwhile has nothing.
        let theirs = requests.teams.iter().find(|(one, _)| *one == team);
        let its_own = environments.teams.iter().find(|(one, _)| *one == team);
        let (Some((_, theirs)), Some((_, its_own))) = (theirs, its_own) else {
            continue;
        };
        let mut all = environments_of(its_own, Some(&team));
        all.extend(own.iter().cloned());
        places.push(place(Some(team), theirs, all, &given));
    }
    let is_shown = |granted: &Granted| {
        places.iter().any(|place| {
            place
                .environments
                .iter()
                .any(|one| one.id == granted.environment)
                && place.collections.iter().any(|one| is_of(granted, &one.id))
        })
    };
    let of_nothing = given
        .into_iter()
        .filter(|(_, granted)| !granted.as_ref().is_some_and(is_shown))
        .map(|(entry, _)| entry)
        .collect();
    Ok(ForAgents { places, of_nothing })
}

/// Whether `granted` is of the collection `id`, by its id among all.
fn is_of(granted: &Granted, id: &str) -> bool {
    let placed = Placed::read(id);
    granted.folder == placed.folder && granted.collection == placed.id
}

fn place(
    team: Option<TeamFolder>,
    requests: &Collections,
    environments: Vec<EnvironmentForAgents>,
    given: &[(Entry, Option<Granted>)],
) -> PlaceForAgents {
    let collections = requests.collections.iter().map(|one| {
        let id = among_all(team.as_ref(), &one.id);
        let all = given.iter().filter_map(|(_, granted)| granted.as_ref());
        let own = all.filter(|granted| is_of(granted, &id));
        CollectionForAgents {
            given: own.map(|granted| granted.environment.clone()).collect(),
            name: one.name().to_owned(),
            id,
        }
    });
    PlaceForAgents {
        collections: collections.collect(),
        environments,
        team,
    }
}

fn among_all(team: Option<&TeamFolder>, id: &str) -> String {
    team.map_or_else(|| id.to_owned(), |team| team.id_of(id))
}

fn environments_of(all: &Environments, team: Option<&TeamFolder>) -> Vec<EnvironmentForAgents> {
    let one = |entry: &EnvironmentEntry| EnvironmentForAgents {
        id: among_all(team, &entry.id),
        name: entry.name().to_owned(),
        is_persons: team.is_none(),
        is_guarded: is_guarded(entry),
        agents: agents_in(entry),
    };
    all.environments.iter().map(one).collect()
}

/// Whether it asks the person before a send, or that is not known: it does not load, or neither does
/// what its type is.
fn is_guarded(entry: &EnvironmentEntry) -> bool {
    match (&entry.content, &entry.kind) {
        (Err(_), _) => true,
        (Ok(_), Some(kind)) => kind.asks.before_changes || kind.asks.before_every_send,
        (Ok(says), None) => says.env.is_some(),
    }
}

fn agents_in(entry: &EnvironmentEntry) -> AgentsIn {
    let Ok(says) = &entry.content else {
        return AgentsIn::DoesNotLoad;
    };
    let asks_first = entry
        .kind
        .as_ref()
        .is_some_and(|k| k.asks.before_every_send);
    if says.hosts.as_ref().is_none_or(Vec::is_empty) {
        AgentsIn::NoHosts
    } else if asks_first {
        AgentsIn::AsksFirst
    } else {
        AgentsIn::Read
    }
}

/// Lets agents use `collection` in `environment`, by their ids among all. `was_asked`: the person
/// said yes to that, in an environment that is guarded.
pub fn give_access(
    personal: &Path,
    collection: &str,
    environment: &str,
    was_asked: bool,
) -> Result<(), NotGiven> {
    change(personal, |entries| {
        let all = for_agents(personal).map_err(NotGiven::DoesNotLoad)?;
        let found = all.places.iter().find_map(|place| {
            let collection = place.collections.iter().find(|one| one.id == collection)?;
            let environment = place
                .environments
                .iter()
                .find(|one| one.id == environment)?;
            Some((place, collection, environment))
        });
        let (place, collection, environment) = found.ok_or(NotGiven::NotThere)?;
        if collection.given.contains(&environment.id) {
            return Ok(Change::None);
        }
        match environment.agents {
            AgentsIn::DoesNotLoad => return Err(NotGiven::NotThere),
            AgentsIn::Read | AgentsIn::NoHosts | AgentsIn::AsksFirst => {}
        }
        if environment.is_guarded && !was_asked {
            return Err(NotGiven::Guarded);
        }
        let entry = Entry {
            folder: place.team.as_ref().map(repository),
            collection: Placed::read(&collection.id).id,
            environment: Placed::read(&environment.id).id,
            own_environment: place.team.is_some() && environment.is_persons,
        };
        // Its folder is looked for as at every call: what a link leads to is not what was shown.
        let teams = place.team.as_slice();
        let is_it = |granted: Granted| {
            is_of(&granted, &collection.id) && granted.environment == environment.id
        };
        if !entry.granted(teams).is_some_and(is_it) {
            return Err(NotGiven::NotThere);
        }
        entries.push(entry.clone());
        Ok(Change::Add(entry))
    })
}

/// Where its `.spelaion/` is.
fn repository(team: &TeamFolder) -> PathBuf {
    let folder = team.path();
    folder.parent().unwrap_or(folder).to_path_buf()
}

/// Takes back what agents have of `collection` in `environment`, however it is written. A send that
/// is on its way for one is stopped (`sending`).
pub fn take_access(personal: &Path, collection: &str, environment: &str) -> Result<(), NotGiven> {
    let teams = Folders::new(personal).teams();
    let teams = teams.map_err(NotGiven::DoesNotLoad)?;
    remove(personal, |entry| {
        entry.granted(&teams).is_some_and(|granted| {
            is_of(&granted, collection) && granted.environment == environment
        })
    })
}

/// Takes out what is written as `entry`.
pub fn forget_access(personal: &Path, entry: &Entry) -> Result<(), NotGiven> {
    remove(personal, |one| one == entry)
}

fn remove(personal: &Path, goes: impl Fn(&Entry) -> bool) -> Result<(), NotGiven> {
    change(personal, |entries| {
        let gone: Vec<bool> = entries.iter().map(&goes).collect();
        if !gone.contains(&true) {
            return Ok(Change::None);
        }
        entries.retain(|one| !goes(one));
        Ok(Change::Remove(gone))
    })
}

enum Change {
    None,
    Add(Entry),
    /// Whether each one goes, in their order.
    Remove(Vec<bool>),
}

/// Does `work` over what the file says now, and writes what comes of it: that alone changes.
fn change(
    personal: &Path,
    work: impl FnOnce(&mut Vec<Entry>) -> Result<Change, NotGiven>,
) -> Result<(), NotGiven> {
    let file = personal.join(ACCESS_FILE);
    let io_error = |source| NotGiven::Io {
        file: file.clone(),
        source,
    };
    let _lock = lock_changes(&file).map_err(io_error)?;
    let existing = text_of(&file).map_err(NotGiven::DoesNotLoad)?;
    let text = existing.unwrap_or_else(|| format!("schema_version = {VERSION}\n"));
    let mut entries = entries_in(&file, &text).map_err(NotGiven::DoesNotLoad)?;
    let would_not = || NotGiven::WouldNotReadBack { file: file.clone() };
    let mut document: DocumentMut = text.parse().map_err(|_| would_not())?;
    match work(&mut entries)? {
        Change::None => return Ok(()),
        Change::Add(entry) => add(&mut document, &entry).ok_or_else(would_not)?,
        Change::Remove(gone) => take_out(&mut document, &gone).ok_or_else(would_not)?,
    }
    let text = document.to_string();
    if entries_in(&file, &text).ok().as_ref() != Some(&entries) {
        return Err(would_not());
    }
    atomic::replace(&file, text.as_bytes(), NewFileMode::OwnerOnly).map_err(io_error)
}

/// `None`: its path is not text.
fn add(document: &mut DocumentMut, entry: &Entry) -> Option<()> {
    let mut table = Table::new();
    if let Some(folder) = &entry.folder {
        table["folder"] = toml_edit::value(folder.to_str()?);
    }
    table["collection"] = toml_edit::value(&entry.collection);
    table["environment"] = toml_edit::value(&entry.environment);
    if entry.own_environment {
        table["own_environment"] = toml_edit::value(true);
    }
    let new = || Item::ArrayOfTables(toml_edit::ArrayOfTables::new());
    let written = document.get("access").and_then(Item::as_array);
    if written.is_some_and(Array::is_empty) {
        // With its name, which has the space before its `=`.
        document.remove("access");
    }
    let access = document.entry("access").or_insert_with(new);
    match access {
        Item::ArrayOfTables(all) => {
            table.decor_mut().set_prefix("\n");
            all.push(table);
        }
        Item::Value(all) => all.as_array_mut()?.push(table.into_inline_table()),
        Item::None | Item::Table(_) => return None,
    }
    Some(())
}

/// Takes out the ones that `gone` says, each with the comment that is right over it.
fn take_out(document: &mut DocumentMut, gone: &[bool]) -> Option<()> {
    let mut left = String::new();
    match document.get_mut("access")? {
        Item::ArrayOfTables(all) => {
            for at in (0..all.len()).rev() {
                if gone.get(at) != Some(&true) {
                    continue;
                }
                let over = all.get(at)?.decor().prefix();
                let over = over.and_then(|prefix| prefix.as_str()).unwrap_or_default();
                let stays = of_others(over).to_owned();
                all.remove(at);
                match all.get_mut(at) {
                    Some(next) => {
                        let decor = next.decor_mut();
                        let own = decor.prefix().and_then(|prefix| prefix.as_str());
                        let own = format!("{stays}{}", own.unwrap_or_default());
                        decor.set_prefix(own);
                    }
                    None => left = format!("{stays}{left}"),
                }
            }
            if all.is_empty() {
                document.remove("access");
            }
        }
        Item::Value(all) => {
            let all = all.as_array_mut()?;
            for at in (0..all.len()).rev() {
                if gone.get(at) == Some(&true) {
                    all.remove(at);
                }
            }
        }
        Item::None | Item::Table(_) => return None,
    }
    if !left.is_empty() {
        let last = document.trailing().as_str().unwrap_or_default();
        let last = format!("{left}{last}");
        document.set_trailing(last);
    }
    Some(())
}

/// What of the comments `over` an entry is not of it: all before the last empty line, when there is
/// something.
fn of_others(over: &str) -> &str {
    let mut at = 0;
    let mut stays = 0;
    for line in over.split_inclusive('\n') {
        at += line.len();
        if line.trim().is_empty() {
            stays = at;
        }
    }
    let stays = &over[..stays];
    if stays.trim().is_empty() { "" } else { stays }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "[[access]]\ncollection = \"a\"\nenvironment = \"dev\"\n";
    const SECOND: &str =
        "[[access]]\nfolder = '/x'\ncollection = \"b\" # why\nenvironment = \"e\"\n";

    fn entry(collection: &str) -> Entry {
        Entry {
            folder: None,
            collection: collection.to_owned(),
            environment: "dev".to_owned(),
            own_environment: false,
        }
    }

    fn after(text: &str, work: impl FnOnce(&mut DocumentMut) -> Option<()>) -> String {
        let mut document = text.parse().unwrap();
        work(&mut document).unwrap();
        document.to_string()
    }

    #[test]
    fn what_is_added_goes_last_and_changes_nothing_else() {
        let new = "\n[[access]]\ncollection = \"new\"\nenvironment = \"dev\"\n";
        let first = "schema_version = 1\n";
        for before in [
            first.to_owned(),
            format!("# Ours.\n{first}\n# The shop.\n{FIRST}\n{SECOND}"),
        ] {
            let text = after(&before, |it| add(it, &entry("new")));
            assert_eq!(text, format!("{before}{new}"));
        }
        let text = after(&format!("{first}access = []\n"), |it| {
            add(it, &entry("new"))
        });
        assert_eq!(text, format!("{first}{new}"));
        let text = after(&format!("{first}{}", FIRST.trim_end()), |it| {
            add(it, &entry("new"))
        });
        assert_eq!(text, format!("{first}{FIRST}{new}"));
        let one = "{ collection = \"a\", environment = \"dev\" }";
        let text = after(&format!("{first}access = [{one}]\n"), |it| {
            add(it, &entry("new"))
        });
        let new = one.replace("\"a\"", "\"new\"");
        assert_eq!(text, format!("{first}access = [{one}, {new}]\n"));
    }

    #[test]
    fn what_is_taken_out_takes_only_the_comment_over_it() {
        let top = "# Ours.\nschema_version = 1\n";
        let whole = format!("{top}\n# Of all.\n\n# The shop.\n{FIRST}\n# Of b.\n{SECOND}# End.\n");
        for (gone, left) in [
            (
                [true, false],
                format!("{top}\n# Of all.\n\n\n# Of b.\n{SECOND}# End.\n"),
            ),
            (
                [false, true],
                format!("{top}\n# Of all.\n\n# The shop.\n{FIRST}# End.\n"),
            ),
            ([true, true], format!("{top}\n# Of all.\n\n# End.\n")),
        ] {
            assert_eq!(after(&whole, |it| take_out(it, &gone)), left, "{gone:?}");
        }
        let a = "{ collection = \"a\", environment = \"dev\" }";
        let b = a.replace("\"a\"", "\"b\"");
        let text = after(&format!("access = [{a}, {b}]\n"), |it| {
            take_out(it, &[false, true])
        });
        assert_eq!(text, format!("access = [{a}]\n"));
    }
}
