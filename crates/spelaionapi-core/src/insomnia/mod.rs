//! Insomnia's exports, of the format 4 and of the format 5, as ours (API-114): its collections
//! and its environments. They are read into what `importing` has for every program, and what is
//! a secret is decided where Postman's are. A script is never run, and a file that a request
//! names is not looked for.
//!
//! - `version_4`: a list of all there is, each with what it is in.
//! - `version_5`: a collection as a tree, in YAML.
//! - `items`: a folder and a request, which both have.
//! - `environments`: the variables of each environment.
//! - `templates`: what is between braces.

mod environments;
mod items;
mod templates;
#[cfg(test)]
mod tests;
mod version_4;
mod version_5;

use std::collections::BTreeSet;

use serde_json::Value;

use crate::importing::{Folder, Headers, Language, Named, Sequence, Theirs, Variables, Wins};
use crate::postman::{LARGEST, LeftOut, NotPostman, What, name_of};

pub(crate) const LANGUAGE: Language = Language {
    pieces: templates::pieces,
    is_asked: |_| false,
    headers: Headers::All,
    wins: Wins::Authorization,
    path_as_it_is: false,
    sequence: Sequence::Together,
};

/// Whether `says` is one of its files.
pub(crate) fn is_one(says: &Value) -> bool {
    version_4::is_one(says) || version_5::is_one(says)
}

/// A workspace: a collection, or environments that every collection can use.
#[derive(Default)]
struct Workspace {
    /// It has requests, or could.
    collection: Folder,
    is_of_all: bool,
    base: Variables,
    environments: Named<Variables>,
    /// Nothing of it is here.
    is_left_out: bool,
}

/// What some files have, each collection apart: none of them sees the variables of another.
pub(crate) fn read(files: &[Value]) -> Result<Vec<Theirs>, NotPostman> {
    let mut all = Vec::new();
    for says in files {
        if version_4::is_one(says) {
            all.extend(version_4::read(says)?);
        } else {
            all.push(version_5::read(says)?);
        }
    }
    let (of_all, mut own): (Vec<_>, Vec<_>) = all.into_iter().partition(|one| one.is_of_all);
    if own.iter().all(|one| one.is_left_out) {
        own.extend(of_all);
        return Ok(own.into_iter().map(alone).collect());
    }
    // Each collection has all of them, and each of its environments what they have in none.
    let letters = of_all.iter().map(Workspace::letters).sum::<u64>();
    let in_none = of_all
        .iter()
        .map(|one| one.base.letters() as u64)
        .sum::<u64>();
    let many = of_all
        .iter()
        .map(|one| one.environments.len())
        .sum::<usize>();
    let environments = own.iter().map(|one| (one.environments.len() + many) as u64);
    if letters.saturating_mul(own.len() as u64) > LARGEST
        || in_none.saturating_mul(environments.sum()) > LARGEST * 2
    {
        return Err(NotPostman::TooLarge);
    }
    let mut found: Vec<Theirs> = own.into_iter().map(|one| with(one, &of_all)).collect();
    // What is left out of those is said once.
    if let Some(first) = found.first_mut() {
        for one in of_all {
            first.left_out.extend(alone(one).left_out);
        }
    }
    Ok(found)
}

impl Workspace {
    fn letters(&self) -> u64 {
        let all = self.environments.iter().map(|(_, own)| own);
        let all = [&self.base].into_iter().chain(all);
        let letters: usize = all.map(Variables::letters).sum();
        (letters + self.environments.len() * 64) as u64
    }
}

/// A workspace with no collection.
fn alone(one: Workspace) -> Theirs {
    let name = one.collection.name.clone();
    let left_out = |what: What| LeftOut {
        place: vec![name_of(Some(&name.as_str().into()))],
        what,
    };
    let left_out = one
        .collection
        .says
        .left_out
        .into_iter()
        .map(left_out)
        .collect();
    let mut environments = one.environments;
    if environments.is_empty() && !one.base.all.is_empty() {
        environments.push((name, Variables::default()));
    }
    Theirs {
        base: one.base,
        environments,
        left_out,
        ..Theirs::default()
    }
}

/// A collection, with the environments that are of all of them: what it says itself wins.
fn with(one: Workspace, of_all: &[Workspace]) -> Theirs {
    if one.is_left_out {
        return alone(one);
    }
    let mut environments = one.environments;
    let names: BTreeSet<String> = environments.iter().map(|(name, _)| name.clone()).collect();
    let own: BTreeSet<String> = one.base.all.iter().map(|own| own.name.clone()).collect();
    let mut base = Variables::default();
    // The names that are the ones of all here too, and those that are another here.
    let (mut shared, mut instead) = (BTreeSet::new(), BTreeSet::new());
    let mut share = |variables: &Variables| {
        for name in variables.all.iter().map(|one| &one.name) {
            let names = if own.contains(name) {
                &mut instead
            } else {
                &mut shared
            };
            names.insert(name.clone());
        }
    };
    for all in of_all {
        share(&all.base);
        base.extend(all.base.clone());
        for (name, variables) in &all.environments {
            let name = if names.contains(name) {
                format!("{name} ({})", all.collection.name)
            } else {
                name.clone()
            };
            share(variables);
            let mut variables = variables.clone();
            variables.all.retain(|other| !own.contains(&other.name));
            environments.push((name, variables));
        }
    }
    base.extend(one.base);
    Theirs {
        collections: vec![one.collection],
        base,
        environments,
        shared,
        instead,
        in_common: of_all.iter().map(|one| one.environments.len()).sum(),
        left_out: Vec::new(),
    }
}
