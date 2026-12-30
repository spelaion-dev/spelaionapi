//! What other programs have, as ours: which one each file is of, and what every one of them
//! needs (API-114). Postman's files are read in `postman`, and those of the others each in a
//! folder with its name. What the others have is said as Postman says it and read there, so one
//! place alone decides what is a secret; an OpenAPI is read in `openapi`, whole.
//!
//! - `yaml`: a YAML that comes from anybody, with a limit to what it grows to.
//! - `levels`: folders and requests, with what each gives to what is in it.
//! - `order`: in which order each program shows them.
//! - `scopes`: the variables that only a folder or a request has.
//! - `flat`: a variable with others inside.
//! - `json`: a JSON with comments.

mod flat;
mod json;
mod levels;
mod order;
mod scopes;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod yaml;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

pub(crate) use flat::Flat;
pub(crate) use json::{without_comments, without_last_commas};
pub(crate) use levels::{
    Body, Common, DEEPEST, Folder, Headers, Language, Part, Request, Row, Theirs, Who, Written,
};
pub(crate) use order::{Key, Sequence};
pub(crate) use scopes::{INSIDE, Named, Piece, Variable, Variables};

use crate::openapi::{Choices, Described};
use crate::postman::{Import, Kind, NotPostman, NotRead, kind_in, put_together, read_file};
use crate::{bruno, hoppscotch, insomnia, openapi, yaak};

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
}

/// What some files have, still in no file of ours.
pub struct ReadFiles {
    pub import: Import,
    /// When one of them is an OpenAPI.
    pub described: Option<Described>,
}

/// Reads some files of any of these programs, the folders of Bruno's collections, and some
/// OpenAPI as `choices` says, together. Nothing is written, and nothing that they name
/// is read unless `choices` has it.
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

impl Files {
    /// What `text` says, which is in the file `path`.
    fn add(
        &mut self,
        text: &str,
        path: Option<&Path>,
        choices: &Choices,
    ) -> Result<(), NotPostman> {
        let text = text.trim_start_matches('\u{feff}');
        let is_json = text.trim_start().starts_with(['{', '[']);
        let says: Value = if is_json {
            serde_json::from_str(text).map_err(|error| NotPostman::NotJson {
                // Its place, and not what is there: it may be a secret.
                detail: format!("line {}, column {}", error.line(), error.column()),
            })?
        } else {
            yaml::read(text).map_err(|detail| NotPostman::NotYaml { detail })?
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
        let insomnia = insomnia::read(&self.insomnia)?.into_iter();
        let insomnia = insomnia.map(|theirs| (theirs, insomnia::LANGUAGE));
        let bruno = self
            .bruno
            .into_iter()
            .map(|theirs| (theirs, bruno::LANGUAGE));
        let yaak = yaak::read(&self.yaak)?.into_iter();
        let yaak = yaak.map(|theirs| (theirs, yaak::LANGUAGE));
        let hoppscotch = hoppscotch::read(&self.hoppscotch)?.into_iter();
        let hoppscotch = hoppscotch.map(|theirs| (theirs, hoppscotch::LANGUAGE));
        let theirs = insomnia.chain(bruno).chain(yaak).chain(hoppscotch);
        for (theirs, language) in theirs {
            all.push(levels::import(theirs, language)?);
        }
        all.extend(self.openapi);
        Ok(ReadFiles {
            import: joined(all),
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
