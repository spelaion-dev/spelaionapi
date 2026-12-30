//! The folder of a collection, which comes from anybody: how much of it is read has a limit,
//! and a link in it is not followed, not even to know what it leads to: with one to another
//! computer, Windows would connect to it.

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

fn is_root(name: &str) -> bool {
    ROOTS.iter().any(|root| name.eq_ignore_ascii_case(root))
}

/// The folder that `file` is, or that it is the main file of. A link to a folder can be one of
/// the person's, who has chosen it, and is followed; one with the name of a collection's file
/// is of the collection, and is not.
pub(crate) fn folder_of(file: &Path) -> Option<PathBuf> {
    let what = Kind::at(file)?;
    let is_root = file
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(is_root);
    match what {
        Kind::Folder => Some(file.to_path_buf()),
        Kind::File | Kind::Link if is_root => {
            let folder = file.parent()?;
            Some(if folder.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                folder.to_path_buf()
            })
        }
        Kind::Link => (!is_a_part(file) && file.is_dir()).then(|| file.to_path_buf()),
        Kind::File | Kind::Other => None,
    }
}

/// Whether `file` is one of those of a collection, which says little alone.
pub(crate) fn is_a_part(file: &Path) -> bool {
    file.extension()
        .is_some_and(|own| own.eq_ignore_ascii_case("bru"))
}

/// What something in a folder is by itself: a link is one, wherever it leads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Folder,
    File,
    Link,
    /// As a pipe, which would wait for somebody to write in it.
    Other,
}

impl Kind {
    fn of(says: std::fs::FileType) -> Self {
        if says.is_symlink() {
            Self::Link
        } else if says.is_dir() {
            Self::Folder
        } else if says.is_file() {
            Self::File
        } else {
            Self::Other
        }
    }

    fn at(path: &Path) -> Option<Self> {
        let says = std::fs::symlink_metadata(path).ok()?;
        Some(Self::of(says.file_type()))
    }
}

/// Whether there is a file at `path`, and not a link to one.
fn is_its_file(path: &Path) -> bool {
    Kind::at(path) == Some(Kind::File)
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
    kind: Kind,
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
    match Kind::at(&inside) {
        Some(Kind::Folder) => {
            for entry in walk.entries(&inside)? {
                if let Some(own) = walk.environment(&entry, &mut collection)? {
                    environments.push(own);
                }
            }
        }
        Some(Kind::Link) => {
            let what = What::NotRead("environments".to_owned());
            collection.says.left_out.push(what);
        }
        Some(Kind::File | Kind::Other) | None => {}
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

    /// What is in a folder, in order of name.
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
            let kind = Kind::of(entry.file_type().map_err(unreadable)?);
            found.push(Entry {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: entry.path(),
                kind,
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
            match entry.kind {
                Kind::Folder if depth <= DEEPEST => {
                    self.folder(to, &entry, &path, depth)?;
                    continue;
                }
                // Any link: whether it has requests is known only by following it.
                Kind::Folder | Kind::Link => {
                    to.says.left_out.push(What::NotRead(shown));
                    continue;
                }
                Kind::File | Kind::Other => {}
            }
            let Some(name) = self.own_name(&entry) else {
                continue;
            };
            let is_main = depth == 1 && is_root(&entry.name);
            if is_main || name.eq_ignore_ascii_case("folder") {
                continue;
            }
            match self.request(&entry, &name)? {
                Some(Item::Request(request)) => to.requests.push(*request),
                Some(Item::Other(name, what, sensitive)) => {
                    to.others.push((name, what));
                    to.says.sensitive.extend(sensitive);
                }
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
        let text = if entry.kind == Kind::File {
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
        if entry.kind == Kind::Link {
            let what = What::NotRead(for_people(&entry.name));
            collection.says.left_out.push(what);
            return Ok(None);
        }
        let own = self.own_name(entry);
        let Some(name) = own.filter(|_| entry.kind != Kind::Folder) else {
            return Ok(None);
        };
        let text = if entry.kind == Kind::File {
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
