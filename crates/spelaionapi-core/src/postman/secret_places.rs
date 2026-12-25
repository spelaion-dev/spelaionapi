//! The secrets that are written in what is imported. Each one is taken out to a variable, whose
//! secret is written in no file. Kept apart so that a change here needs a person
//! (`.github/CODEOWNERS`).

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use spelaion_files::Secret;

use super::variables::{Names, named_in};
use super::{NewVariable, Worth};
use crate::collections::{around_variables, variable_names, variables_in};
use crate::secrets::{
    DEEPEST, Found, by_shape, in_order, is_scheme, places_in_text, places_in_value, replaced,
};

/// The secrets taken out so far. No `Debug`.
#[derive(Default)]
pub(super) struct TakenOut {
    pub variables: Vec<NewVariable>,
    /// Which of them have a secret, by a number made of it: there can be thousands.
    by_secret: std::collections::HashMap<u64, Vec<usize>>,
    numbers: std::hash::RandomState,
    /// The variables that a credential is left to: what they are worth is a secret, whatever
    /// their name says.
    pub credentials: BTreeSet<String>,
    /// The same, when it is the name of a place that says so: a header, a parameter or a field.
    pub named: BTreeSet<String>,
}

impl TakenOut {
    /// The variable that has `secret`: the same one each time that it is written.
    fn variable(&mut self, names: &mut Names, called: &str, secret: &str) -> String {
        use std::hash::BuildHasher as _;

        let is_it = |one: &&NewVariable| match &one.worth {
            Worth::Secret(kept) => kept.expose() == secret,
            Worth::Text(_) | Worth::Asked => false,
        };
        let with_it = self.by_secret.entry(self.numbers.hash_one(secret));
        let with_it = with_it.or_default();
        let mut all = with_it.iter().filter_map(|at| self.variables.get(*at));
        if let Some(there) = all.find(is_it) {
            return format!("{{{{{}}}}}", there.name);
        }
        with_it.push(self.variables.len());
        self.new_one(names, called, Worth::Secret(Secret::new(secret)))
    }

    fn new_one(&mut self, names: &mut Names, called: &str, worth: Worth) -> String {
        let name = names.new_one(if called.is_empty() { "secret" } else { called });
        let written = format!("{{{{{name}}}}}");
        self.variables.push(NewVariable { name, worth });
        written
    }

    /// `text` with a variable in each of the places `found`, and what they have of variables. It
    /// is in so many strings of a JSON, one in another: all that is given is written for them.
    fn cut(&mut self, names: &mut Names, text: &str, found: Vec<Found>, strings: usize) -> String {
        let mut now = String::with_capacity(text.len());
        let mut from = 0;
        for one in in_order(found) {
            let inside = text_around(&text[one.at.clone()], &one, strings);
            let Found { name, at, .. } = one;
            now.push_str(&in_strings(&text[from..at.start], strings));
            from = at.end;
            let place = &text[at];
            if let Some((inside, found)) = inside {
                let quote = in_strings("\"", strings);
                now.push_str(&quote);
                now.push_str(&self.cut(names, &inside, found, strings + 1));
                now.push_str(&quote);
                continue;
            }
            // The quotes stay: the text is the same once the variable is replaced.
            let quote = ['"', '\''].into_iter().find(|quote| {
                place.len() > 1 && place.starts_with(*quote) && place.ends_with(*quote)
            });
            let inside = quote.map_or(place, |_| &place[1..place.len() - 1]);
            let quote =
                in_strings(&quote.map(String::from).unwrap_or_default(), strings).into_owned();
            now.push_str(&quote);
            now.push_str(&self.around(names, &name, &in_strings(inside, strings)));
            now.push_str(&quote);
        }
        now.push_str(&in_strings(&text[from..], strings));
        now
    }

    /// All that is not a variable of `value`, as one.
    fn around(&mut self, names: &mut Names, called: &str, value: &str) -> String {
        around_variables(value, |text| {
            if text.trim().is_empty() || text == "{{" || is_scheme(text.trim()) {
                text.to_owned()
            } else {
                self.variable(names, called, text)
            }
        })
    }

    /// The value of what is called `name`: a header, a parameter, a field.
    pub fn value(&mut self, names: &mut Names, name: &str, value: &str) -> String {
        self.named.extend(left_to_variables(name, value));
        self.cut(names, value, places_in_value(name, value), 0)
    }

    /// A body, whatever it is.
    pub fn text(&mut self, names: &mut Names, text: &str) -> String {
        self.named.extend(left_to(text, places_in_text));
        self.cut(names, text, places_in_text(text), 0)
    }

    /// An address without its query.
    pub fn address(&mut self, names: &mut Names, address: &str) -> String {
        let found = |address: &str| by_shape(address).collect();
        self.named.extend(left_to(address, found));
        self.cut(names, address, found(address), 0)
    }

    /// A password, a token or the value of a key: secret whatever it looks like. What this gives
    /// always has a variable.
    pub fn credential(&mut self, names: &mut Names, called: &str, value: &str) -> String {
        if value.trim().is_empty() {
            return self.new_one(names, called, Worth::Asked);
        }
        let written = self.around(names, called, value);
        let (variables, _) = variables_in(&written);
        if variables == 0 {
            // The word that is before a credential, as if it was one.
            return self.variable(names, called, value);
        }
        let used = variable_names(&written).into_iter().map(str::to_owned);
        self.credentials.extend(used);
        written
    }

    /// A password that is empty: a value, and not one that is missing.
    pub fn empty(&mut self, names: &mut Names, called: &str) -> String {
        self.new_one(names, called, Worth::Text(String::new()))
    }
}

/// `text` as it is written in a string of a JSON, that is in another one, so many times.
fn in_strings(text: &str, times: usize) -> Cow<'_, str> {
    let mut now = Cow::Borrowed(text);
    for _ in 0..times {
        let written = serde_json::Value::from(&*now).to_string();
        now = Cow::Owned(written[1..written.len() - 1].to_owned());
    }
    now
}

/// What the string `place`, which is in `strings` others, says and what is secret in that, when
/// it is a text that has it. With nothing, the whole of it is: so is one that is too far in, as
/// each string that it is in can write it twice as long.
fn text_around(place: &str, found: &Found, strings: usize) -> Option<(String, Vec<Found>)> {
    if !found.is_around || strings >= DEEPEST {
        return None;
    }
    let says: String = serde_json::from_str(place).ok()?;
    let inside = places_in_text(&says);
    (!inside.is_empty()).then_some((says, inside))
}

/// What a variable is written as to look for the places that are left to one: a number can be
/// anywhere, and its last digits say which one it is.
const MARK: &str = "3141592653";
const DIGITS: usize = 8;

/// The variables that `value`, called `name`, leaves a secret to.
pub(super) fn left_to_variables(name: &str, value: &str) -> BTreeSet<String> {
    left_to(value, |value| places_in_value(name, value))
}

/// The variables that are in the places that `look` finds in `text`. It takes one that is left to
/// a variable for no secret: with another thing there, it is found as any other.
fn left_to(text: &str, look: impl Fn(&str) -> Vec<Found>) -> BTreeSet<String> {
    let text = text.replace(MARK, "");
    let names = named_in(&text);
    let mut left = BTreeSet::new();
    if names.is_empty() {
        return left;
    }
    let mut marked = String::with_capacity(text.len());
    let mut from = 0;
    for (n, (at, _)) in names.iter().enumerate() {
        marked.push_str(&text[from..at.start]);
        marked.push_str(&format!("{MARK}{n:0DIGITS$}"));
        from = at.end;
    }
    marked.push_str(&text[from..]);
    let mut places: Vec<(String, Vec<Found>, usize)> = {
        let found = look(&marked);
        vec![(marked, found, 0)]
    };
    while let Some((text, found, strings)) = places.pop() {
        for one in in_order(found) {
            let place = &text[one.at.clone()];
            if let Some((inside, found)) = text_around(place, &one, strings) {
                places.push((inside, found, strings + 1));
                continue;
            }
            for (at, _) in place.match_indices(MARK) {
                let which = place.get(at + MARK.len()..at + MARK.len() + DIGITS);
                let which = which.and_then(|which| which.parse::<usize>().ok());
                left.extend(
                    which
                        .and_then(|which| names.get(which))
                        .map(|(_, name)| (*name).to_owned()),
                );
            }
        }
    }
    left
}

/// What a description is laid out with, in Markdown or in HTML.
static LAYOUT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[*`]+|</?[A-Za-z][^<>\n]*>").expect("a regular expression"));

/// A description, for people. Somebody writes there who to log in as: what has the name of a
/// secret is taken out too, and not only what looks like one.
pub(super) fn description(text: &str) -> String {
    let mut found = places_in_text(text);
    // `**Password**: x` names it as `Password: x` does. A `\` can be between a name and its `:`,
    // and each place is where it was.
    let plain = LAYOUT.replace_all(text, |marks: &regex::Captures<'_>| {
        "\\".repeat(marks[0].len())
    });
    found.extend(places_in_text(&plain));
    // What is left to a variable, or is nothing but marks, is no secret.
    found.retain(|one| {
        let place = plain[one.at.clone()].replace('\\', "");
        !variables_in(&place).1.trim().is_empty()
    });
    replaced(text, &in_order(found), "…")
}

/// A name, for people: with no secret that somebody pasted there.
pub(super) fn for_people(text: &str) -> String {
    let found: Vec<Found> = in_order(by_shape(text).collect());
    replaced(text, &found, "…")
}

/// Whether `value`, of the variable `name`, is a secret.
pub(super) fn is_secret(name: &str, value: &str) -> bool {
    !places_in_value(name, value).is_empty()
}
