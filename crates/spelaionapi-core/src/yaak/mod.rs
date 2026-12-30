//! Yaak's exports as ours (API-115): the workspaces of each one, with their folders, requests
//! and environments. They are read into what `importing` has for every program, and what is a
//! secret is decided where Postman's are. No function of a template is worked out, and a file
//! that a request names is not looked for.
//!
//! - `resources`: some lists of all there is, each thing with the id of what it is in.
//! - `items`: a folder and a request.
//! - `environments`: the variables of each environment, and which one is of what.
//! - `templates`: what is between `${[` and `]}`.

mod environments;
mod items;
mod resources;
mod templates;
#[cfg(test)]
mod tests;

use serde_json::Value;

use crate::importing::{Headers, Language, Sequence, Theirs, Wins};
use crate::postman::NotPostman;

pub(crate) const LANGUAGE: Language = Language {
    pieces: templates::pieces,
    is_asked: |_| false,
    headers: Headers::OfTheNearest,
    wins: Wins::Auth,
    path_as_it_is: false,
    sequence: Sequence::Together,
};

/// Whether `says` is one of its files.
pub(crate) fn is_one(says: &Value) -> bool {
    says.get("yaakSchema").is_some() && says.get("resources").is_some_and(Value::is_object)
}

/// What some files have, each workspace apart: none of them sees the variables of another.
pub(crate) fn read(files: &[Value]) -> Result<Vec<Theirs>, NotPostman> {
    let mut found = Vec::new();
    for says in files {
        found.extend(resources::read(says)?);
    }
    Ok(found)
}
