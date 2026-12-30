//! The variables that are more than one part of a path: `{{host}}/{{api}}/orders`, where `api` is
//! `rest/v2`. There the `/` is sent as it is, and here it would be `%2F`: what a variable of a path
//! is worth is one part of it. What an address starts with is sent as it is, so it starts with
//! another variable, which is `{{host}}/{{api}}`.

use std::collections::{BTreeMap, BTreeSet};

use super::requests::Reader;
use super::secret_places::is_secret;
use super::variables::{Given, LONGEST, Worths, named_in};
use super::{LeftOut, NewFolder, What, Worth};
use crate::collections::{Request, replaced, split_address};
use crate::secrets::is_secret_name;

/// What a variable is in any environment.
#[derive(Default, Clone, Copy)]
struct Is {
    many: bool,
    has_query: bool,
    secret: bool,
}

/// Writes the addresses of `collections` that need it, and gives the new variables, which are of
/// each environment. Where it cannot be, it is told. `all` is what each environment has.
pub(super) fn write(
    collections: &mut [NewFolder],
    all: &[Worths],
    reader: &mut Reader,
) -> Vec<Given> {
    let mut starts = Starts {
        known: BTreeMap::new(),
        environments: Vec::new(),
        there: BTreeMap::new(),
        new: Vec::new(),
        reader,
    };
    for (found, _) in all {
        let mut texts = BTreeMap::new();
        for (name, worth) in found {
            let is = starts.known.entry(name).or_default();
            let text = match worth {
                Worth::Text(text) => {
                    texts.insert(name.as_str(), text.as_str());
                    text
                }
                Worth::Secret(secret) => {
                    is.secret = true;
                    secret.expose()
                }
                Worth::Asked => {
                    is.secret = true;
                    ""
                }
            };
            is.many |= text.contains(['/', '\\', '?', '#', '%']);
            is.has_query |= text.contains('?');
        }
        starts.environments.push(texts);
    }
    for collection in collections {
        starts.folder(collection, &mut Vec::new());
    }
    starts.new
}

struct Starts<'a> {
    known: BTreeMap<&'a str, Is>,
    /// What is no secret in each.
    environments: Vec<BTreeMap<&'a str, &'a str>>,
    /// The variable of each start, once it is known. `None` when it can have none.
    there: BTreeMap<String, Option<String>>,
    new: Vec<Given>,
    reader: &'a mut Reader,
}

impl Starts<'_> {
    fn folder(&mut self, folder: &mut NewFolder, place: &mut Vec<String>) {
        place.push(folder.name.clone());
        for request in &mut folder.requests {
            place.push(request.name.clone());
            self.request(&mut request.says, place);
            place.pop();
        }
        for inside in &mut folder.folders {
            self.folder(inside, place);
        }
        place.pop();
    }

    fn request(&mut self, request: &mut Request, place: &[String]) {
        let Some((_, path)) = split_address(&request.url) else {
            return;
        };
        let path = request.url.len() - path.len();
        let is = |name: &str| self.known.get(name).copied().unwrap_or_default();
        let many = named_in(&request.url).into_iter();
        let many: Vec<_> = many
            .filter(|(at, name)| at.start >= path && is(name).many)
            .collect();
        let Some((last, _)) = many.last() else {
            return;
        };
        let (start, rest) = request.url.split_at(last.end);
        // An address does not have two `?`.
        let has_query = request.query.iter().any(|row| row.enabled)
            && named_in(start).iter().any(|(_, name)| is(name).has_query);
        let there = if has_query { None } else { self.start(start) };
        match there {
            Some(name) => request.url = format!("{{{{{name}}}}}{rest}"),
            None => {
                for (_, name) in many {
                    let what = What::PathVariable(name.to_owned());
                    self.reader.leave_out(place, what);
                }
            }
        }
    }

    /// The variable that is `text`, if one can be.
    fn start(&mut self, text: &str) -> Option<String> {
        if let Some(there) = self.there.get(text) {
            return there.clone();
        }
        let name = self.new_start(text);
        self.there.insert(text.to_owned(), name.clone());
        name
    }

    fn new_start(&mut self, text: &str) -> Option<String> {
        let mut names = Vec::new();
        let mut written = String::new();
        let mut from = 0;
        for (at, name) in named_in(text) {
            written.push_str(&text[from..at.start]);
            from = at.end;
            names.push(name);
        }
        written.push_str(&text[from..]);
        // `{id}` has a value of its own, in the request. And a secret would make one of all of it:
        // the server that is asked never is.
        let is_secret_one = |name: &&str| self.known.get(name).is_some_and(|is| is.secret);
        // Nor is one what is made up each time that it is sent.
        let is_made_up = |name: &&str| name.starts_with('$');
        if written.contains('{') || names.iter().any(is_secret_one) || names.iter().any(is_made_up)
        {
            return None;
        }
        let from = names.join(" + ");
        let base = names.join("_");
        // It is what the address starts with, and no secret because of its name.
        let base = if is_secret_name(&base) {
            "address"
        } else {
            &base
        };
        let mut values = BTreeSet::new();
        for own in &self.environments {
            let lens = names
                .iter()
                .map(|name| own.get(name).map_or(0, |text| text.len()));
            let len = lens.fold(text.len(), usize::saturating_add);
            // A few letters can name a long one thousands of times.
            if len > LONGEST || self.reader.work.writes(len) {
                return None;
            }
            let worth = |name: &str| own.get(name).map(|text| (*text).to_owned());
            // One that has no value for all of it is told with the rest.
            let value = replaced(text, worth).unwrap_or_default();
            if !value.is_empty() {
                values.insert(value);
            }
        }
        // In no environment has it a value, or it would be a secret there.
        let is_a_secret = |value: &str| is_secret(base, value);
        if values.is_empty() || is_a_secret(text) || values.iter().any(|one| is_a_secret(one)) {
            return None;
        }
        let name = self.reader.names.new_one(base);
        self.reader.left_out.push(LeftOut {
            place: Vec::new(),
            what: What::Renamed {
                from,
                to: name.clone(),
            },
        });
        self.new.push(Given {
            name: name.clone(),
            of_environment: None,
            value: text.to_owned(),
            is_secret: false,
            is_secret_elsewhere: false,
            with: Vec::new(),
        });
        Some(name)
    }
}
