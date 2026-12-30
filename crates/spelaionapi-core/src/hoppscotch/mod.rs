//! Hoppscotch's exports as ours (API-115): its collections, of REST and of GraphQL requests, and
//! its environments. They are read into what `importing` has for every program, and what is a
//! secret is decided where Postman's are. A script is never run, and nothing is asked of its
//! server.
//!
//! - `items`: a collection, a folder of one, which is the same, and a request.
//! - `form`: a form, which it keeps as a text.
//! - `environments`: the variables of each environment, and those of all of them.
//! - `templates`: what is between `<<` and `>>`.

mod environments;
mod form;
mod items;
mod templates;
#[cfg(test)]
mod tests;

use serde_json::Value;

use crate::importing::{Headers, Language, Sequence, Theirs, Wins};
use crate::postman::NotPostman;
use environments::Environments;

pub(crate) const LANGUAGE: Language = Language {
    pieces: templates::pieces,
    is_asked: |_| false,
    headers: Headers::Last,
    wins: Wins::Header,
    path_as_it_is: false,
    sequence: Sequence::FoldersFirst,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Collections,
    Environments,
    /// Those of all, in its first version: they are nothing else.
    Variables,
}

/// What `says` is, when it is one of its files. Each is one thing or a list of them.
fn kind_of(says: &Value) -> Option<Kind> {
    let Some(all) = says.as_array() else {
        return kind_of_one(says);
    };
    let is_one = |one: &Value| one.get("key").is_some_and(Value::is_string);
    if !all.is_empty() && all.iter().all(is_one) {
        return Some(Kind::Variables);
    }
    all.iter().find_map(kind_of_one)
}

fn kind_of_one(says: &Value) -> Option<Kind> {
    let is_list = |field: &str| says.get(field).is_some_and(Value::is_array);
    let has_version = says.get("v").is_some_and(Value::is_number);
    if is_list("requests") {
        // Others have the two lists too: Postman's first ones, with the order of what is in them,
        // and Thunder Client's, which call their name in another way.
        let has_name = says.get("name").is_some_and(Value::is_string);
        let is_first = is_list("folders") && has_name && says.get("order").is_none();
        let is_one = has_version || is_first;
        return is_one.then_some(Kind::Collections);
    }
    let variables = says.get("variables").and_then(Value::as_array)?;
    let is_one = |one: &Value| one.get("key").is_some_and(Value::is_string);
    let is_an_environment = variables.iter().all(is_one)
        && (has_version || (says.get("name").is_some() && !variables.is_empty()));
    is_an_environment.then_some(Kind::Environments)
}

/// Whether `says` is one of its files.
pub(crate) fn is_one(says: &Value) -> bool {
    kind_of(says).is_some()
}

/// What some files have, together: there every collection sees every environment, and none of
/// them sees the variables of another collection.
pub(crate) fn read(files: &[Value]) -> Result<Option<Theirs>, NotPostman> {
    if files.is_empty() {
        return Ok(None);
    }
    let of = |kind: Kind| files.iter().filter(move |says| kind_of(says) == Some(kind));
    let mut environments = Environments::default();
    for says in of(Kind::Variables) {
        environments.of_all(says)?;
    }
    for says in of(Kind::Environments).flat_map(each) {
        environments.add(says)?;
    }
    environments.settle();
    let mut collections = Vec::new();
    for says in of(Kind::Collections).flat_map(each) {
        let mut one = items::folder(says, &environments)?;
        one.wins = items::has_graphql(says).then_some(Wins::OfTheRequest);
        collections.push(one);
    }
    let Environments {
        base, mut chosen, ..
    } = environments;
    if collections.is_empty() && chosen.is_empty() {
        chosen.push((environments::OF_ALL.to_owned(), Default::default()));
    }
    Ok(Some(Theirs {
        collections,
        base,
        environments: chosen,
        ..Theirs::default()
    }))
}

fn each(says: &Value) -> &[Value] {
    says.as_array()
        .map_or(std::slice::from_ref(says), Vec::as_slice)
}
