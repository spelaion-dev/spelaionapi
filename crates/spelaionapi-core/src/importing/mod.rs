//! What other programs have, as ours: which one each file is of, and what every one of them
//! needs (API-114). Postman's files are read in `postman`, and those of the others each in a
//! folder with its name: what a browser saves of a page's traffic in `har`, and the files of
//! requests of VS Code and of JetBrains in `http_files`. What all but an OpenAPI have is said as
//! Postman says it and read there, so one place alone decides what is a secret; of what a browser
//! sent, `har` finds more. An OpenAPI is read in `openapi`, whole.
//!
//! - `commands`: a text with many cURL commands.
//! - `items`: a request as Postman says it, for the ones that are a request and little more.
//! - `yaml`: a YAML that comes from anybody, with a limit to what it grows to.
//! - `levels`: folders and requests, with what each gives to what is in it.
//! - `order`: in which order each program shows them.
//! - `scopes`: the variables that only a folder or a request has.
//! - `shared`: what is a secret, for some collections that have the same environments.
//! - `flat`: a variable with others inside.
//! - `json`: a JSON with comments.

mod commands;
mod flat;
mod items;
mod json;
mod levels;
mod order;
mod scopes;
mod shared;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod yaml;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::Path;

use serde_json::Value;

pub(crate) use commands::not_in_it;
pub(crate) use flat::Flat;
pub(crate) use items::{item_of, title_of};
pub(crate) use json::{without_comments, without_last_commas};
pub(crate) use levels::{
    Body, Common, DEEPEST, Folder, Headers, Language, Part, Request, Row, Theirs, Who, Wins,
    Written,
};
pub(crate) use order::{Key, Sequence};
pub(crate) use scopes::{INSIDE, Named, Piece, Variable, Variables};

use crate::curl::{Shell, Whose};
pub use crate::har::Kind as SentKind;
use crate::har::Recorded;
use crate::openapi::{Choices, Described};
use crate::postman::{Import, Kind, NotPostman, NotRead, kind_in, put_together, read_file};
use crate::{bruno, har, hoppscotch, http_files, insomnia, openapi, yaak};

/// The most requests that are read of a HAR, of a file of requests or of a list of commands. Each
/// one is a file here, and a row in a window.
pub(crate) const MOST: usize = 5_000;

/// What has been read of each program, still apart.
#[derive(Default)]
struct Files {
    collections: Vec<Value>,
    environments: Vec<Value>,
    insomnia: Vec<Value>,
    bruno: Vec<Theirs>,
    yaak: Vec<Value>,
    hoppscotch: Vec<Value>,
    openapi: Vec<Import>,
    described: Option<Described>,
    /// Files of requests, and lists of commands.
    requests: Vec<Import>,
    recorded: Vec<Recorded>,
}

/// What some files have, still in no file of ours. It has their secrets, but for those of what a
/// browser sent, which are not kept: it has no `Debug`.
pub struct ReadFiles {
    /// All that arrives whatever is chosen, still apart.
    whole: Vec<Import>,
    recorded: Vec<Recorded>,
    /// When one of them is an OpenAPI.
    pub described: Option<Described>,
}

/// A request that a browser sent, for the person to say whether it arrives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub method: String,
    /// The path of its address, with no secret.
    pub name: String,
    pub server: String,
    pub kind: SentKind,
    /// Whether it arrives when nobody says another thing.
    pub is_chosen: bool,
}

/// How many secrets were left behind of what was sent to a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forgotten {
    pub server: String,
    pub secrets: usize,
}

impl ReadFiles {
    /// What a browser sent, in its order. Each one is chosen by its place here.
    pub fn sent(&self) -> Vec<Sent> {
        self.recorded.iter().flat_map(Recorded::sent).collect()
    }

    /// What arrives with the requests that are `chosen` of the ones of `sent`.
    pub fn import(&self, chosen: &BTreeSet<usize>) -> Import {
        let recorded = self.each(chosen).map(|(one, chosen)| one.import(&chosen));
        joined(self.whole.iter().cloned().chain(recorded).collect())
    }

    /// The secrets that the `chosen` ones had, whose values are nowhere now.
    pub fn forgotten(&self, chosen: &BTreeSet<usize>) -> Vec<Forgotten> {
        let each = self.each(chosen);
        each.flat_map(|(one, chosen)| one.forgotten(&chosen))
            .collect()
    }

    fn each(&self, chosen: &BTreeSet<usize>) -> impl Iterator<Item = (&Recorded, BTreeSet<usize>)> {
        let mut from = 0;
        self.recorded.iter().map(move |one| {
            let to = from + one.len();
            let own = chosen.range(from..to).map(|at| at - from).collect();
            from = to;
            (one, own)
        })
    }
}

/// Reads some files of any of those programs, the folders of Bruno's collections, and some OpenAPI
/// as `choices` says, together. Nothing is written, nothing is run, and nothing that they name is
/// read unless `choices` has it.
pub fn read_files(files: &[impl AsRef<Path>], choices: &Choices) -> Result<ReadFiles, NotRead> {
    let mut found = Files::default();
    for file in files {
        let file = file.as_ref();
        let read = match bruno::folder_of(file) {
            Some(folder) => bruno::read_folder(&folder).map(|own| found.bruno.push(own)),
            // Its collection is what says it.
            None if bruno::is_a_part(file) => Err(NotPostman::Neither),
            None => read_file(file).and_then(|text| found.add(&text, Some(file), choices)),
        };
        read.map_err(|problem| NotRead {
            file: file.display().to_string(),
            problem,
        })?;
    }
    let first = files
        .first()
        .map(|file| file.as_ref().display().to_string());
    found.together().map_err(|problem| NotRead {
        file: first.unwrap_or_default(),
        problem,
    })
}

/// Reads a text that somebody pasted, when it has more than one cURL command.
pub fn read_commands(text: &str, shell: Option<Shell>) -> Result<Option<ReadFiles>, NotPostman> {
    let import = commands::read("cURL", text, Whose::from(shell), 2)?;
    Ok(import.map(|import| ReadFiles {
        whole: vec![import],
        recorded: Vec::new(),
        described: None,
    }))
}

/// Whether `path` ends in one of these, in capitals or not.
fn ends_in(path: Option<&Path>, all: &[&str]) -> bool {
    let own = path.and_then(Path::extension).and_then(OsStr::to_str);
    own.is_some_and(|own| all.iter().any(|one| own.eq_ignore_ascii_case(one)))
}

/// Whose commands the file `path` has, when what it ends in says it.
fn whose(path: Option<&Path>) -> Whose {
    let of = [
        (Shell::Cmd, ["bat", "cmd"].as_slice()),
        (Shell::PowerShell, &["ps1"]),
        (Shell::Bash, &["sh", "bash", "zsh"]),
    ];
    let mut of = of.into_iter();
    of.find_map(|(shell, ends)| ends_in(path, ends).then_some(Whose::Likely(shell)))
        .unwrap_or(Whose::Unknown)
}

impl Files {
    /// What `text` says, which is in the file `path`.
    fn add(
        &mut self,
        text: &str,
        path: Option<&Path>,
        choices: &Choices,
    ) -> Result<(), NotPostman> {
        let text = text.trim_start_matches('\u{feff}');
        let title = path.and_then(Path::file_stem).unwrap_or_default();
        let title = title.to_string_lossy();
        if ends_in(path, &["http", "rest"]) {
            self.requests.push(http_files::read(&title, text)?);
            return Ok(());
        }
        let is_json = text.trim_start().starts_with(['{', '[']);
        let says: Value = if is_json {
            serde_json::from_str(text).map_err(|error| NotPostman::NotJson {
                // Its place, and not what is there: it may be a secret.
                detail: format!("line {}, column {}", error.line(), error.column()),
            })?
        } else {
            let read: Result<Value, String> = yaml::read(text);
            // A command can be read as a YAML too, and one that is of a program can have commands
            // in what it tells people.
            let is_of_a_program = read.as_ref().is_ok_and(|says| {
                insomnia::is_one(says)
                    || bruno::is_one(says)
                    || openapi::is_one(says)
                    || yaak::is_one(says)
                    || hoppscotch::is_one(says)
            });
            if !is_of_a_program
                && !ends_in(path, &["yaml", "yml"])
                && let Some(import) = commands::read(&title, text, whose(path), 1)?
            {
                self.requests.push(import);
                return Ok(());
            }
            read.map_err(|detail| NotPostman::NotYaml { detail })?
        };
        if insomnia::is_one(&says) {
            self.insomnia.push(says);
        } else if bruno::is_one(&says) {
            self.bruno.push(bruno::read_whole(&says)?);
        } else if openapi::is_one(&says) {
            // It is read again: there, its fields are in their order.
            drop(says);
            let (import, described) = openapi::read(openapi::parsed(text)?, path, choices)?;
            self.openapi.push(import);
            let files = &mut self.described.get_or_insert_default().files;
            files.extend(described.files);
            files.sort();
            files.dedup();
        } else if yaak::is_one(&says) {
            self.yaak.push(says);
        } else if hoppscotch::is_one(&says) {
            self.hoppscotch.push(says);
        } else if har::is_one(&says) {
            self.recorded.push(Recorded::read(&title, &says)?);
        } else {
            match kind_in(says)? {
                Kind::Collection(says) => self.collections.push(says),
                Kind::Environment(says) => self.environments.push(says),
            }
        }
        Ok(())
    }

    fn together(self) -> Result<ReadFiles, NotPostman> {
        let mut all = Vec::new();
        if !self.collections.is_empty() || !self.environments.is_empty() {
            all.push(put_together(&self.collections, &self.environments)?);
        }
        let hoppscotch = hoppscotch::read(&self.hoppscotch)?;
        for (theirs, language) in [
            (insomnia::read(&self.insomnia)?, insomnia::LANGUAGE),
            (self.bruno, bruno::LANGUAGE),
            (yaak::read(&self.yaak)?, yaak::LANGUAGE),
            (hoppscotch.into_iter().collect(), hoppscotch::LANGUAGE),
        ] {
            all.extend(shared::import(theirs, language)?);
        }
        all.extend(self.openapi);
        all.extend(self.requests);
        Ok(ReadFiles {
            whole: all,
            recorded: self.recorded,
            described: self.described,
        })
    }
}

/// All of it as one. Two environments that have the same name, of two collections, say which
/// one each is of.
fn joined(all: Vec<Import>) -> Import {
    let mut times: BTreeMap<String, usize> = BTreeMap::new();
    for one in &all {
        let names: BTreeSet<&String> = one.environments.iter().map(|one| &one.name).collect();
        for name in names {
            *times.entry(name.clone()).or_default() += 1;
        }
    }
    let mut whole = Import {
        collections: Vec::new(),
        environments: Vec::new(),
        left_out: Vec::new(),
        no_value: Vec::new(),
    };
    for mut one in all {
        let of = one.collections.first().map(|first| first.name.clone());
        for environment in &mut one.environments {
            let is_again = times.get(&environment.name).is_some_and(|times| *times > 1);
            if let Some(of) = of
                .as_ref()
                .filter(|of| is_again && **of != environment.name)
            {
                environment.name = format!("{} ({of})", environment.name);
            }
        }
        whole.collections.append(&mut one.collections);
        whole.environments.append(&mut one.environments);
        whole.left_out.append(&mut one.left_out);
        whole.no_value.append(&mut one.no_value);
    }
    whole
}
