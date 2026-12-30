//! What is a secret, for some collections that have the same variables and environments. Each has
//! a copy of them and is an import of its own, and what is a secret there is what would be one
//! with all the requests in one collection: a token that only one of them sends would be in clear
//! in the copies of the others.
//!
//! What goes from one to another is why a variable is a secret, and which ones are a server: not
//! that it is one there. That can be for something that is not so here, as with an address that
//! has a token in its query: it is no secret for the collection that asks it.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use super::variables::{
    ByName, Given, Uses, by_name, named_by, names_in, server_of, without_user, worth_of,
};
use super::work::{A_ROW, AGAIN, Work};
use super::{NotPostman, Worth};

/// What an environment that is looked at again counts, next to the first time. The largest files
/// can have a few rounds, and nobody has a secret that is found in hundreds of them.
const ONCE_MORE: usize = 4;

/// What a collection has in common with others.
#[derive(Default)]
pub(crate) struct Shared {
    /// What each variable that others have too is called here, by its name there.
    pub names: BTreeMap<String, String>,
    /// How many of its environments, the last ones, are of the others too.
    pub environments: usize,
}

/// A collection that has something in common with others.
pub(super) struct One<'a> {
    pub shared: &'a Shared,
    pub uses: &'a Uses,
    pub environments: &'a [(String, Vec<Given>)],
    /// Its variables with no environment.
    pub base: &'a [Given],
    /// Whether its only environment is that, made to have them.
    pub has_none: bool,
}

/// Why a variable can be a secret, or not be one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Is {
    Server,
    Credential,
    Named,
}

/// When a collection says something of the variables of all, in an environment that it does not
/// have: it would be there with what it has in none.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum When<'a> {
    Always,
    /// Once that variable is so.
    With(&'a str),
    /// If that variable is not another there.
    Has(&'a str),
}

/// Who says something: the first one, and whether there are more.
struct By {
    first: usize,
    has_more: bool,
}

/// Something that is a secret somewhere: of all of them, by its name there, or of one.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Variable<'a> {
    OfAll(&'a str),
    Of(usize, String),
}

/// The variables with a value of an environment.
#[derive(Default)]
struct Found {
    secrets: BTreeSet<String>,
    in_clear: BTreeSet<String>,
}

/// A collection, and one of its environments.
type Place = (usize, usize);

struct Together<'a> {
    all: &'a [One<'a>],
    /// For each collection, what those that others have too are called there.
    there: Vec<BTreeMap<&'a str, &'a str>>,
    /// By the collection and the environment, as what follows.
    rows: Vec<Vec<ByName<'a>>>,
    uses: Vec<Vec<Uses>>,
    /// Where there is something new.
    changed: BTreeSet<Place>,
    /// Whether nothing has been looked at more than once.
    is_first: bool,
    /// What is known of a variable of all in an environment of all, by its number: each is told
    /// once.
    said: BTreeSet<(usize, Is, &'a str)>,
    /// What each says in the environments of the others.
    elsewhere: BTreeMap<(When<'a>, Is), BTreeMap<&'a str, By>>,
    work: Work,
}

/// The names that are a secret in each environment of each of `all`.
pub(super) fn secrets_of(all: &[One<'_>]) -> Result<Vec<Vec<BTreeSet<String>>>, NotPostman> {
    let mut together = Together::new(all);
    for (of, one) in all.iter().enumerate() {
        together.says_elsewhere(of, one);
    }
    together.what_is_said();
    let found = together.what_is_found();
    if together.work.is_too_much() {
        return Err(NotPostman::TooLarge);
    }
    let secrets = |own: Vec<Found>| own.into_iter().map(|one| one.secrets).collect();
    Ok(found.into_iter().map(secrets).collect())
}

impl One<'_> {
    /// How many of its environments only it has.
    fn own(&self) -> usize {
        self.environments.len() - self.shared.environments
    }
}

impl Uses {
    fn of(&mut self, is: Is) -> &mut BTreeSet<String> {
        match is {
            Is::Server => &mut self.servers,
            Is::Credential => &mut self.credentials,
            Is::Named => &mut self.named,
        }
    }
}

impl<'a> Together<'a> {
    fn new(all: &'a [One<'a>]) -> Self {
        let there = |one: &One<'a>| {
            let names = one.shared.names.iter();
            names
                .map(|(there, here)| (here.as_str(), there.as_str()))
                .collect()
        };
        let rows = |one: &One<'a>| {
            let rows = one.environments.iter().map(|(_, rows)| rows);
            rows.map(by_name).collect()
        };
        let uses = |one: &One<'a>| one.environments.iter().map(|_| Uses::default()).collect();
        Self {
            all,
            there: all.iter().map(there).collect(),
            rows: all.iter().map(rows).collect(),
            uses: all.iter().map(uses).collect(),
            changed: BTreeSet::new(),
            is_first: true,
            said: BTreeSet::new(),
            elsewhere: BTreeMap::new(),
            work: Work::default(),
        }
    }

    fn places(&self) -> impl Iterator<Item = Place> + use<> {
        let many: Vec<usize> = self.rows.iter().map(Vec::len).collect();
        let many = many.into_iter().enumerate();
        many.flat_map(|(of, many)| (0..many).map(move |at| (of, at)))
    }

    /// The number of an environment, when all have it.
    fn in_common(&self, (of, at): Place) -> Option<usize> {
        at.checked_sub(self.all[of].own())
    }

    /// What `one`, the collection `of`, says of the variables of all where it is not: through its
    /// own ones, that nobody else has.
    fn says_elsewhere(&mut self, of: usize, one: &One<'a>) {
        let base = by_name(one.base);
        for (is, names) in [
            (Is::Server, &one.uses.servers),
            (Is::Credential, &one.uses.credentials),
            (Is::Named, &one.uses.named),
        ] {
            self.says(of, &base, When::Always, is, names.clone());
        }
        for given in one.base {
            let there = self.there[of].get(given.name.as_str()).copied();
            let named = named_by(given);
            let Some(there) = there else {
                self.says(of, &base, When::Always, Is::Named, named);
                continue;
            };
            // The others have the same one, and what is only here is what they do not know of.
            let is_known = |names: &BTreeSet<String>| {
                let mut names = names.iter();
                names.all(|name| self.there[of].contains_key(name.as_str()))
            };
            let (is_named_known, are_others_known) = (is_known(&named), is_known(&given.others()));
            if !is_named_known {
                self.says(of, &base, When::Has(there), Is::Named, named);
            }
            if !are_others_known {
                for is in [Is::Server, Is::Credential, Is::Named] {
                    self.says(of, &base, When::With(there), is, inside(given, is));
                }
            }
        }
    }

    /// `names`, of the collection `of`, are so: with them, those of all that they are made of.
    fn says(
        &mut self,
        of: usize,
        base: &ByName<'a>,
        when: When<'a>,
        is: Is,
        names: BTreeSet<String>,
    ) {
        let mut left: Vec<String> = names.into_iter().collect();
        let mut seen = BTreeSet::new();
        while let Some(name) = left.pop() {
            if let Some(there) = self.there[of].get(name.as_str()) {
                let said = self.elsewhere.entry((when, is)).or_default();
                let by = said.entry(there).or_insert(By {
                    first: of,
                    has_more: false,
                });
                by.has_more |= by.first != of;
            } else if let Some(given) = base.get(name.as_str())
                && seen.insert(given.name.as_str())
            {
                if self.work.adds(given.value.len() + A_ROW / AGAIN) {
                    return;
                }
                left.extend(inside(given, is));
            }
        }
    }

    /// What the others say in an environment that only the collection `of` has, by its names.
    fn said_by_others(&self, of: usize, when: When<'a>, is: Is) -> Vec<String> {
        let said = self.elsewhere.get(&(when, is)).into_iter().flatten();
        let others = said.filter(|(_, by)| by.has_more || by.first != of);
        let names = others.filter_map(|(there, _)| self.all[of].shared.names.get(*there));
        names.cloned().collect()
    }

    /// The variable `name` of `place` is so, and so are those that it is made of, there and in the
    /// other collections.
    fn learns(&mut self, place: Place, is: Is, name: String) {
        let mut left = vec![(place, name)];
        while let Some((place, name)) = left.pop() {
            let (of, at) = place;
            if !self.uses[of][at].of(is).insert(name.clone()) {
                continue;
            }
            self.changed.insert(place);
            let given = self.rows[of][at].get(name.as_str()).copied();
            let letters = given.map_or(0, |one| one.value.len());
            if self.work.adds(letters + A_ROW / AGAIN) {
                return;
            }
            if let Some(&there) = self.there[of].get(name.as_str()) {
                match self.in_common(place) {
                    Some(number) => {
                        if self.said.insert((number, is, there)) {
                            for (other, one) in self.all.iter().enumerate() {
                                if let Some(here) = one.shared.names.get(there) {
                                    left.push(((other, one.own() + number), here.clone()));
                                }
                            }
                        }
                    }
                    // What the environment gives has nothing of the others.
                    None if given.is_some_and(|one| one.of_environment.is_some()) => {}
                    None => {
                        let names = self.said_by_others(of, When::With(there), is);
                        left.extend(names.into_iter().map(|name| (place, name)));
                    }
                }
            }
            if let Some(given) = given {
                let names = inside(&as_asked(given, &self.uses[of][at]), is);
                left.extend(names.into_iter().map(|name| (place, name)));
            }
        }
    }

    /// What the requests of each say, and what the values do.
    fn what_is_said(&mut self) {
        // The servers first: who sends is taken out of their addresses, and is not in the rest.
        for is in [Is::Server, Is::Credential, Is::Named] {
            for place in self.places() {
                let (of, _) = place;
                let uses = self.all[of].uses;
                let mut names: Vec<String> = match is {
                    Is::Server => uses.servers.iter().cloned().collect(),
                    Is::Credential => uses.credentials.iter().cloned().collect(),
                    Is::Named => uses.named.iter().cloned().collect(),
                };
                if self.in_common(place).is_none() {
                    names.extend(self.said_by_others(of, When::Always, is));
                }
                for name in names {
                    self.learns(place, is, name);
                }
            }
        }
        for place in self.places() {
            let (of, at) = place;
            for one in &self.all[of].environments[at].1 {
                if self.work.is_too_much() {
                    return;
                }
                let mut names = named_by(&as_asked(one, &self.uses[of][at]));
                if let Some(there) = self.there[of].get(one.name.as_str())
                    && self.in_common(place).is_none()
                    && one.of_environment.is_none()
                {
                    names.extend(self.said_by_others(of, When::Has(there), Is::Named));
                }
                for name in names {
                    self.learns(place, Is::Named, name);
                }
            }
        }
    }

    /// What each environment has, until nothing is new: a secret of one is so in the others.
    fn what_is_found(&mut self) -> Vec<Vec<Found>> {
        let found = |one: &One<'a>| one.environments.iter().map(|_| Found::default()).collect();
        let mut found: Vec<Vec<Found>> = self.all.iter().map(found).collect();
        let mut known: BTreeSet<Variable<'a>> = BTreeSet::new();
        self.changed = self.places().collect();
        while !self.changed.is_empty() {
            let mut is_new = Vec::new();
            for place in std::mem::take(&mut self.changed) {
                let (of, at) = place;
                found[of][at] = self.found_in(place);
                if self.work.is_too_much() {
                    return found;
                }
                for name in &found[of][at].secrets {
                    let one = match self.there[of].get(name.as_str()) {
                        // With all of them in one collection there would be no such environment.
                        Some(_) if self.all[of].has_none => continue,
                        Some(there) => Variable::OfAll(there),
                        None => Variable::Of(of, name.clone()),
                    };
                    if known.insert(one.clone()) {
                        is_new.push(one);
                    }
                }
            }
            self.is_first = false;
            for one in is_new {
                let (whose, name) = match &one {
                    Variable::OfAll(there) => (0..self.all.len(), *there),
                    Variable::Of(of, name) => (*of..of + 1, name.as_str()),
                };
                for of in whose {
                    let name = match &one {
                        Variable::OfAll(_) => self.all[of].shared.names.get(name),
                        Variable::Of(_, name) => Some(name),
                    };
                    let own = found[of].iter().enumerate();
                    for (at, own) in own {
                        if let Some(name) = name.filter(|name| own.in_clear.contains(*name)) {
                            self.learns((of, at), Is::Named, name.clone());
                        }
                    }
                }
            }
        }
        found
    }

    fn found_in(&mut self, (of, at): Place) -> Found {
        let uses = &self.uses[of][at];
        let rows = self.all[of].environments[at].1.iter();
        let rows: Vec<Cow<'a, Given>> = rows.map(|one| as_asked(one, uses)).collect();
        let mut written = Work::default();
        let all = by_name(rows.iter().map(|one| &**one));
        let given = rows.iter().map(|one| &**one);
        let (worths, _) = worth_of(given, &all, uses, &mut written);
        let times = if self.is_first { 1 } else { ONCE_MORE };
        for _ in 0..times {
            self.work.did(&written);
        }
        let mut found = Found::default();
        for (name, worth) in worths {
            match worth {
                Worth::Secret(_) | Worth::Asked => found.secrets.insert(name),
                Worth::Text(_) => found.in_clear.insert(name),
            };
        }
        found
    }
}

/// The variables of `one` that are what it is.
fn inside(one: &Given, is: Is) -> BTreeSet<String> {
    match is {
        Is::Credential | Is::Named => one.others(),
        Is::Server => {
            let value = without_user(&one.value);
            names_in(server_of(value.as_deref().unwrap_or(&one.value)))
        }
    }
}

/// `one` as it is once it is known which ones are a server: with nobody who sends it.
fn as_asked<'a>(one: &'a Given, uses: &Uses) -> Cow<'a, Given> {
    let is_server = uses.servers.contains(&one.name);
    match is_server.then(|| without_user(&one.value)).flatten() {
        Some(value) => Cow::Owned(Given {
            value,
            ..one.clone()
        }),
        None => Cow::Borrowed(one),
    }
}
