//! Goes to anything by writing part of it: requests, folders and environments by their name, their
//! method, their address or the folders they are in, the last ones that were used first; and what
//! requests and folders have written inside (`inside`).
//!
//! What it looks in is made once, from what was already read of the files, and each search only
//! compares texts: it answers as somebody types, whatever they have. Nothing here reads a secret,
//! and what looks to be one, written in a file, is neither found nor shown.

mod inside;
mod last_used;

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::collections::{Collections, Defaults, Folder, RequestEntry};
use crate::environments::Environments;
use crate::folders::All;
use crate::known_secrets::HIDDEN;
use crate::secrets::Hiding;
use inside::Inside;
pub use inside::{Part, Place};
pub use last_used::LastUsed;

/// The most that a search gives: more than anybody reads, and less than a page takes long to draw.
const MOST: usize = 100;

/// What is found, by its id among all the open folders.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Target {
    Request(String),
    /// A folder, a collection, or a whole folder of a team.
    Folder(String),
    Environment(String),
}

/// What people see of one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub target: Target,
    pub name: String,
    /// The names of the folders that it is in, the outermost first. A team's folder is one.
    pub above: Vec<String>,
    /// Of a request that loads.
    pub sends: Option<Sends>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sends {
    pub method: String,
    /// With its folder's `base_url`, when that is what it goes after. Without what may be secret.
    pub address: String,
}

/// What a search finds, the best first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found<T> {
    pub first: Vec<T>,
    /// With those that are not in `first`.
    pub total: usize,
}

impl<T> Found<T> {
    fn none() -> Self {
        Self {
            first: Vec::new(),
            total: 0,
        }
    }
}

struct Entry {
    seen: Seen,
    /// Lower case.
    name: String,
    /// All that it is found by, lower case.
    text: String,
}

/// Everything that can be gone to, as its files were when they were read.
pub struct Finder {
    /// The person's folder.
    personal: PathBuf,
    requests: All<Collections>,
    /// The folders and the requests, in the order of the tree.
    in_tree: Vec<Entry>,
    environments: Vec<Entry>,
    /// Each with its place in `in_tree`. Made the first time that something is looked for inside:
    /// most times nothing is.
    inside: OnceLock<Vec<(usize, Inside)>>,
}

impl Finder {
    /// Of the person whose folder is `personal`. It has no environment until it is given them.
    pub fn new(personal: &Path, requests: All<Collections>) -> Self {
        Self {
            personal: personal.to_path_buf(),
            in_tree: in_tree(&requests),
            requests,
            environments: Vec::new(),
            inside: OnceLock::new(),
        }
    }

    /// Goes on with the requests as they are now.
    pub fn set_requests(&mut self, requests: All<Collections>) {
        self.in_tree = in_tree(&requests);
        self.requests = requests;
        self.inside = OnceLock::new();
    }

    /// The same for the environments.
    pub fn set_environments(&mut self, environments: &All<Environments>) {
        let of = |all: &Environments, above: &[String], id: &dyn Fn(&str) -> String| {
            let each = all.environments.iter().map(|environment| {
                Entry::new(Seen {
                    target: Target::Environment(id(&environment.id)),
                    name: environment.name().to_owned(),
                    above: above.to_vec(),
                    sends: None,
                })
            });
            each.collect::<Vec<_>>()
        };
        self.environments = of(&environments.own, &[], &str::to_owned);
        for (team, all) in &environments.teams {
            let theirs = of(all, &[team.name()], &|id| team.id_of(id));
            self.environments.extend(theirs);
        }
    }

    /// What has every word of `text`. First, the `last_used`, each before those that were used
    /// longer ago, and then those whose name is more like it. With no words, all there is.
    pub fn by_name(&self, text: &str, last_used: &[Target]) -> Found<Seen> {
        let text = text.trim().to_lowercase();
        let words: Vec<&str> = text.split_whitespace().collect();
        let used = places(last_used);
        let mut found: Vec<_> = self
            .in_tree
            .iter()
            .chain(&self.environments)
            .enumerate()
            .filter(|(_, entry)| words.iter().all(|word| entry.text.contains(word)))
            .map(|(at, entry)| {
                let used = used.get(&entry.seen.target).copied().unwrap_or(usize::MAX);
                let unlike = Reverse(likeness(&entry.name, &text, &words));
                ((used, unlike, at), &entry.seen)
            })
            .collect();
        found.sort_unstable_by_key(|(place, _)| *place);
        Found {
            first: found
                .iter()
                .take(MOST)
                .map(|(_, seen)| (*seen).clone())
                .collect(),
            total: found.len(),
        }
    }

    /// The requests and the folders that have `text` written inside, as it is but for its case,
    /// and where. First the `last_used`. With no text, none.
    pub fn inside(&self, text: &str, last_used: &[Target]) -> Found<(Seen, Place)> {
        let text = text.trim().to_lowercase();
        if text.is_empty() {
            return Found::none();
        }
        let used = places(last_used);
        let mut found: Vec<_> = self
            .all_inside()
            .iter()
            .filter(|(_, inside)| inside.has(&text))
            .map(|(at, inside)| {
                let used = used.get(&inside.target).copied().unwrap_or(usize::MAX);
                (used, *at, inside)
            })
            .collect();
        found.sort_unstable_by_key(|(used, at, _)| (*used, *at));
        let seen = |(_, at, inside): &(usize, usize, &Inside)| {
            Some((self.in_tree[*at].seen.clone(), inside.place(&text)?))
        };
        Found {
            first: found.iter().take(MOST).filter_map(seen).collect(),
            total: found.len(),
        }
    }

    fn all_inside(&self) -> &[(usize, Inside)] {
        self.inside.get_or_init(|| {
            let entries = self.in_tree.iter().enumerate();
            let at: HashMap<&Target, usize> = entries
                .map(|(at, entry)| (&entry.seen.target, at))
                .collect();
            let all = inside::read(&self.personal, &self.requests).into_iter();
            all.filter_map(|inside| Some((*at.get(&inside.target)?, inside)))
                .collect()
        })
    }
}

/// Where each one is in the list of the last used: with the newest at 0.
fn places(last_used: &[Target]) -> HashMap<&Target, usize> {
    let mut places = HashMap::new();
    for (at, target) in last_used.iter().enumerate() {
        places.entry(target).or_insert(at);
    }
    places
}

fn in_tree(requests: &All<Collections>) -> Vec<Entry> {
    let mut entries = Vec::new();
    for folder in &requests.own.collections {
        add_folder(folder, &Above::default(), &str::to_owned, &mut entries);
    }
    for (team, collections) in &requests.teams {
        entries.push(Entry::new(Seen {
            target: Target::Folder(team.id()),
            name: team.name(),
            above: Vec::new(),
            sends: None,
        }));
        let above = Above {
            names: vec![team.name()],
            base_url: None,
        };
        for folder in &collections.collections {
            add_folder(folder, &above, &|id| team.id_of(id), &mut entries);
        }
    }
    entries
}

/// What the folders above something give to what is known of it.
#[derive(Clone, Default)]
struct Above {
    names: Vec<String>,
    base_url: Option<String>,
}

/// Adds `folder` and all that is in it, in the order of the tree.
fn add_folder(
    folder: &Folder,
    above: &Above,
    id: &dyn Fn(&str) -> String,
    entries: &mut Vec<Entry>,
) {
    entries.push(Entry::new(Seen {
        target: Target::Folder(id(&folder.id)),
        name: folder.name().to_owned(),
        above: above.names.clone(),
        sends: None,
    }));
    let mut inside = above.clone();
    inside.names.push(folder.name().to_owned());
    if let Defaults::Loaded { says, .. } = &folder.defaults
        && says.base_url.is_some()
    {
        inside.base_url.clone_from(&says.base_url);
    }
    for folder in &folder.folders {
        add_folder(folder, &inside, id, entries);
    }
    let requests = folder.requests.iter();
    entries.extend(requests.map(|request| {
        Entry::new(Seen {
            target: Target::Request(id(&request.id)),
            name: request.name().to_owned(),
            above: inside.names.clone(),
            sends: sends(request, inside.base_url.as_deref()),
        })
    }));
}

fn sends(request: &RequestEntry, base_url: Option<&str>) -> Option<Sends> {
    let says = request.content.as_ref().ok()?;
    let base_url = base_url.filter(|_| says.url.starts_with('/'));
    let address = format!("{}{}", base_url.unwrap_or_default(), says.url);
    Some(Sends {
        method: says.method.clone(),
        address: Hiding::new(HIDDEN).address(&address),
    })
}

impl Entry {
    fn new(seen: Seen) -> Self {
        let sends = seen.sends.iter();
        let sends = sends.flat_map(|sends| [&sends.method, &sends.address]);
        let texts: Vec<&str> = seen
            .above
            .iter()
            .chain([&seen.name])
            .chain(sends)
            .map(String::as_str)
            .collect();
        Self {
            name: seen.name.to_lowercase(),
            // A line each: no word goes from one to the next.
            text: texts.join("\n").to_lowercase(),
            seen,
        }
    }
}

/// How much a name is like what is written. The later, the more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Likeness {
    /// It is found by something else: its address, its folders…
    Elsewhere,
    HasThem,
    /// Each of the words starts one of the name's.
    StartsWords,
    Starts,
    Same,
}

fn likeness(name: &str, text: &str, words: &[&str]) -> Likeness {
    let starts_a_word = |word: &&str| {
        name.match_indices(*word).any(|(at, _)| {
            let before = name[..at].chars().next_back();
            before.is_none_or(|before| !before.is_alphanumeric())
        })
    };
    if name == text {
        Likeness::Same
    } else if name.starts_with(text) {
        Likeness::Starts
    } else if words.iter().all(starts_a_word) {
        Likeness::StartsWords
    } else if words.iter().all(|word| name.contains(word)) {
        Likeness::HasThem
    } else {
        Likeness::Elsewhere
    }
}

#[cfg(test)]
mod tests;
