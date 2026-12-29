//! The variables that have a value only in a folder or in a request. Here all are of an
//! environment, so each one gets a name of its own there, and where it was has that name: a
//! request that said `{{host}}` in a folder with its own `host` never goes to another's.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use serde_json::{Value, json};

use crate::collections::{is_variable_name, variable_names};
use crate::postman::{LeftOut, What, as_variable, for_people};
use crate::secrets::{in_address, is_secret_name};

/// What is between the names of a variable that is inside another: no name has it.
pub(crate) const INSIDE: char = '\u{1}';

/// A part of a text of theirs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Piece {
    Text(String),
    /// A variable.
    Name(String),
    /// Something that is worked out when it is sent. Nothing works it out here: it is a variable
    /// with no value, `called` after what it is. `shown` is how the report tells it, with
    /// nothing of `whole`: a secret can be written there.
    Worked {
        called: String,
        shown: String,
        whole: String,
    },
}

/// How a program writes its texts.
pub(crate) type Pieces = fn(&str) -> Vec<Piece>;

/// A variable, with its value as it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Variable {
    pub name: String,
    pub value: String,
    /// The ones that it has inside: each is a variable too, with a part of this value.
    pub inside: Vec<String>,
}

/// The variables of an environment or of a folder.
#[derive(Default, Clone)]
pub(crate) struct Variables {
    pub all: Vec<Variable>,
    /// The names that their program keeps as a secret, with all that is inside of each. There can
    /// be one that no variable has here, and that another place gives a value to.
    pub secrets: BTreeSet<String>,
}

impl Variables {
    pub fn extend(&mut self, others: Self) {
        self.all.extend(others.all);
        self.secrets.extend(others.secrets);
    }

    pub fn letters(&self) -> usize {
        let one = |one: &Variable| {
            let inside = one.inside.iter().map(String::len).sum::<usize>();
            one.name.len() + one.value.len() + inside + 64
        };
        let secrets = self.secrets.iter().map(|name| name.len() + 64);
        self.all.iter().map(one).chain(secrets).sum()
    }

    /// What it takes to look for all their names in some secrets, once.
    fn work(&self) -> usize {
        let one = |one: &Variable| one.name.len() * (ends_of_parts(&one.name).count() + 1);
        self.all.iter().map(one).sum()
    }
}

/// Where each name that `name` is inside of ends: `a` and `a.b`, of `a.b.c`.
fn ends_of_parts(name: &str) -> impl Iterator<Item = usize> {
    name.match_indices(['.', INSIDE]).map(|(at, _)| at)
}

/// Whether `name` is one of `secrets`, or is inside of one.
fn is_of(secrets: &BTreeSet<String>, name: &str) -> bool {
    !secrets.is_empty()
        && (secrets.contains(name) || ends_of_parts(name).any(|at| secrets.contains(&name[..at])))
}

/// Whether a variable is a secret, by what its program says of it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kept {
    #[default]
    InClear,
    /// An environment says so, and this is of another place: one can have its server so, and
    /// nothing is sent to one that is a secret. `postman` knows which ones are a server.
    SecretElsewhere,
    Secret,
}

/// What each environment has, with its name.
pub(crate) type Named<T> = Vec<(String, T)>;

const LONGEST_NAME: usize = 120;

/// How much text is read before it is too much: a few variables can name each other, and be
/// named, in more ways than anybody writes.
const MOST_WORK: usize = 1 << 30;

/// What a letter that is written again counts, next to one that is read: all that is written has
/// to fit in the memory, and is read once more.
pub(crate) const AGAIN: usize = 16;

/// What a variable counts in each environment that has it, besides its letters.
const A_ROW: usize = 2048;

/// Variables that are together, by their name.
#[derive(Default)]
struct Together {
    by_name: BTreeMap<String, Known>,
    order: Vec<String>,
    secrets: BTreeSet<String>,
}

struct Known {
    value: String,
    kept: Kept,
    /// The variables that it has inside.
    inside: Vec<String>,
    /// The variables of its value.
    uses: Vec<String>,
    /// Whether it is more than one part of a path: `api/v2`.
    is_many: bool,
    /// Whether it has parameters: `orders?size=1`.
    has_query: bool,
}

/// Whether `text` means something in an address. Here what a variable is worth is one part of a
/// path, with all this encoded.
fn is_many(text: &str) -> bool {
    text.contains(['/', '\\', '?', '#', '%'])
}

impl Together {
    fn new(variables: Variables, pieces: Pieces) -> Self {
        let mut found = Self {
            secrets: variables.secrets,
            ..Self::default()
        };
        for Variable {
            name,
            value,
            inside,
        } in variables.all
        {
            let mut known = Known {
                uses: Vec::new(),
                is_many: false,
                has_query: false,
                value: String::new(),
                kept: Kept::InClear,
                inside,
            };
            // Whatever the order in which it is said.
            if is_of(&found.secrets, &name) {
                known.kept = Kept::Secret;
            }
            for piece in pieces(&value) {
                match piece {
                    Piece::Name(name) => known.uses.push(name),
                    Piece::Text(text) => {
                        known.is_many |= is_many(&text);
                        known.has_query |= text.contains('?');
                    }
                    Piece::Worked { .. } => {}
                }
            }
            known.value = value;
            if found.by_name.insert(name.clone(), known).is_none() {
                found.order.push(name);
            }
        }
        found
    }
}

/// What a variable is in its own value.
enum Itself<'a> {
    /// The same as in any other place.
    AsOthers,
    /// The one of the first levels, so many.
    Above(&'a str, usize),
    /// This text, which has its variables as they are called here.
    Says(&'a str, String),
}

struct Level {
    /// Another one for each, and never 0.
    id: usize,
    own: Together,
    place: Vec<String>,
    /// Which level says what each variable is worth in this one.
    homes: BTreeMap<String, usize>,
}

pub(crate) struct Scopes {
    pieces: Pieces,
    /// Whether a variable that nobody gives a value to is asked for.
    is_asked: fn(&str) -> bool,
    base: Together,
    environments: Vec<(String, Together)>,
    /// The names that some environment keeps as a secret.
    secrets: BTreeSet<String>,
    /// The folders that what is read is in, and the request.
    levels: Vec<Level>,
    last: usize,
    /// What a variable is called here, by its name and by the level that says it: 0 is none.
    names: BTreeMap<(String, usize), String>,
    /// In lowercase.
    taken: BTreeSet<String>,
    /// The number that the next one of each name has, by its name in lowercase.
    next: BTreeMap<String, usize>,
    worked: BTreeMap<String, String>,
    /// The start of an address, and the variable that it is.
    starts: BTreeMap<String, String>,
    /// How the report tells each one that is worked out.
    pub shown: BTreeMap<String, String>,
    /// The variables that have a name of their own, and no value yet: with the level.
    left: Vec<(String, usize, String)>,
    more: Vec<Value>,
    more_of: Vec<Vec<Value>>,
    pub left_out: Vec<LeftOut>,
    work: usize,
}

impl Scopes {
    pub fn new(
        pieces: Pieces,
        is_asked: fn(&str) -> bool,
        base: Variables,
        environments: Named<Variables>,
    ) -> Self {
        // Each one is looked for in its own, in the base's and in those of all.
        let all = environments.iter().map(|(_, own)| own);
        let work = all.chain([&base]).map(|own| own.work().saturating_mul(3));
        let work = work.fold(0, usize::saturating_add);
        let is_too_much = work > MOST_WORK;
        let new = |own: Variables| {
            let own = if is_too_much {
                Variables::default()
            } else {
                own
            };
            Together::new(own, pieces)
        };
        let environments: Vec<_> = environments
            .into_iter()
            .map(|(name, own)| (name, new(own)))
            .collect();
        let secrets = environments.iter().flat_map(|(_, own)| &own.secrets);
        let mut scopes = Self {
            pieces,
            is_asked,
            base: new(base),
            secrets: secrets.cloned().collect(),
            more_of: vec![Vec::new(); environments.len()],
            environments,
            levels: Vec::new(),
            last: 0,
            names: BTreeMap::new(),
            taken: BTreeSet::new(),
            next: BTreeMap::new(),
            worked: BTreeMap::new(),
            starts: BTreeMap::new(),
            shown: BTreeMap::new(),
            left: Vec::new(),
            more: Vec::new(),
            left_out: Vec::new(),
            work,
        };
        // One that its program keeps as a secret is one too where another place says it again.
        for (_, own) in &mut scopes.environments {
            for (name, known) in &mut own.by_name {
                if is_of(&scopes.base.secrets, name) {
                    known.kept = Kept::Secret;
                }
            }
        }
        let environments = scopes.environments.iter_mut().map(|(_, own)| own);
        for own in environments.chain([&mut scopes.base]) {
            for (name, known) in &mut own.by_name {
                if is_of(&scopes.secrets, name) {
                    known.kept = known.kept.max(Kept::SecretElsewhere);
                }
            }
        }
        // Those of everybody keep their name, whatever a folder says.
        let environments = scopes.environments.iter().map(|(_, own)| own);
        let all = [&scopes.base].into_iter().chain(environments);
        let all: Vec<String> = all.flat_map(|one| one.order.clone()).collect();
        for name in all {
            scopes.name_of(&name, 0);
        }
        scopes
    }

    /// Whether so much was read that it was left there.
    pub fn is_too_much(&self) -> bool {
        self.work > MOST_WORK
    }

    /// Counts what is done for `len` letters or rows. `true` when it is already too much.
    pub fn works(&mut self, len: usize) -> bool {
        self.work = self.work.saturating_add(len + 1);
        self.is_too_much()
    }

    /// What is read from now on is in a folder, or in a request, that has these variables.
    pub fn enter(&mut self, mut variables: Variables, place: &[String]) {
        self.last += 1;
        self.works(variables.all.len() * (self.environments.len() + 1));
        // In its own, in those of each level, in the base's and in those of the environments.
        if self.works(variables.work().saturating_mul(self.levels.len() + 3)) {
            variables = Variables::default();
        }
        let mut own = Together::new(variables, self.pieces);
        for (name, known) in &mut own.by_name {
            let above = self.levels.iter().map(|level| &level.own.secrets);
            if above
                .chain([&self.base.secrets])
                .any(|secrets| is_of(secrets, name))
            {
                known.kept = Kept::Secret;
            } else if is_of(&self.secrets, name) {
                known.kept = known.kept.max(Kept::SecretElsewhere);
            }
        }
        self.levels.push(Level {
            id: self.last,
            own,
            place: place.to_vec(),
            homes: BTreeMap::new(),
        });
        let depth = self.levels.len();
        // Each one arrives, also when nothing uses it.
        for name in self.levels[depth - 1].own.order.clone() {
            self.name_of(&name, depth);
        }
        self.settle();
    }

    pub fn leave(&mut self) {
        self.levels.pop();
    }

    /// Whether a variable can be worth something here that it is not above.
    pub fn has_own(&self) -> bool {
        let own = self.levels.last();
        own.is_some_and(|level| !level.own.order.is_empty())
    }

    /// `text` with its variables as they are called here.
    pub fn text(&mut self, text: &str) -> String {
        let now = self.written(text, self.levels.len(), Itself::AsOthers);
        self.settle();
        now
    }

    /// The address of a request, as `text` writes a text. A variable of its path that is more than
    /// one part of it, `{{host}}/{{api}}/orders` where `api` is `rest/v2`, would be sent as one:
    /// the address starts with another one there, which is `{{host}}/{{api}}`, because what an
    /// address starts with is sent as it is. Where that cannot be, the second says which ones.
    /// `has_query`: more parameters go after it.
    pub fn address(&mut self, text: &str, has_query: bool) -> (String, Vec<String>) {
        let mut pieces = (self.pieces)(text);
        let depth = self.levels.len();
        let mut many = Vec::new();
        for at in in_path(&pieces) {
            if let Some(Piece::Name(name)) = pieces.get(at)
                && self.is_any(name, depth, |known, _| known.is_many)
            {
                many.push((at, name.clone()));
            }
        }
        let Some((last, _)) = many.last() else {
            return (self.text(text), Vec::new());
        };
        let rest = pieces.split_off(last + 1);
        let start = if self.can_start(&pieces, depth, has_query) {
            many.clear();
            self.start_of(pieces, depth)
        } else {
            self.together(pieces, depth, &Itself::AsOthers)
        };
        let rest = self.together(rest, depth, &Itself::AsOthers);
        self.settle();
        let many = many.into_iter().map(|(_, name)| self.name_of(&name, depth));
        (start + &rest, many.collect())
    }

    /// Whether `text` is more than one part of a path, or can be.
    pub fn is_many(&mut self, text: &str) -> bool {
        let depth = self.levels.len();
        (self.pieces)(text).iter().any(|piece| match piece {
            Piece::Text(text) => is_many(text),
            Piece::Name(name) => self.is_any(name, depth, |known, _| known.is_many),
            Piece::Worked { .. } => false,
        })
    }

    /// Whether a variable can be all of `pieces`: a secret in it would make a secret of it all,
    /// and the server that is asked is never one. Nor does an address have two `?`.
    fn can_start(&mut self, pieces: &[Piece], depth: usize, has_query: bool) -> bool {
        pieces.iter().all(|piece| match piece {
            // `/:id` has a value of its own.
            Piece::Text(text) => !text.contains("/:") && in_address(text).is_empty(),
            Piece::Name(name) => !self.is_any(name, depth, |known, name| {
                // An address is no secret because of its name.
                let is_address = known.value.contains("://");
                known.kept == Kept::Secret
                    || (has_query && known.has_query)
                    || !in_address(&known.value).is_empty()
                    || (!is_address
                        && (known.kept == Kept::SecretElsewhere || is_secret_name(name)))
            }),
            Piece::Worked { .. } => false,
        })
    }

    /// The variable that is all of `pieces`.
    fn start_of(&mut self, pieces: Vec<Piece>, depth: usize) -> String {
        let mut names = Vec::new();
        for piece in &pieces {
            if let Piece::Name(name) = piece {
                // Each on its own: next to another, a secret does not look like one.
                names.push(for_people(&name.replace(INSIDE, ".")));
            }
        }
        let value = self.together(pieces, depth, &Itself::AsOthers);
        if let Some(there) = self.starts.get(&value) {
            return format!("{{{{{there}}}}}");
        }
        let mut base = as_variable(&names.join("_"));
        base.truncate(LONGEST_NAME);
        let now = self.free(&base);
        self.more.push(row(&now, &value, Kept::InClear, Vec::new()));
        self.left_out.push(LeftOut {
            place: Vec::new(),
            what: What::Renamed {
                from: names.join(" + "),
                to: now.clone(),
            },
        });
        let whole = format!("{{{{{now}}}}}");
        self.starts.insert(value, now);
        whole
    }

    /// Whether what `name` is worth in the first `depth` levels has any value that is `such`, in
    /// itself or in the variables that it is made of.
    fn is_any(&mut self, name: &str, depth: usize, such: impl Fn(&Known, &str) -> bool) -> bool {
        let mut seen = BTreeSet::from([(name.to_owned(), depth)]);
        let mut left = vec![(name.to_owned(), depth)];
        while let Some((one, from)) = left.pop() {
            let at = self.given_by(&one, from);
            let environments = self.environments.iter().map(|(_, own)| own);
            let mut all: Vec<&Together> = [&self.base].into_iter().chain(environments).collect();
            if at > 0 {
                all = vec![&self.levels[at - 1].own];
            }
            let envs = all.len();
            let known = all.iter().filter_map(|own| own.by_name.get(&one));
            let known: Vec<&Known> = known.collect();
            if known.iter().any(|known| such(known, &one)) {
                return true;
            }
            let uses = known.iter().flat_map(|known| known.uses.clone());
            let uses: Vec<String> = uses.collect();
            if self.works(envs + uses.iter().map(String::len).sum::<usize>()) {
                break;
            }
            for used in uses {
                // One that names itself is the one of above.
                let from = if used == one { at.max(1) - 1 } else { depth };
                let next = (used, from);
                if seen.insert(next.clone()) {
                    left.push(next);
                }
            }
        }
        false
    }

    /// Which level of the first `depth` gives `name` a value: 0 is none of them.
    fn given_by(&self, name: &str, depth: usize) -> usize {
        let has_it = |level: &Level| level.own.by_name.contains_key(name);
        let at = self.levels[..depth].iter().rposition(has_it);
        at.map_or(0, |at| at + 1)
    }

    /// The level that decides what `name` is worth in the first `depth`: the one that gives it a
    /// value, or a deeper one that gives it to a variable that its value has.
    fn home(&mut self, name: &str, depth: usize) -> usize {
        if self.levels[..depth]
            .iter()
            .all(|one| one.own.order.is_empty())
        {
            return 0;
        }
        if let Some(home) = self.levels[depth - 1].homes.get(name) {
            return *home;
        }
        let mut home = 0;
        let mut seen = BTreeSet::from([(name.to_owned(), depth)]);
        let mut left = vec![(name.to_owned(), depth)];
        while let Some((one, from)) = left.pop() {
            let at = self.given_by(&one, from);
            home = home.max(at);
            let mut uses: Vec<String> = Vec::new();
            if at > 0 {
                let own = self.levels[at - 1].own.by_name.get(&one);
                uses.extend(own.into_iter().flat_map(|known| known.uses.clone()));
            } else {
                let environments = self.environments.iter().map(|(_, own)| own);
                let all = [&self.base].into_iter().chain(environments);
                let known = all.filter_map(|own| own.by_name.get(&one));
                uses.extend(known.flat_map(|known| known.uses.clone()));
            }
            let envs = self.environments.len();
            if self.works(envs + uses.iter().map(String::len).sum::<usize>()) {
                break;
            }
            for used in uses {
                // One that names itself is the one of above.
                let next = if used != one {
                    (used, depth)
                } else if at > 0 {
                    (used, at - 1)
                } else {
                    continue;
                };
                if seen.insert(next.clone()) {
                    left.push(next);
                }
            }
        }
        self.levels[depth - 1].homes.insert(name.to_owned(), home);
        home
    }

    /// The first of `base`, `base_2`… that no other has.
    fn free(&mut self, base: &str) -> String {
        let mut name = base.to_owned();
        // From the last one: those before it are taken, and go on being so.
        let next = self.next.entry(base.to_lowercase()).or_insert(2);
        while !self.taken.insert(name.to_lowercase()) {
            name = format!("{base}_{next}");
            *next += 1;
        }
        name
    }

    /// What `name` is called here, where the first `depth` levels say what it is worth.
    fn name_of(&mut self, name: &str, depth: usize) -> String {
        let home = self.home(name, depth);
        let id = home.checked_sub(1).map_or(0, |at| self.levels[at].id);
        let key = (name.to_owned(), id);
        if let Some(there) = self.names.get(&key) {
            return there.clone();
        }
        let was = name.replace(INSIDE, ".");
        // Somebody can paste a secret there too, and a name is in the files.
        let from = for_people(&was);
        let can_stay = is_variable_name(&was) && was.len() <= LONGEST_NAME && from == was;
        let mut base = if can_stay {
            was.clone()
        } else {
            as_variable(&from)
        };
        // What says that it is a secret goes on saying it: `contraseña` is `contrase_a`.
        if is_secret_name(&was) && !is_secret_name(&base) {
            base = format!("secret_{base}");
        }
        let now = self.free(&base);
        self.names.insert(key, now.clone());
        if home > 0 {
            self.left_out.push(LeftOut {
                place: self.levels[home - 1].place.clone(),
                what: What::FolderVariableMoved {
                    from,
                    to: now.clone(),
                },
            });
            self.left.push((name.to_owned(), home, now.clone()));
        } else {
            if now != was {
                let to = now.clone();
                self.left_out.push(LeftOut {
                    place: Vec::new(),
                    what: What::Renamed { from, to },
                });
            }
            self.works(self.environments.len());
            let mut all = self.environments.iter().map(|(_, own)| own);
            let has_a_value = self.base.by_name.contains_key(name)
                || all.any(|own| own.by_name.contains_key(name));
            if !has_a_value && (self.is_asked)(name) {
                self.more.push(row(&now, "", Kept::Secret, Vec::new()));
            }
        }
        now
    }

    /// Gives a value to each one that has a name of its own.
    fn settle(&mut self) {
        while let Some((name, home, now)) = self.left.pop() {
            if self.is_too_much() {
                return self.left.clear();
            }
            let at = self.given_by(&name, home);
            if at > 0 {
                let own = self.levels[at - 1].own.by_name.get(&name);
                let own = own.map(|one| (one.value.clone(), one.kept, one.inside.clone()));
                let Some((value, kept, inside)) = own else {
                    continue;
                };
                let value = self.written(&value, home, Itself::Above(&name, at - 1));
                self.works(value.len() * AGAIN);
                let with = self.with(&name, &inside, at, home);
                self.more.push(row(&now, &value, kept, with));
                continue;
            }
            // One of everybody's, made of another that is not: a copy of it in each environment.
            if let Some((value, kept, inside)) = self.of_base(&name) {
                let value = self.written(&value, home, Itself::AsOthers);
                self.works(value.len() * AGAIN);
                let with = self.with(&name, &inside, 0, home);
                self.more.push(row(&now, &value, kept, with));
            }
            for n in 0..self.environments.len() {
                if let Some((value, kept, inside)) = self.of_environment(n, &name, home) {
                    self.works(value.len() * AGAIN);
                    let with = self.with(&name, &inside, 0, home);
                    self.more_of[n].push(row(&now, &value, kept, with));
                }
            }
        }
    }

    /// The others that have a part of what `name` is worth in the first `depth` levels, or all of
    /// it, as they are called here: the ones `inside` it, and the one that it is a copy of, where
    /// only the first `at` levels say what it is made of.
    fn with(&mut self, name: &str, inside: &[String], at: usize, depth: usize) -> Vec<String> {
        let mut with = Vec::new();
        if at != depth {
            with.push(self.name_of(name, at));
        }
        for part in inside {
            with.push(self.name_of(part, depth));
        }
        let letters: usize = with.iter().map(String::len).sum();
        self.works(letters * AGAIN + with.len() * A_ROW);
        with
    }

    fn of_base(&self, name: &str) -> Option<(String, Kept, Vec<String>)> {
        let own = self.base.by_name.get(name)?;
        Some((own.value.clone(), own.kept, own.inside.clone()))
    }

    /// What an environment gives `name`, as it is written in the first `depth` levels. One that
    /// names itself has there the one of the base.
    fn of_environment(
        &mut self,
        n: usize,
        name: &str,
        depth: usize,
    ) -> Option<(String, Kept, Vec<String>)> {
        let own = self.environments[n].1.by_name.get(name)?;
        let (value, mut kept, inside) = (own.value.clone(), own.kept, own.inside.clone());
        let names_itself = own.uses.iter().any(|used| used == name);
        let itself = match self.of_base(name).filter(|_| names_itself) {
            Some((base, of_base, _)) => {
                kept = kept.max(of_base);
                Itself::Says(name, self.written(&base, depth, Itself::AsOthers))
            }
            None => Itself::AsOthers,
        };
        Some((self.written(&value, depth, itself), kept, inside))
    }

    /// `text` as it is written in the first `depth` levels, when it is the value of `itself`.
    fn written(&mut self, text: &str, depth: usize, itself: Itself<'_>) -> String {
        if self.works(text.len()) {
            return String::new();
        }
        self.together((self.pieces)(text), depth, &itself)
    }

    /// The same, of a text in its pieces.
    fn together(&mut self, pieces: Vec<Piece>, depth: usize, itself: &Itself<'_>) -> String {
        let mut now = String::new();
        for piece in pieces {
            match piece {
                Piece::Text(text) => now.push_str(&text),
                Piece::Name(name) => {
                    let depth = match itself {
                        Itself::Says(own, says) if *own == name => {
                            now.push_str(says);
                            continue;
                        }
                        Itself::Above(own, above) if *own == name => *above,
                        Itself::Says(..) | Itself::Above(..) | Itself::AsOthers => depth,
                    };
                    now.push_str(&format!("{{{{{}}}}}", self.name_of(&name, depth)));
                }
                Piece::Worked {
                    called,
                    shown,
                    whole,
                } => {
                    let called = self.worked_out(&called, shown, whole);
                    now.push_str(&format!("{{{{{called}}}}}"));
                }
            }
        }
        now
    }

    /// `$uuid`, and `$uuid_2` for another one that is not written the same.
    fn worked_out(&mut self, called: &str, shown: String, whole: String) -> String {
        if let Some(there) = self.worked.get(&whole) {
            return there.clone();
        }
        let base = format!("${}", as_variable(&for_people(called)));
        let mut name = base.clone();
        let next = self.next.entry(base.to_lowercase()).or_insert(2);
        while self.shown.contains_key(&name) {
            name = format!("{base}_{next}");
            *next += 1;
        }
        self.shown.insert(name.clone(), shown);
        self.worked.insert(whole, name.clone());
        name
    }

    /// The variables of everybody, and those of each environment, as Postman's files have them.
    pub fn rows(&mut self) -> (Vec<Value>, Named<Vec<Value>>) {
        self.levels.clear();
        let mut base = Vec::new();
        for name in self.base.order.clone() {
            if let Some((value, kept, inside)) = self.of_base(&name) {
                let value = self.written(&value, 0, Itself::AsOthers);
                let with = self.with(&name, &inside, 0, 0);
                base.push(row(&self.name_of(&name, 0), &value, kept, with));
            }
        }
        base.append(&mut self.more);
        // Each environment has all of them, and its own.
        let letters = |one: &Value| {
            let with = one["with"].as_array().into_iter().flatten();
            let all = with.chain([&one["value"]]).filter_map(Value::as_str);
            all.map(str::len).sum::<usize>()
        };
        let letters: usize = base.iter().map(letters).sum();
        let one = letters * AGAIN + base.len() * A_ROW;
        let own = self.environments.iter().map(|(_, own)| own.order.len());
        let own = own.chain(self.more_of.iter().map(Vec::len)).sum::<usize>();
        let all = one.saturating_mul(self.environments.len());
        if self.works(all.saturating_add(own * A_ROW)) {
            return (Vec::new(), Vec::new());
        }
        let mut environments = Vec::new();
        for n in 0..self.environments.len() {
            let mut rows = Vec::new();
            for name in self.environments[n].1.order.clone() {
                if let Some((value, kept, inside)) = self.of_environment(n, &name, 0) {
                    let with = self.with(&name, &inside, 0, 0);
                    rows.push(row(&self.name_of(&name, 0), &value, kept, with));
                }
            }
            rows.append(&mut self.more_of[n]);
            environments.push((self.environments[n].0.clone(), rows));
        }
        // One that is asked for can be named only there.
        base.append(&mut self.more);
        if environments.is_empty() {
            let halves = self.halves(&[], &base);
            self.ask_for(&halves, &mut base, &[]);
        }
        for (name, rows) in &mut environments {
            let halves = self.halves(&base, rows);
            self.ask_for(&halves, rows, &[for_people(name)]);
        }
        (base, environments)
    }

    /// The variables made of a secret that nobody has said yet, which would be left without it:
    /// `Bearer {{token}}` is no `Bearer `. `rows` say what `base` does not, or says otherwise.
    fn halves(&mut self, base: &[Value], rows: &[Value]) -> BTreeSet<String> {
        let mut users: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut asked = Vec::new();
        let mut len = 0;
        let mut all: BTreeMap<&str, (&str, bool)> = BTreeMap::new();
        for one in base.iter().chain(rows) {
            let name = one["key"].as_str().unwrap_or_default();
            let value = one["value"].as_str().unwrap_or_default();
            all.insert(name, (value, one["type"] == "secret"));
            len += value.len() + 1;
        }
        if self.works(len) {
            return BTreeSet::new();
        }
        for (name, (value, is_secret)) in &all {
            if value.is_empty() && *is_secret {
                asked.push(*name);
            }
            for used in variable_names(value) {
                users.entry(used).or_default().push(name);
            }
        }
        let mut found = BTreeSet::new();
        while let Some(name) = asked.pop() {
            for user in users.remove(name).unwrap_or_default() {
                if found.insert(user.to_owned()) {
                    asked.push(user);
                }
            }
        }
        found
    }

    /// Each one of `names` is a secret that nobody has said yet, in `rows`.
    fn ask_for(&mut self, names: &BTreeSet<String>, rows: &mut Vec<Value>, place: &[String]) {
        let mut left = names.clone();
        for one in rows.iter_mut() {
            let name = one["key"].as_str().unwrap_or_default().to_owned();
            if names.contains(&name) {
                // The others have what is written of it.
                let with = one["with"].take();
                *one = row(&name, "", Kept::Secret, Vec::new());
                if !with.is_null() {
                    one["with"] = with;
                }
                left.remove(&name);
            }
        }
        let new = |name: &String| row(name, "", Kept::Secret, Vec::new());
        rows.extend(left.iter().map(new));
        for name in names {
            self.left_out.push(LeftOut {
                place: place.to_vec(),
                what: What::Nested(name.clone()),
            });
        }
    }
}

/// Which of `pieces` are in the path of the address that they are.
fn in_path(pieces: &[Piece]) -> Range<usize> {
    // With one letter for each variable, so that what is around them is read together.
    let mut whole = String::new();
    let mut starts = Vec::new();
    for piece in pieces {
        starts.push(whole.len());
        match piece {
            Piece::Text(text) => whole.push_str(text),
            Piece::Name(_) | Piece::Worked { .. } => whole.push('x'),
        }
    }
    let end = whole.find(['?', '#']).unwrap_or(whole.len());
    let scheme = whole[..end].find("://").map_or(0, |at| at + 3);
    let path = whole[scheme..end].find('/').map_or(end, |at| scheme + at);
    let first = starts.partition_point(|at| *at < path);
    let last = starts.partition_point(|at| *at < end);
    first..last
}

/// A variable as Postman has it, and two things more that `postman` reads of these files alone.
fn row(name: &str, value: &str, kept: Kept, with: Vec<String>) -> Value {
    let kind = match kept {
        Kept::Secret => "secret",
        Kept::InClear | Kept::SecretElsewhere => "default",
    };
    let mut row = json!({ "key": name, "value": value, "type": kind });
    if kept == Kept::SecretElsewhere {
        row["secretElsewhere"] = Value::Bool(true);
    }
    if !with.is_empty() {
        row["with"] = with.into();
    }
    row
}
