//! The variables of what is imported: the name that each one has here, and what it is worth.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use spelaion_files::Secret;

use super::secret_places::{TakenOut, for_people, is_secret, left_to_variables};
use super::work::Work;
use super::{LeftOut, What, Worth};
use crate::collections::{is_variable_name, variable_names};
use crate::made_up;
use crate::secrets::is_secret_name;

/// The name of each variable here. Two of them never differ only in their case: a keychain may
/// ignore it.
#[derive(Default)]
pub(crate) struct Names {
    /// By the name that it has in Postman, and by the collection when each has its own.
    ours: BTreeMap<(Option<usize>, String), String>,
    /// The names, in Postman, of what is not the same in two collections.
    pub apart: BTreeSet<String>,
    /// The collection that is being read, with its name.
    collection: Option<(usize, String)>,
    /// In lowercase.
    taken: BTreeSet<String>,
    /// How many names have been looked at after each one, in lowercase: none is ever free again.
    looked_at: BTreeMap<String, usize>,
    /// What changed, once each.
    pub changed: Vec<LeftOut>,
}

impl Names {
    /// What is read from now on is of the collection `number`.
    pub fn are_of(&mut self, number: usize, name: &str) {
        self.collection = Some((number, name.to_owned()));
    }

    /// The first of `base`, `base_2`… that no other has.
    fn free(&mut self, base: &str) -> String {
        let looked_at = self.looked_at.entry(base.to_lowercase()).or_default();
        loop {
            *looked_at += 1;
            let name = match *looked_at {
                1 => base.to_owned(),
                n => format!("{base}_{n}"),
            };
            if self.taken.insert(name.to_lowercase()) {
                return name;
            }
        }
    }

    /// One that Postman does not have, after what it is.
    pub fn new_one(&mut self, called: &str) -> String {
        self.free(&as_variable(&for_people(called)))
    }

    /// The collection that is being read, when what it says of `name` is not what another does.
    fn own(&self, name: &str) -> Option<&(usize, String)> {
        let own = self.collection.as_ref();
        own.filter(|_| self.apart.contains(name))
    }

    /// What `name` is called here already.
    pub fn called(&self, name: &str) -> Option<&String> {
        let own = self.own(name).map(|(number, _)| *number);
        self.ours.get(&(own, name.to_owned()))
    }

    /// What the variable `name` of Postman's is called here.
    pub fn of(&mut self, name: &str) -> String {
        let name = name.trim();
        if let Some(ours) = self.called(name) {
            return ours.clone();
        }
        let own = self.own(name).cloned();
        let dynamic = name.strip_prefix('$');
        // Somebody can paste a secret there too, and a name is in the files.
        let from = for_people(name);
        let mut base = match dynamic {
            Some(_) => as_variable(from.trim_start_matches('$')),
            None if is_variable_name(name) && from == name => name.to_owned(),
            None => as_variable(&from),
        };
        // What says that it is a secret goes on saying it: `contraseña` is `contrase_a`.
        if is_secret_name(name) && !is_secret_name(&base) {
            base = format!("secret_{base}");
        }
        let to = match dynamic {
            Some(_) => self.free(&format!("dynamic.{base}")),
            None => self.free(&base),
        };
        if to != name {
            let what = match dynamic {
                Some(_) => What::Dynamic {
                    from,
                    to: to.clone(),
                },
                None => What::Renamed {
                    from,
                    to: to.clone(),
                },
            };
            self.changed.push(LeftOut {
                place: own.iter().map(|(_, name)| name.clone()).collect(),
                what,
            });
        }
        let own = own.map(|(number, _)| number);
        self.ours.insert((own, name.to_owned()), to.clone());
        to
    }

    /// `text` with its variables as they are called here. What is made up when it is sent is
    /// called the same.
    pub fn written(&mut self, text: &str) -> String {
        self.with_names(text, true)
    }

    /// The same, where nothing is made up: in a server, in what says who sends, and in what a
    /// variable is worth. There it is a variable, that a person gives a value.
    pub fn all_variables(&mut self, text: &str) -> String {
        self.with_names(text, false)
    }

    fn with_names(&mut self, text: &str, can_be_made_up: bool) -> String {
        let mut now = String::with_capacity(text.len());
        let mut from = 0;
        for (at, name) in named_in(text) {
            now.push_str(&text[from..at.start]);
            let is_kept = can_be_made_up && name.starts_with('$') && made_up::is_one(name);
            let called = if is_kept {
                name.to_owned()
            } else {
                self.of(name)
            };
            now.push_str(&format!("{{{{{called}}}}}"));
            from = at.end;
        }
        now.push_str(&text[from..]);
        now
    }

    /// The same, of a text that is not sent: only those that are called something already, as all
    /// that have a value are. Nothing is told of the others.
    pub fn known(&self, text: &str) -> String {
        let mut now = String::with_capacity(text.len());
        let mut from = 0;
        for (at, name) in named_in(text) {
            now.push_str(&text[from..at.start]);
            if let Some(ours) = self.called(name) {
                now.push_str(&format!("{{{{{ours}}}}}"));
            }
            from = at.end;
        }
        now.push_str(&text[from..]);
        now
    }
}

/// The variables of `text`, by the name that each has in Postman, and where they are.
pub(super) fn named_in(text: &str) -> Vec<(Range<usize>, &str)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(len) = text[from..].find("{{") {
        let at = from + len;
        let after = &text[at + 2..];
        // Not until any `}}`: each `{{` of a long text would look at all of it.
        let name = &after[..after.find(['{', '}']).unwrap_or(after.len())];
        if after[name.len()..].starts_with("}}") && is_one(name) {
            from = at + name.len() + 4;
            found.push((at..from, name.trim()));
        } else {
            // `{{{a}}}` has its variable after the first `{`.
            from = at + 1;
        }
    }
    found
}

/// Whether what is between `{{` and `}}` is a variable for Postman, and not a mark of a template
/// that is sent as it is (`{{#if}}`).
pub(crate) fn is_one(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && !name.contains(['{', '}', '\n', '"'])
        && !name.starts_with(['#', '/', '^', '!', '>', '&'])
}

/// `X-Api-Key` stays, and `my token` is `my_token`.
pub(crate) fn as_variable(name: &str) -> String {
    let mut written = String::new();
    for letter in name.trim().chars().take(60) {
        if letter.is_ascii_alphanumeric() || matches!(letter, '_' | '-' | '.') {
            written.push(letter);
        } else if !written.ends_with('_') {
            written.push('_');
        }
    }
    let written = written.trim_matches('_');
    if written.is_empty() {
        "variable".to_owned()
    } else {
        written.to_owned()
    }
}

/// A variable as a file of Postman's has it, with its name as it is here.
#[derive(Clone)]
pub(super) struct Given {
    pub name: String,
    /// The variable of an environment that it is, by its name in Postman: each collection can
    /// have a copy of it, with a name of its own.
    pub of_environment: Option<String>,
    pub value: String,
    pub is_secret: bool,
    /// Another place says so of the same one: it is, unless it is a server.
    pub is_secret_elsewhere: bool,
    /// Others that have a part of its value, or all of it, written again: if one is a secret it
    /// is so too, and the other way round.
    pub with: Vec<String>,
}

impl Given {
    /// The variables that its value has, and those that have a part of it.
    pub fn others(&self) -> BTreeSet<String> {
        let mut names = names_in(&self.value);
        names.extend(self.with.iter().cloned());
        names
    }
}

/// What is known of the variables besides their file.
#[derive(Default, Clone)]
pub(super) struct Uses {
    /// Those of a credential.
    pub credentials: BTreeSet<String>,
    /// Those of a place whose name says that it is secret.
    pub named: BTreeSet<String>,
    /// As those, but this says nothing of what they are made of.
    pub alone: BTreeSet<String>,
    /// Those that say which server a request goes to.
    pub servers: BTreeSet<String>,
    /// Those that are a secret whatever else is known of them.
    pub secrets: BTreeSet<String>,
}

/// The variables of an environment.
pub(super) type ByName<'a> = BTreeMap<&'a str, &'a Given>;

pub(super) fn by_name<'a>(given: impl IntoIterator<Item = &'a Given>) -> ByName<'a> {
    let given = given.into_iter();
    given.map(|one| (one.name.as_str(), one)).collect()
}

/// The variables that are of a secret for what `one` says: its value, or what it is.
pub(super) fn named_by(one: &Given) -> BTreeSet<String> {
    // An address is no secret because of its name, and what it has may be.
    let is_address = one.value.contains("://");
    let name = if is_address { "" } else { &one.name };
    let mut named = left_to_variables(name, &one.value);
    if one.is_secret {
        named.extend(one.others());
    }
    if one.is_secret_elsewhere {
        named.insert(one.name.clone());
    }
    named
}

/// The names of `from`, and those that `next` says of each one, and of each of those.
fn reach(
    from: &BTreeSet<String>,
    all: &ByName<'_>,
    next: impl Fn(&Given) -> BTreeSet<String>,
) -> BTreeSet<String> {
    let mut found = from.clone();
    let mut left: Vec<String> = from.iter().cloned().collect();
    while let Some(name) = left.pop() {
        let others = all.get(name.as_str()).map(|one| next(one));
        for other in others.into_iter().flatten() {
            if found.insert(other.clone()) {
                left.push(other);
            }
        }
    }
    found
}

impl Uses {
    pub fn new(taken_out: &TakenOut, servers: BTreeSet<String>) -> Self {
        Self {
            credentials: taken_out.credentials.clone(),
            named: taken_out.named.clone(),
            alone: BTreeSet::new(),
            servers,
            secrets: BTreeSet::new(),
        }
    }

    /// The same, with what each value has of others: what makes a variable secret, or a server,
    /// makes so those that it is made of.
    fn through(&self, all: &ByName<'_>) -> Self {
        let mut named = self.named.clone();
        named.extend(all.values().flat_map(|one| named_by(one)));
        Self {
            credentials: reach(&self.credentials, all, Given::others),
            named: reach(&named, all, Given::others),
            alone: self.alone.clone(),
            servers: reach(&self.servers, all, |one| names_in(server_of(&one.value))),
            secrets: self.secrets.clone(),
        }
    }

    /// Whether `one`, which is worth `value`, is a secret by itself.
    fn is_secret(&self, one: &Given, value: &str) -> bool {
        if one.is_secret || self.secrets.contains(&one.name) {
            return true;
        }
        let by_name = is_secret(&one.name, &one.value);
        let is_credential = self.credentials.contains(&one.name);
        let is_named = self.named.contains(&one.name) || self.alone.contains(&one.name);
        let is_a_place = is_credential || is_named;
        if !by_name && !is_a_place {
            return false;
        }
        if !is_a_place && self.servers.contains(&one.name) && is_secret_in_query(&one.name, value) {
            return false;
        }
        // The server is no secret, whatever it is called: with one, nothing would be sent. What
        // it is worth has to look like one.
        let is_server = self.servers.contains(&one.name)
            && is_server(value)
            && !is_secret("", value)
            && match (is_credential, by_name) {
                (true, _) => value.contains("://"),
                (false, true) => value.contains("://") || value.contains(['.', ':']),
                (false, false) => true,
            };
        !is_server
    }
}

/// What each variable is worth, and the ones that have another with no value.
/// What was left half without it, as `Bearer {{token}}`, is asked for: it is in both.
pub(super) type Worths = (Vec<(String, Worth)>, Vec<String>);

/// What each of `environments` is worth, as `worth` says of one. A variable that is secret in one
/// is so in all of them, and so is each copy of it: it would be in clear under another name.
/// `for_others` are the ones that each environment has for what other collections say. Nothing is
/// there when it is too much `work`.
pub(super) fn worth_of_all(
    environments: &[(String, Vec<Given>)],
    uses: &Uses,
    for_others: &[BTreeSet<String>],
    work: &mut Work,
) -> Vec<Worths> {
    let mut copies: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for one in environments.iter().flat_map(|(_, rows)| rows) {
        if let Some(own) = &one.of_environment {
            copies.entry(own).or_default().insert(&one.name);
        }
    }
    let mut each: Vec<Uses> = environments.iter().map(|_| uses.clone()).collect();
    let mut worths = |each: &[Uses]| {
        let mut written = Work::default();
        let all = environments.iter().zip(each);
        let found: Vec<_> = all
            .map(|((_, rows), uses)| worth(rows, uses, &mut written))
            .collect();
        (!work.did(&written)).then_some(found)
    };
    loop {
        let Some(found) = worths(&each) else {
            return Vec::new();
        };
        let is_text = |worth: &Worth| match worth {
            Worth::Text(_) => true,
            Worth::Secret(_) | Worth::Asked => false,
        };
        let all = found.iter().flat_map(|(found, _)| found);
        let secrets = all.filter(|(_, worth)| !is_text(worth));
        let mut secrets: BTreeSet<String> = secrets.map(|(name, _)| name.clone()).collect();
        for names in copies.values() {
            if names.iter().any(|name| secrets.contains(*name)) {
                secrets.extend(names.iter().map(|name| (*name).to_owned()));
            }
        }
        // Where it is a secret already, what it is made of has been looked at.
        let mut is_new = false;
        for ((found, _), uses) in found.iter().zip(&mut each) {
            for (name, worth) in found {
                if is_text(worth) && secrets.contains(name) {
                    is_new |= uses.named.insert(name.clone());
                }
            }
        }
        if is_new {
            continue;
        }
        let is_known = |((found, _), for_others): (&Worths, &BTreeSet<String>)| {
            let mut in_clear = found.iter().filter(|(_, worth)| is_text(worth));
            in_clear.all(|(name, _)| !for_others.contains(name))
        };
        if found.iter().zip(for_others).all(is_known) {
            return found;
        }
        // They are told last: that one is a secret for others says nothing of the rest here.
        for (uses, for_others) in each.iter_mut().zip(for_others) {
            uses.secrets.clone_from(for_others);
        }
        return worths(&each).unwrap_or_default();
    }
}

pub(super) fn names_in(text: &str) -> BTreeSet<String> {
    let names = variable_names(text).into_iter();
    names.map(str::to_owned).collect()
}

/// What `address` has before its path and its query.
pub(super) fn server_of(address: &str) -> &str {
    let ends = ['/', '?', '#'];
    let start = match address.split_once("://") {
        Some((scheme, _)) if !scheme.contains(ends) => scheme.len() + 3,
        Some(_) | None => 0,
    };
    let len = address[start..].find(ends);
    &address[..len.map_or(address.len(), |len| start + len)]
}

/// Whether `value`, of the variable `name`, is an address, or a part of one, whose only secret is
/// in its query: `https://a.test/hook?token=x`. As a secret nothing would be sent to it, so it
/// stays as it is, and the person is told. What is long and mixed in its path does not count, as
/// it does for `is_server`: many services have the id of something there.
pub(super) fn is_secret_in_query(name: &str, value: &str) -> bool {
    let Some((server, _)) = value.split_once('?') else {
        return false;
    };
    !is_secret_name(name) && !is_secret("", server) && is_secret("", value)
}

/// Whether `value` can be a server, with its path: no query, nobody who sends it, and nothing as
/// long and as mixed as a key is.
fn is_server(value: &str) -> bool {
    let value = value.trim();
    let has_only = |c: char| c.is_ascii_alphanumeric() || "-._~:/%[]".contains(c);
    let is_a_key = |word: &str| {
        let has_digits = word.contains(|c: char| c.is_ascii_digit());
        let has_both = word.contains(|c: char| c.is_ascii_uppercase())
            && word.contains(|c: char| c.is_ascii_lowercase());
        word.len() >= 20 && (has_digits || has_both)
    };
    !value.is_empty()
        && value.chars().all(has_only)
        && !value
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(is_a_key)
}

/// Takes who sends it out of the addresses that say which server is asked: here a request says
/// it, and never its address. Gives the names of those that had it.
pub(super) fn without_users(given: &mut [Given], servers: &BTreeSet<String>) -> Vec<String> {
    let uses = Uses {
        servers: servers.clone(),
        ..Uses::default()
    };
    let servers = uses.through(&by_name(&*given)).servers;
    let mut had = Vec::new();
    for one in given.iter_mut().filter(|one| servers.contains(&one.name)) {
        if let Some(value) = without_user(&one.value) {
            one.value = value;
            had.push(one.name.clone());
        }
    }
    had
}

/// `address` without who sends it, when it says so.
pub(super) fn without_user(address: &str) -> Option<String> {
    let server = server_of(address);
    let start = server.find("://").map_or(0, |at| at + 3);
    let at = server.rfind('@').filter(|at| *at >= start)?;
    Some(format!("{}{}", &address[..start], &address[at + 1..]))
}

/// What each of `given` is worth: Postman reads the variables that a value has, and here a value
/// is never read again. One that has another with no value is not in it, but in the second. One
/// that has a secret with none is in both.
pub(super) fn worth(given: &[Given], uses: &Uses, work: &mut Work) -> Worths {
    let all = by_name(given);
    worth_of(given, &all, &uses.through(&all), work)
}

/// The same, when `uses` has already what each value has of others.
pub(super) fn worth_of<'a>(
    given: impl IntoIterator<Item = &'a Given>,
    all: &ByName<'a>,
    uses: &Uses,
    work: &mut Work,
) -> Worths {
    let mut found = Vec::new();
    let mut without = Vec::new();
    let mut known = Known::new();
    for one in given {
        read(one, all, uses, &mut Vec::new(), &mut known, work);
        if work.is_too_much() {
            return (Vec::new(), Vec::new());
        }
        match known.get(one.name.as_str()).cloned() {
            Some(IsWorth::All(value, is_secret)) => {
                let worth = if is_secret {
                    if value.is_empty() {
                        Worth::Asked
                    } else {
                        Worth::Secret(Secret::new(value))
                    }
                } else {
                    Worth::Text(value)
                };
                found.push((one.name.clone(), worth));
            }
            Some(IsWorth::Half) => {
                found.push((one.name.clone(), Worth::Asked));
                without.push(one.name.clone());
            }
            Some(IsWorth::Nothing) | None => without.push(one.name.clone()),
        }
    }
    (found, without)
}

/// The longest that a value is once its variables are read: a few can name each other until
/// nothing is long enough for them.
pub(super) const LONGEST: usize = 1024 * 1024;

/// What one is worth, once the ones that its value has are read.
#[derive(Clone)]
enum IsWorth {
    /// With whether it is a secret.
    All(String, bool),
    /// It has a secret that nobody has said yet: `Bearer {{token}}` is no `Bearer `.
    Half,
    /// It has another that has no value.
    Nothing,
}

type Known<'a> = BTreeMap<&'a str, IsWorth>;

/// Leaves in `known` what `one` is worth. `inside` are those that wait for it.
fn read<'a>(
    one: &'a Given,
    all: &ByName<'a>,
    uses: &Uses,
    inside: &mut Vec<&'a str>,
    known: &mut Known<'a>,
    work: &mut Work,
) {
    if known.contains_key(one.name.as_str()) || work.is_too_much() {
        return;
    }
    // One that waits for itself, or for too many, is worth nothing: nor are those that wait.
    if inside.contains(&one.name.as_str()) || inside.len() > 64 {
        return;
    }
    inside.push(&one.name);
    let used: BTreeSet<&str> = variable_names(&one.value).into_iter().collect();
    for name in &used {
        if let Some(other) = all.get(name) {
            read(other, all, uses, inside, known, work);
        }
    }
    let mut is_with_a_secret = false;
    for name in &one.with {
        if let Some(other) = all.get(name.as_str()) {
            read(other, all, uses, inside, known, work);
            is_with_a_secret |= match known.get(name.as_str()) {
                Some(IsWorth::All(_, is_secret)) => *is_secret,
                Some(IsWorth::Half) => true,
                Some(IsWorth::Nothing) => false,
                // One in too many others: nobody has looked at it.
                None => true,
            };
        }
    }
    inside.pop();
    let mut worth = put_in(one, &used, uses, known);
    if let IsWorth::All(_, is_secret) = &mut worth {
        *is_secret |= is_with_a_secret;
    }
    // Somebody can write few letters, and have each of them written thousands of times.
    let len = match &worth {
        IsWorth::All(value, _) => value.len(),
        IsWorth::Half | IsWorth::Nothing => 0,
    };
    work.writes(len.max(one.value.len()));
    known.insert(&one.name, worth);
}

fn put_in(one: &Given, used: &BTreeSet<&str>, uses: &Uses, known: &Known<'_>) -> IsWorth {
    if used.is_empty() {
        return IsWorth::All(one.value.clone(), uses.is_secret(one, &one.value));
    }
    let mut is_a_secret = false;
    let mut is_half = false;
    let mut length = one.value.len();
    for name in variable_names(&one.value) {
        match known.get(name) {
            Some(IsWorth::All(text, secret)) => {
                is_a_secret |= secret;
                is_half |= *secret && text.is_empty();
                length += text.len();
            }
            Some(IsWorth::Half) => is_half = true,
            Some(IsWorth::Nothing) | None => return IsWorth::Nothing,
        }
        if length > LONGEST {
            return IsWorth::Nothing;
        }
    }
    if is_half {
        return IsWorth::Half;
    }
    let worth = |name: &str| match known.get(name) {
        Some(IsWorth::All(text, _)) => Some(text.clone()),
        Some(IsWorth::Half | IsWorth::Nothing) | None => None,
    };
    let Ok(value) = crate::collections::replaced(&one.value, worth) else {
        return IsWorth::Nothing;
    };
    is_a_secret |= uses.is_secret(one, &value);
    IsWorth::All(value, is_a_secret)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first one that is free, looked for from the start each time.
    fn first_free(base: &str, taken: &mut BTreeSet<String>) -> String {
        let numbered = (2..).map(|n| format!("{base}_{n}"));
        let mut all = [base.to_owned()].into_iter().chain(numbered);
        all.find(|name| taken.insert(name.to_lowercase())).unwrap()
    }

    /// In every order: `a_2` can be there before the second `a`, or after.
    #[test]
    fn each_name_is_the_first_one_that_is_free() {
        const BASES: [&str; 6] = ["a", "A", "a_2", "A_3", "a_2_2", "b"];
        for order in 0..BASES.len().pow(6) {
            let (mut names, mut taken) = (Names::default(), BTreeSet::new());
            let mut given = Vec::new();
            for at in 0..6 {
                let base = BASES[order / BASES.len().pow(at) % BASES.len()];
                let expected = first_free(base, &mut taken);
                given.push(expected.clone());
                assert_eq!(names.free(base), expected, "{given:?}");
            }
        }
    }
}
