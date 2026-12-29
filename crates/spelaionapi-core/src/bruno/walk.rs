//! The folder of a collection, which comes from anybody: how much of it is read has a limit,
//! and a link in it is not followed.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::environments::Environment;
use super::items::{self, Item};
use super::{bru, from_bru, from_yaml};
use crate::importing::{DEEPEST, Folder, Theirs, yaml};
use crate::postman::{LARGEST, NotPostman, What, for_people, list, read_file, text_of};

/// Files and folders, all that there are in it. More are no collection that somebody wrote.
const MOST_FILES: usize = if cfg!(test) { 200 } else { 50_000 };

/// What says that a folder is a collection.
const ROOTS: [&str; 4] = [
    "opencollection.yml",
    "opencollection.yaml",
    "bruno.json",
    "collection.bru",
];

/// The folder that `file` is, or that it is the main file of.
pub(crate) fn folder_of(file: &Path) -> Option<PathBuf> {
    if file.is_dir() {
        return Some(file.to_path_buf());
    }
    let name = file.file_name()?.to_str()?;
    let is_root = ROOTS.iter().any(|root| name.eq_ignore_ascii_case(root));
    let folder = file.parent().filter(|_| is_root && file.is_file())?;
    Some(if folder.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        folder.to_path_buf()
    })
}

/// Whether `file` is one of those of a collection, which says little alone.
pub(crate) fn is_a_part(file: &Path) -> bool {
    file.extension()
        .is_some_and(|own| own.eq_ignore_ascii_case("bru"))
}

/// Whether there is a file at `path`, and not a link to one.
fn is_its_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|one| one.is_file())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Bru,
    Yaml,
}

impl Format {
    fn is_of(self, extension: &str) -> bool {
        match self {
            Self::Bru => extension == "bru",
            Self::Yaml => matches!(extension, "yml" | "yaml"),
        }
    }
}

struct Walk {
    format: Format,
    /// What the collection does not have as its own, by its path in it.
    ignored: BTreeSet<String>,
    files: usize,
    bytes: u64,
}

struct Entry {
    name: String,
    path: PathBuf,
    is_folder: bool,
    is_file: bool,
}

pub(crate) fn read_folder(folder: &Path) -> Result<Theirs, NotPostman> {
    let name = folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let name = name.unwrap_or_default();
    let there = |name: &str| Some(folder.join(name)).filter(|path| is_its_file(path));
    let mut walk = Walk {
        format: Format::Bru,
        ignored: BTreeSet::new(),
        files: 0,
        bytes: 0,
    };
    let (mut collection, config) = if let Some(file) = there(ROOTS[0]).or_else(|| there(ROOTS[1])) {
        let text = walk.read(&file)?;
        let says = yaml::read(&text).map_err(|detail| NotPostman::NotYaml { detail })?;
        if !from_yaml::is_one(&says) {
            return Err(NotPostman::Neither);
        }
        if !list(&says, "items").is_empty() {
            return from_yaml::read_whole(&says);
        }
        walk.format = Format::Yaml;
        (from_yaml::root(&says, &name)?, says)
    } else if let Some(file) = there(ROOTS[2]) {
        let text = walk.read(&file)?;
        let text = text.trim_start_matches('\u{feff}');
        let says: Value = serde_json::from_str(text).map_err(|error| NotPostman::NotJson {
            detail: format!("line {}, column {}", error.line(), error.column()),
        })?;
        let own = says.get("name").map(text_of).filter(|own| !own.is_empty());
        let name = own.unwrap_or(name);
        let mut found = match there(ROOTS[3]) {
            Some(file) => {
                let file = bru::read(&walk.read(&file)?).ok_or(NotPostman::Neither)?;
                from_bru::folder(&file, &name)?
            }
            None => Folder::default(),
        };
        found.name = name;
        items::of_the_collection(&says, &mut found.says.left_out);
        (found, says)
    } else {
        return Err(NotPostman::Neither);
    };
    let ignored = [
        &config,
        config.pointer("/extensions/bruno").unwrap_or(&Value::Null),
    ];
    let ignored = ignored.into_iter().flat_map(|says| list(says, "ignore"));
    let clean = |own: String| own.replace('\\', "/").trim_matches('/').to_owned();
    walk.ignored = ignored.map(|own| clean(text_of(own))).collect();
    walk.ignored
        .extend(["environments".to_owned(), "mocks".to_owned()]);

    walk.fill(&mut collection, folder, "", 1)?;
    let mut environments = Vec::new();
    if walk.format == Format::Yaml {
        environments = from_yaml::environments(&config)?;
    }
    let inside = folder.join("environments");
    let is_there = std::fs::symlink_metadata(&inside).is_ok_and(|one| one.is_dir());
    if is_there {
        for entry in walk.entries(&inside)? {
            if let Some(own) = walk.environment(&entry, &mut collection)? {
                environments.push(own);
            }
        }
    }
    from_yaml::together(collection, environments)
}

impl Walk {
    /// The text of a file, unless all that has been read is too much.
    fn read(&mut self, file: &Path) -> Result<String, NotPostman> {
        let text = read_file(file)?;
        self.bytes += text.len() as u64;
        if self.bytes > LARGEST {
            return Err(NotPostman::TooLarge);
        }
        Ok(text)
    }

    /// What is in a folder, in order of name. A link is neither a folder nor a file.
    fn entries(&mut self, folder: &Path) -> Result<Vec<Entry>, NotPostman> {
        let unreadable = |error: std::io::Error| NotPostman::Unreadable {
            detail: error.to_string(),
        };
        let mut found = Vec::new();
        for entry in std::fs::read_dir(folder).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            self.files += 1;
            if self.files > MOST_FILES {
                return Err(NotPostman::TooMany);
            }
            let kind = entry.file_type().map_err(unreadable)?;
            found.push(Entry {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: entry.path(),
                is_folder: kind.is_dir(),
                is_file: kind.is_file(),
            });
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(found)
    }

    /// The name of a file of a collection, without its extension.
    fn own_name(&self, entry: &Entry) -> Option<String> {
        let (name, extension) = entry.name.rsplit_once('.')?;
        let is_own = self.format.is_of(&extension.to_lowercase());
        is_own.then(|| name.to_owned())
    }

    /// Whether what is at `path`, from the collection, is not of it.
    fn is_ignored(&self, path: &str) -> bool {
        let last = path.rsplit('/').next().unwrap_or(path);
        matches!(last, ".git" | "node_modules") || self.ignored.contains(path)
    }

    fn fill(
        &mut self,
        to: &mut Folder,
        folder: &Path,
        path: &str,
        depth: usize,
    ) -> Result<(), NotPostman> {
        for entry in self.entries(folder)? {
            let path = if path.is_empty() {
                entry.name.clone()
            } else {
                format!("{path}/{}", entry.name)
            };
            if self.is_ignored(&path) {
                continue;
            }
            let shown = for_people(&entry.name);
            if entry.is_folder {
                if depth > DEEPEST {
                    to.says.left_out.push(What::NotRead(shown));
                    continue;
                }
                self.folder(to, &entry, &path, depth)?;
                continue;
            }
            let Some(name) = self.own_name(&entry) else {
                // A link to a folder could have requests.
                if !entry.is_file && entry.path.is_dir() {
                    to.says.left_out.push(What::NotRead(shown));
                }
                continue;
            };
            let is_root = depth == 1
                && ROOTS
                    .iter()
                    .any(|root| entry.name.eq_ignore_ascii_case(root));
            if is_root || name.eq_ignore_ascii_case("folder") {
                continue;
            }
            match self.request(&entry, &name)? {
                Some(Item::Request(request)) => to.requests.push(*request),
                Some(Item::Other(name, what)) => to.others.push((name, what)),
                None => to.says.left_out.push(What::NotRead(shown)),
            }
        }
        Ok(())
    }

    fn folder(
        &mut self,
        to: &mut Folder,
        entry: &Entry,
        path: &str,
        depth: usize,
    ) -> Result<(), NotPostman> {
        let names: &[&str] = match self.format {
            Format::Bru => &["folder.bru"],
            Format::Yaml => &["folder.yml", "folder.yaml"],
        };
        let files = names.iter().map(|name| (*name, entry.path.join(name)));
        let own = files.into_iter().find(|(_, path)| is_its_file(path));
        let mut next = Folder {
            name: entry.name.clone(),
            ..Folder::default()
        };
        if let Some((name, file)) = &own {
            let read = match self.text(file)? {
                Some(text) => match self.format {
                    Format::Bru => bru::read(&text).map(|own| from_bru::folder(&own, &entry.name)),
                    Format::Yaml => {
                        let own = yaml::read(&text).ok().filter(Value::is_object);
                        own.map(|own| from_yaml::folder(&own, &entry.name))
                    }
                },
                None => None,
            };
            match read {
                Some(read) => next = read?,
                None => next.says.left_out.push(What::NotRead((*name).to_owned())),
            }
        }
        self.fill(&mut next, &entry.path, path, depth + 1)?;
        let has_any = own.is_some()
            || !next.folders.is_empty()
            || !next.requests.is_empty()
            || !next.others.is_empty()
            || !next.says.left_out.is_empty();
        if has_any {
            to.folders.push(next);
        }
        Ok(())
    }

    /// The text of one of many files: one that cannot be read is told, and stops no other.
    fn text(&mut self, file: &Path) -> Result<Option<String>, NotPostman> {
        match self.read(file) {
            Ok(text) => Ok(Some(text)),
            Err(NotPostman::TooLarge) => Err(NotPostman::TooLarge),
            Err(_) => Ok(None),
        }
    }

    /// `None` when it is not written as one.
    fn request(&mut self, entry: &Entry, name: &str) -> Result<Option<Item>, NotPostman> {
        let text = if entry.is_file {
            self.text(&entry.path)?
        } else {
            None
        };
        let Some(text) = text else {
            return Ok(None);
        };
        match self.format {
            Format::Bru => {
                let own = bru::read(&text);
                own.map(|own| from_bru::request(&own, name)).transpose()
            }
            Format::Yaml => {
                let own = yaml::read(&text).ok().filter(Value::is_object);
                own.map(|own| from_yaml::request(&own, name)).transpose()
            }
        }
    }

    fn environment(
        &mut self,
        entry: &Entry,
        collection: &mut Folder,
    ) -> Result<Option<Environment>, NotPostman> {
        let Some(name) = self.own_name(entry).filter(|_| !entry.is_folder) else {
            return Ok(None);
        };
        let text = if entry.is_file {
            self.text(&entry.path)?
        } else {
            None
        };
        let own = text.and_then(|text| match self.format {
            Format::Bru => bru::read(&text).map(|own| from_bru::environment(&own, &name)),
            Format::Yaml => {
                let own = yaml::read(&text).ok().filter(Value::is_object);
                own.map(|own| from_yaml::environment(&own, &name))
            }
        });
        if own.is_none() {
            let what = What::NotRead(for_people(&entry.name));
            collection.says.left_out.push(what);
        }
        own.transpose()
    }
}
