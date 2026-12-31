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
    /// The same, of those of its own that are here instead of the one that others have.
    pub instead: BTreeMap<String, String>,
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

/// The variables of all through which something is said, by their names there. It is of what they
/// are made of, so it is not so in an environment that says that one of them is something else.
type Through<'a> = BTreeSet<&'a str>;

/// Who says something: the first one, and whether there are more.
struct By {
    first: usize,
    has_more: bool,
}

/// Who says each variable of all, and through which ones.
type Said<'a> = BTreeMap<(&'a str, Through<'a>), By>;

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
    /// For each collection, its own ones that are here instead of one of all.
    instead: Vec<BTreeSet<&'a str>>,
    /// Those of all that some collection does not have, because it has another instead.
    not_in_all: BTreeSet<&'a str>,
    /// For each collection, those that are another here, in some environment, because they are
    /// made of one that is here instead of the one of all.
    apart: Vec<BTreeSet<&'a str>>,
    /// By the collection and the environment, as what follows.
    rows: Vec<Vec<ByName<'a>>>,
    uses: Vec<Vec<Uses>>,
    /// What is so in a collection that has others instead of some of all, and not only for what
    /// the rest say.
    own_said: BTreeSet<(Place, Is, String)>,
    /// Where there is something new.
    changed: BTreeSet<Place>,
    /// Whether nothing has been looked at more than once.
    is_first: bool,
    /// What is known of a variable of all in an environment of all, by its number: each is told
    /// once.
    said: BTreeSet<(usize, Is, &'a str)>,
    /// What each says in the environments of the others.
    elsewhere: BTreeMap<(When<'a>, Is), Said<'a>>,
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
        let instead = |one: &One<'a>| -> BTreeSet<&'a str> {
            one.shared.instead.values().map(String::as_str).collect()
        };
        let instead: Vec<_> = all.iter().map(instead).collect();
        let not_in_all = all.iter().flat_map(|one| one.shared.instead.keys());
        let mut work = Work::default();
        let own = all.iter().zip(&instead);
        let apart = own.map(|(one, instead)| apart(one, instead, &mut work));
        Self {
            all,
            there: all.iter().map(there).collect(),
            apart: apart.collect(),
            not_in_all: not_in_all.map(String::as_str).collect(),
            instead,
            rows: all.iter().map(rows).collect(),
            uses: all.iter().map(uses).collect(),
            own_said: BTreeSet::new(),
            changed: BTreeSet::new(),
            is_first: true,
            said: BTreeSet::new(),
            elsewhere: BTreeMap::new(),
            work,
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
                let mut names = names.iter().map(String::as_str);
                names.all(|name| self.is_in_all(of, name) && !self.apart[of].contains(name))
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

    /// Whether all the others have the one that is `name` in the collection `of`.
    fn is_in_all(&self, of: usize, name: &str) -> bool {
        let there = self.there[of].get(name);
        there.is_some_and(|there| !self.not_in_all.contains(there))
    }

    /// `names`, of the collection `of`, are so: with them, those of all that they are made of.
    /// With another that is so for the rest, nothing is of what is here instead of one of all.
    fn says(
        &mut self,
        of: usize,
        base: &ByName<'a>,
        when: When<'a>,
        is: Is,
        names: BTreeSet<String>,
    ) {
        if self.work.is_too_much() {
            return;
        }
        let names = names.into_iter().map(|name| (name, Through::new()));
        let mut left: Vec<_> = names.collect();
        let mut seen = BTreeSet::new();
        let is_told = matches!(when, When::With(_));
        while let Some((name, mut through)) = left.pop() {
            if is_told && self.instead[of].contains(name.as_str()) {
                continue;
            }
            let is_apart = !is_told && self.apart[of].contains(name.as_str());
            let there = self.there[of].get(name.as_str()).copied();
            // Who has another instead knows nothing of what this one is made of.
            let is_in_all = self.is_in_all(of, &name);
            if let Some(there) = there.filter(|_| !is_apart || is != Is::Server) {
                let said = self.elsewhere.entry((when, is)).or_default();
                let said_so = (there, through.clone());
                // A new one is there until the end.
                let is_new = !said.contains_key(&said_so);
                let each = if is_new { A_ROW } else { A_ROW / AGAIN };
                if self.work.adds(each + through.len() * (A_ROW / AGAIN)) {
                    return;
                }
                let by = said.entry(said_so).or_insert(By {
                    first: of,
                    has_more: false,
                });
                by.has_more |= by.first != of;
            }
            if (!is_in_all || is_apart)
                && let Some(given) = base.get(name.as_str())
            {
                through.extend(there);
                if !seen.insert((given.name.as_str(), through.clone())) {
                    continue;
                }
                let inside = inside(given, is);
                // Each one keeps through which it is.
                let kept = through.len().saturating_mul(inside.len() + 1) + 1;
                let kept = kept.saturating_mul(A_ROW / AGAIN);
                if self.work.adds(given.value.len().saturating_add(kept)) {
                    return;
                }
                left.extend(inside.into_iter().map(|name| (name, through.clone())));
            }
        }
    }

    /// Whether the environment `place` itself says what `there`, of all, is.
    fn is_changed(&self, (of, at): Place, there: &str) -> bool {
        let shared = self.all[of].shared;
        let here = shared.names.get(there).or(shared.instead.get(there));
        let given = here.and_then(|here| self.rows[of][at].get(here.as_str()));
        given.is_some_and(|given| given.of_environment.is_some())
    }

    /// What the others say in an environment that only the collection `of` has, by its names.
    fn said_by_others(&mut self, place: Place, when: When<'a>, is: Is) -> Vec<String> {
        let (of, _) = place;
        if self.work.is_too_much() {
            return Vec::new();
        }
        let Some(said) = self.elsewhere.get(&(when, is)) else {
            return Vec::new();
        };
        let each = said.keys().map(|(_, through)| 1 + through.len());
        let many = each.sum::<usize>().saturating_mul(A_ROW / AGAIN);
        if self.work.adds(many) {
            return Vec::new();
        }
        let others = said.iter().filter(|((_, through), by)| {
            let is_another = by.has_more || by.first != of;
            is_another && !through.iter().any(|there| self.is_changed(place, there))
        });
        let names = others.filter_map(|((there, _), _)| self.all[of].shared.names.get(*there));
        names.cloned().collect()
    }

    /// The variable `name` of `place` is so, and so are those that it is made of, there and in the
    /// other collections. What others say, with `is_told`, is of what they have: it says nothing
    /// of what is here instead of one of all.
    fn learns(&mut self, place: Place, is: Is, name: String, is_told: bool) {
        if self.work.is_too_much() {
            return;
        }
        let mut left = vec![(place, name, is_told)];
        while let Some((place, name, is_told)) = left.pop() {
            let (of, at) = place;
            // With none of those it is the same whoever says it.
            let is_told = is_told || self.instead[of].is_empty();
            let is_new = self.uses[of][at].of(is).insert(name.clone());
            let is_said_here = !is_told && self.own_said.insert((place, is, name.clone()));
            if !is_new && !is_said_here {
                continue;
            }
            self.changed.insert(place);
            let given = self.rows[of][at].get(name.as_str()).copied();
            let letters = given.map_or(0, |one| one.value.len());
            // The name is written down here, and once more when it is its own.
            let written = 2 * name.len();
            if self.work.adds(letters + written + A_ROW / AGAIN) {
                return;
            }
            if let Some(&there) = self.there[of].get(name.as_str()) {
                match self.in_common(place) {
                    // The server that is made of another one is another server.
                    Some(_) if is == Is::Server && self.apart[of].contains(name.as_str()) => {}
                    Some(number) => {
                        if self.said.insert((number, is, there)) {
                            for (other, one) in self.all.iter().enumerate() {
                                if let Some(here) = one.shared.names.get(there) {
                                    left.push(((other, one.own() + number), here.clone(), true));
                                }
                            }
                        }
                    }
                    // What the environment gives has nothing of the others.
                    None if given.is_some_and(|one| one.of_environment.is_some()) => {}
                    None => {
                        let names = self.said_by_others(place, When::With(there), is);
                        left.extend(names.into_iter().map(|name| (place, name, true)));
                    }
                }
            }
            if let Some(given) = given {
                let names = inside(&as_asked(given, &self.uses[of][at]), is).into_iter();
                let instead = &self.instead[of];
                let names = names.filter(|name| !is_told || !instead.contains(name.as_str()));
                left.extend(names.map(|name| (place, name, is_told)));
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
                let names: Vec<String> = match is {
                    Is::Server => uses.servers.iter().cloned().collect(),
                    Is::Credential => uses.credentials.iter().cloned().collect(),
                    Is::Named => uses.named.iter().cloned().collect(),
                };
                for name in names {
                    self.learns(place, is, name, false);
                }
                if self.in_common(place).is_none() {
                    for name in self.said_by_others(place, When::Always, is) {
                        self.learns(place, is, name, true);
                    }
                }
            }
        }
        for place in self.places() {
            let (of, at) = place;
            for one in &self.all[of].environments[at].1 {
                if self.work.is_too_much() {
                    return;
                }
                for name in named_by(&as_asked(one, &self.uses[of][at])) {
                    self.learns(place, Is::Named, name, false);
                }
                if let Some(there) = self.there[of].get(one.name.as_str())
                    && self.in_common(place).is_none()
                    && one.of_environment.is_none()
                {
                    for name in self.said_by_others(place, When::Has(there), Is::Named) {
                        self.learns(place, Is::Named, name, true);
                    }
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
            let mut alone = BTreeMap::new();
            for place in std::mem::take(&mut self.changed) {
                let (of, at) = place;
                found[of][at] = self.found_in(place);
                if self.work.is_too_much() {
                    return found;
                }
                for name in &found[of][at].secrets {
                    let there = match self.there[of].get(name.as_str()) {
                        // With all of them in one collection there would be no such environment.
                        Some(_) if self.all[of].has_none => continue,
                        Some(there) if !self.is_apart(place, name) => Some(Variable::OfAll(there)),
                        // It can be one for what it is made of here.
                        Some(_) | None => None,
                    };
                    // It is also its own where it is made of its own, in this one or in another, if
                    // it is not so only for what the rest say.
                    let is_own = !self.there[of].contains_key(name.as_str())
                        || self.apart[of].contains(name.as_str())
                            && !self.is_in_clear_alone(place, name, &mut alone);
                    let own = is_own.then(|| Variable::Of(of, name.clone()));
                    for one in there.into_iter().chain(own) {
                        if known.insert(one.clone()) {
                            is_new.push(one);
                        }
                    }
                }
            }
            self.is_first = false;
            for one in is_new {
                let whose = match &one {
                    Variable::OfAll(_) => 0..self.all.len(),
                    Variable::Of(of, _) => *of..of + 1,
                };
                for of in whose {
                    let name = match &one {
                        Variable::OfAll(there) => self.all[of].shared.names.get(*there),
                        Variable::Of(_, name) => Some(name),
                    };
                    let own = found[of].iter().enumerate();
                    for (at, own) in own {
                        let Some(name) = name else {
                            continue;
                        };
                        let place = (of, at);
                        let is_told = matches!(one, Variable::OfAll(_));
                        // One that has something of its own can be a secret there only for what the
                        // rest say of another part of it.
                        let is_in_clear = own.in_clear.contains(name)
                            || !is_told
                                && self.is_apart(place, name)
                                && self.is_in_clear_alone(place, name, &mut alone);
                        if !is_in_clear {
                            continue;
                        }
                        if is_told && self.is_apart(place, name) {
                            // It has a part of that one, and what it is made of is not that.
                            self.uses[of][at].alone.insert(name.clone());
                            self.changed.insert(place);
                        } else {
                            self.learns(place, Is::Named, name.clone(), is_told);
                        }
                    }
                }
            }
        }
        found
    }

    /// Whether `name`, of all, is another in this environment: not when its value there is made of
    /// none that is.
    fn is_apart(&self, (of, at): Place, name: &str) -> bool {
        let (apart, instead) = (&self.apart[of], &self.instead[of]);
        let is_another = |name: &String| [apart, instead].iter().any(|all| all.contains(&**name));
        let given = self.rows[of][at].get(name);
        let is_made_of_one = |one: &&Given| one.others().iter().any(is_another);
        apart.contains(name) && given.is_some_and(is_made_of_one)
    }

    /// Whether `name` would be in clear in this environment with only what its collection says.
    /// `found` keeps what was looked at.
    fn is_in_clear_alone(
        &mut self,
        place: Place,
        name: &str,
        found: &mut BTreeMap<Place, Found>,
    ) -> bool {
        let is_in_clear = |one: &Found| one.in_clear.contains(name);
        if let Some(one) = found.get(&place) {
            return is_in_clear(one);
        }
        let mut uses = Uses::default();
        let said = self.own_said.range((place, Is::Server, String::new())..);
        for (_, is, name) in said.take_while(|(at, _, _)| *at == place) {
            uses.of(*is).insert(name.clone());
        }
        is_in_clear(found.entry(place).or_insert(self.found_with(place, &uses)))
    }

    fn found_in(&mut self, place: Place) -> Found {
        let (of, at) = place;
        let uses = std::mem::take(&mut self.uses[of][at]);
        let found = self.found_with(place, &uses);
        self.uses[of][at] = uses;
        found
    }

    fn found_with(&mut self, (of, at): Place, uses: &Uses) -> Found {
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

/// Those of all that are another in `one`, in some of its environments, because they are made of
/// one of `instead`.
fn apart<'a>(one: &One<'a>, instead: &BTreeSet<&'a str>, work: &mut Work) -> BTreeSet<&'a str> {
    let mut found = BTreeSet::new();
    if instead.is_empty() {
        return found;
    }
    // By each one, those that are made of it.
    let mut made: BTreeMap<String, BTreeSet<&'a str>> = BTreeMap::new();
    let all = one.environments.iter().flat_map(|(_, rows)| rows);
    for given in all.chain(one.base) {
        if work.adds(given.value.len() + A_ROW / AGAIN) {
            return found;
        }
        for name in given.others() {
            made.entry(name).or_default().insert(&given.name);
        }
    }
    let mut left: Vec<&str> = instead.iter().copied().collect();
    while let Some(name) = left.pop() {
        for &one in made.get(name).into_iter().flatten() {
            if found.insert(one) {
                left.push(one);
            }
        }
    }
    found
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Nearly all that there is.
    const NEARLY: usize = (1 << 30) - 100_000;

    fn given(name: String, value: String) -> Given {
        Given {
            name,
            value,
            of_environment: None,
            is_secret: false,
            is_secret_elsewhere: false,
            with: Vec::new(),
        }
    }

    /// One of its own that is made of so `many` of all.
    fn rows(many: usize) -> Vec<Given> {
        let names = (0..many).map(|n| format!("v{n}"));
        let whole: String = names
            .clone()
            .map(|name| format!("{{{{{name}}}}}"))
            .collect();
        let all = names.map(|name| given(name, "x".to_owned()));
        all.chain([given("mine".to_owned(), whole)]).collect()
    }

    fn says(together: &mut Together<'_>) {
        let base = by_name(together.all[0].base);
        let names = BTreeSet::from(["mine".to_owned()]);
        together.says(0, &base, When::Always, Is::Named, names);
    }

    /// A small file can have thousands of variables that are each made of thousands of others:
    /// all that a collection says to the rest counts, and what they learn of it.
    #[test]
    fn what_collections_say_to_each_other_has_a_limit() {
        type Step = fn(&mut Together<'_>);
        let nothing: Step = |_| {};
        let steps: [(&str, Step, Step); 4] = [
            ("says", nothing, says),
            ("says again", says, says),
            ("is told", says, |together| {
                together.said_by_others((1, 0), When::Always, Is::Named);
            }),
            ("learns", nothing, |together| {
                together.learns((0, 0), Is::Named, "mine".to_owned(), false);
            }),
        ];
        for (step, before, does) in steps {
            for (many, is_too_much) in [(10, false), (1_000, true)] {
                let base = rows(many);
                let environments = [("Own".to_owned(), rows(many))];
                let names = (0..many).map(|n| (format!("v{n}"), format!("v{n}")));
                let shared = Shared {
                    names: names.collect(),
                    ..Shared::default()
                };
                let uses = Uses::default();
                let all = [0, 1].map(|_| One {
                    shared: &shared,
                    uses: &uses,
                    environments: &environments,
                    base: &base,
                    has_none: false,
                });
                let mut together = Together::new(&all);
                before(&mut together);
                together.work = Work::default();
                together.work.adds(NEARLY);
                does(&mut together);
                assert_eq!(together.work.is_too_much(), is_too_much, "{step} {many}");
            }
        }
    }

    /// Each one of thousands would read again a long value, only to know that it is too much.
    #[test]
    fn nothing_is_looked_at_when_it_is_too_much_already() {
        let base = rows(10);
        let environments = [("Own".to_owned(), rows(10))];
        let names = (0..10).map(|n| (format!("v{n}"), format!("v{n}")));
        let shared = Shared {
            names: names.collect(),
            ..Shared::default()
        };
        let uses = Uses::default();
        let all = [0, 1].map(|_| One {
            shared: &shared,
            uses: &uses,
            environments: &environments,
            base: &base,
            has_none: false,
        });
        for is_too_much in [false, true] {
            let mut together = Together::new(&all);
            together.work.adds(if is_too_much { 1 << 31 } else { 0 });
            let names = BTreeSet::from(["v0".to_owned()]);
            together.says(0, &by_name(&base), When::Always, Is::Named, names);
            assert_eq!(together.elsewhere.is_empty(), is_too_much);
            together.learns((0, 0), Is::Named, "mine".to_owned(), false);
            assert_eq!(together.uses[0][0].named.is_empty(), is_too_much);
        }
    }

    /// The name of each one that is learnt is written down, in each environment.
    #[test]
    fn long_names_that_are_learnt_have_a_limit() {
        for (letters, is_too_much) in [(10, false), (2_000, true)] {
            let shared = Shared::default();
            let uses = Uses::default();
            let environments = [("Own".to_owned(), Vec::new())];
            let all = [One {
                shared: &shared,
                uses: &uses,
                environments: &environments,
                base: &[],
                has_none: false,
            }];
            let mut together = Together::new(&all);
            together.work.adds(NEARLY);
            for n in 0..40 {
                let name = format!("{n:0letters$}");
                together.learns((0, 0), Is::Named, name, false);
            }
            assert_eq!(together.work.is_too_much(), is_too_much, "{letters}");
        }
    }

    /// Each of all is made of the next one, and another collection has others instead: what is
    /// said keeps through which ones it is.
    #[test]
    fn what_is_said_through_others_has_a_limit() {
        for (hops, many, is_too_much) in [(2, 10, false), (30, 1_000, true)] {
            let mut base = rows(many);
            let next = |n| {
                if n == hops {
                    "mine".to_owned()
                } else {
                    format!("c{n}")
                }
            };
            base.extend((0..hops).map(|n| given(next(n), format!("{{{{{}}}}}", next(n + 1)))));
            let names: BTreeMap<_, _> = (0..hops).map(|n| (next(n), next(n))).collect();
            let has = Shared {
                names: names.clone(),
                ..Shared::default()
            };
            let has_others = Shared {
                instead: names,
                ..Shared::default()
            };
            let uses = Uses::default();
            let all = [&has, &has_others].map(|shared| One {
                shared,
                uses: &uses,
                environments: &[],
                base: &base,
                has_none: false,
            });
            let mut together = Together::new(&all);
            together.work = Work::default();
            together.work.adds((1 << 30) - 2_000_000);
            let names = BTreeSet::from([next(0)]);
            together.says(0, &by_name(&base), When::Always, Is::Named, names);
            assert_eq!(together.work.is_too_much(), is_too_much, "{hops} {many}");
        }
    }

    #[test]
    fn what_is_made_of_another_is_looked_for_with_a_limit() {
        for (many, is_too_much) in [(10, false), (1_000, true)] {
            let base = rows(many);
            let one = One {
                shared: &Shared::default(),
                uses: &Uses::default(),
                environments: &[],
                base: &base,
                has_none: false,
            };
            let mut work = Work::default();
            work.adds(NEARLY);
            let found = apart(&one, &BTreeSet::from(["v0"]), &mut work);
            assert_eq!(work.is_too_much(), is_too_much, "{many}");
            assert_eq!(found.contains("mine"), !is_too_much, "{many}");
        }
    }
}
