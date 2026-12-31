//! The variables that have a value only in a folder or in a request. Here all are of an
//! environment, so each one gets a name of its own there, and where it was has that name: a
//! request that said `{{host}}` in a folder with its own `host` never goes to another's.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::collections::is_variable_name;
use crate::made_up;
use crate::postman::{A_ROW, AGAIN, LeftOut, What, Work, as_variable, for_people};
use crate::secrets::is_secret_name;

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
        uses: Vec<Used>,
    },
    /// The same, of what is made up here too when it is sent (ADR-008): its name, with its `$`.
    MadeUp {
        name: String,
        shown: String,
    },
    /// The same, of a secret that its program keeps in another place, or asks for: here it is
    /// asked for too.
    Kept {
        called: String,
        shown: String,
        whole: String,
        uses: Vec<Used>,
    },
    /// Two braces that start no variable there: with a name between them they would be one here.
    Braces,
}

/// A variable that is given to something that is worked out: where that is a credential, what it is
/// made of is one too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Used {
    pub name: String,
    /// Whether it is given as something whose name says that it is a secret.
    pub is_secret: bool,
}

impl Piece {
    /// What is text for a program where two braces start nothing.
    pub fn of_text(text: &str) -> Vec<Self> {
        let mut found = Vec::new();
        for (n, part) in text.split("{{").enumerate() {
            if n > 0 {
                found.push(Self::Braces);
            }
            if !part.is_empty() {
                found.push(Self::Text(part.to_owned()));
            }
        }
        found
    }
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
    /// The names that are here what an environment says, whatever the folders above do.
    pub of_environments: BTreeSet<String>,
}

impl Variables {
    pub fn extend(&mut self, others: Self) {
        self.all.extend(others.all);
        self.secrets.extend(others.secrets);
        self.of_environments.extend(others.of_environments);
    }

    pub fn letters(&self) -> usize {
        let one = |one: &Variable| {
            let inside = one.inside.iter().map(String::len).sum::<usize>();
            one.name.len() + one.value.len() + inside + 64
        };
        let names = self.secrets.iter().chain(&self.of_environments);
        let names = names.map(|name| name.len() + 64);
        self.all.iter().map(one).chain(names).sum()
    }

    /// What it takes to have what they are worth in its pieces.
    fn pieces(&self) -> usize {
        self.all.iter().map(|one| pieces_of(&one.value)).sum()
    }

    /// What it takes to look for all their names in some secrets, once.
    fn work(&self) -> usize {
        let one = |one: &Variable| one.name.len() * (ends_of_parts(&one.name).count() + 1);
        self.all.iter().map(one).sum()
    }
}

/// What the pieces of `text` take: each one is much larger than the two letters that it can be.
fn pieces_of(text: &str) -> usize {
    text.matches("{{").count() * A_PIECE
}

/// The variables of `text`, which is written as it is here.
fn names_in(text: &str) -> impl Iterator<Item = &str> {
    let after = text.split("{{").skip(1);
    after.filter_map(|after| after.split_once("}}").map(|(name, _)| name))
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
    /// Another place says so, and not this one: one can have its server so, and
    /// nothing is sent to one that is a secret. `postman` knows which ones are a server.
    SecretElsewhere,
    Secret,
}

/// What each environment has, with its name.
pub(crate) type Named<T> = Vec<(String, T)>;

const LONGEST_NAME: usize = 120;

/// What a piece of a text counts, besides its letters.
const A_PIECE: usize = 128;

/// Variables that are together, by their name.
#[derive(Default)]
struct Together {
    by_name: BTreeMap<String, Known>,
    order: Vec<String>,
    secrets: BTreeSet<String>,
    of_environments: BTreeSet<String>,
}

struct Known {
    value: String,
    kept: Kept,
    /// The variables that it has inside.
    inside: Vec<String>,
    /// The variables of its value.
    uses: Vec<String>,
    /// Those that are given to what is worked out in it.
    given: Vec<String>,
    /// Whether it is more than one part of a path: `api/v2`.
    is_many: bool,
}

impl Known {
    /// The variables that its value has, or that something in it is given.
    fn made_of(&self) -> impl Iterator<Item = String> {
        self.uses.iter().chain(&self.given).cloned()
    }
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
            of_environments: variables.of_environments,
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
                given: Vec::new(),
                is_many: false,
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
                    Piece::Text(text) => known.is_many |= is_many(&text),
                    Piece::Worked { uses, .. } | Piece::Kept { uses, .. } => {
                        known.given.extend(uses.into_iter().map(|one| one.name));
                    }
                    Piece::MadeUp { .. } | Piece::Braces => {}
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
    /// The variable that is worth two braces, when there is one.
    braces: Option<String>,
    /// How the report tells each one that is worked out.
    pub shown: BTreeMap<String, String>,
    /// What each one that is worked out, or asked for, is made of: all as they are called here.
    pub made_of: BTreeMap<String, BTreeSet<String>>,
    /// Those that are given somewhere as a secret.
    pub given_as_secrets: BTreeSet<String>,
    /// The variables that have a name of their own, and no value yet: with the level.
    left: Vec<(String, usize, String)>,
    more: Vec<Value>,
    more_of: Vec<Vec<Value>>,
    pub left_out: Vec<LeftOut>,
    work: Work,
}

impl Scopes {
    /// With the names that some folder or request keeps as a secret, `of_folders`.
    pub fn new(
        pieces: Pieces,
        is_asked: fn(&str) -> bool,
        base: Variables,
        environments: Named<Variables>,
        of_folders: BTreeSet<String>,
    ) -> Self {
        // Each one is looked for in its own, in the base's and in those of all.
        let all = environments.iter().map(|(_, own)| own);
        let one = |own: &Variables| own.work().saturating_mul(3).saturating_add(own.pieces());
        let all = all.chain([&base]).map(one);
        let mut work = Work::default();
        let is_too_much = work.adds(all.fold(0, usize::saturating_add));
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
        let secrets = secrets.chain(&of_folders);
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
            braces: None,
            shown: BTreeMap::new(),
            made_of: BTreeMap::new(),
            given_as_secrets: BTreeSet::new(),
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
        self.work.is_too_much()
    }

    /// Counts what is done for `len` letters or rows. `true` when it is already too much.
    pub fn works(&mut self, len: usize) -> bool {
        self.work.adds(len)
    }

    /// What is read from now on is in a folder, or in a request, that has these variables.
    pub fn enter(&mut self, mut variables: Variables, place: &[String]) {
        self.last += 1;
        self.works(variables.all.len() * (self.environments.len() + 1));
        // In its own, in those of each level, in the base's and in those of the environments.
        let names = variables.work().saturating_mul(self.levels.len() + 3);
        if self.works(names.saturating_add(variables.pieces())) {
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
        own.is_some_and(|Level { own, .. }| {
            !own.order.is_empty() || !own.of_environments.is_empty()
        })
    }

    /// `text` with its variables as they are called here.
    pub fn text(&mut self, text: &str) -> String {
        let now = self.written(text, self.levels.len(), Itself::AsOthers);
        self.settle();
        now
    }

    /// `text` with those of its variables that have a value, as they are called here, when it has
    /// any. It may be sent by nobody: of what is worked out in it there is only what it is given.
    pub fn known(&mut self, text: &str) -> Option<String> {
        if self.works(text.len() + pieces_of(text)) {
            return None;
        }
        let pieces = (self.pieces)(text);
        // A program can write its variables in another way than the one that is counted above.
        if self.works(pieces.len() * A_PIECE) {
            return None;
        }
        let depth = self.levels.len();
        let mut now = String::new();
        let mut has_any = false;
        for piece in pieces {
            match piece {
                Piece::Text(text) => now.push_str(&text),
                Piece::Name(name) => {
                    self.works(self.environments.len());
                    if self.given_by(&name, depth) > 0 || self.is_of_all(&name) {
                        has_any = true;
                        now.push_str(&format!("{{{{{}}}}}", self.name_of(&name, depth)));
                    }
                }
                Piece::Worked { uses, .. } | Piece::Kept { uses, .. } => {
                    for name in self.with_a_value(uses, depth) {
                        has_any = true;
                        now.push_str(&format!("{{{{{name}}}}}"));
                    }
                }
                Piece::MadeUp { .. } | Piece::Braces => {}
            }
        }
        self.settle();
        has_any.then_some(now)
    }

    /// Whether `name` has a value that is of no folder.
    fn is_of_all(&self, name: &str) -> bool {
        let mut all = self.environments.iter().map(|(_, own)| own);
        self.base.by_name.contains_key(name) || all.any(|own| own.by_name.contains_key(name))
    }

    /// Those of `uses` that have a value in the first `depth` levels, as they are called here.
    fn with_a_value(&mut self, uses: Vec<Used>, depth: usize) -> Vec<String> {
        let mut found = Vec::new();
        for Used { name, is_secret } in uses {
            if self.works(self.environments.len() + A_PIECE) {
                break;
            }
            if self.given_by(&name, depth) == 0 && !self.is_of_all(&name) {
                continue;
            }
            let now = self.name_of(&name, depth);
            if is_secret {
                self.given_as_secrets.insert(now.clone());
            }
            found.push(now);
        }
        found
    }

    /// `called`, which is worked out or asked for, is made of `uses`.
    fn is_made_of(&mut self, called: &str, uses: Vec<Used>, depth: usize) {
        let own = self.with_a_value(uses, depth);
        if !own.is_empty() {
            let all = self.made_of.entry(called.to_owned()).or_default();
            all.extend(own);
        }
    }

    /// Whether `text` is more than one part of a path, or can be.
    pub fn is_many(&mut self, text: &str) -> bool {
        let depth = self.levels.len();
        (self.pieces)(text).iter().any(|piece| match piece {
            Piece::Text(text) => is_many(text),
            Piece::Name(name) => self.has_many(name, depth),
            Piece::Worked { .. } | Piece::MadeUp { .. } | Piece::Kept { .. } | Piece::Braces => {
                false
            }
        })
    }

    /// Whether what `name` is worth in the first `depth` levels is so, in itself or in the
    /// variables that it is made of.
    fn has_many(&mut self, name: &str, depth: usize) -> bool {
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
            if known.iter().any(|known| known.is_many) {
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
        let at = self.told_by(name, depth);
        let gives = |at: usize| self.levels[at - 1].own.by_name.contains_key(name);
        if at > 0 && gives(at) { at } else { 0 }
    }

    /// The same, or the level that says that `name` is what the environments say.
    fn told_by(&self, name: &str, depth: usize) -> usize {
        let has_it = |Level { own, .. }: &Level| {
            own.by_name.contains_key(name) || own.of_environments.contains(name)
        };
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
            // What is made of one that is another here is another too.
            home = home.max(if one == name {
                at
            } else {
                self.told_by(&one, from)
            });
            let mut uses: Vec<String> = Vec::new();
            if at > 0 {
                let own = self.levels[at - 1].own.by_name.get(&one);
                uses.extend(own.into_iter().flat_map(Known::made_of));
            } else {
                let environments = self.environments.iter().map(|(_, own)| own);
                let all = [&self.base].into_iter().chain(environments);
                let known = all.filter_map(|own| own.by_name.get(&one));
                uses.extend(known.flat_map(Known::made_of));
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
            if !self.is_of_all(name) && (self.is_asked)(name) {
                self.more.push(row(&now, "", Kept::Secret, Vec::new()));
            }
        }
        now
    }

    /// What a variable of everybody's is called here, when there is one.
    pub fn called(&self, name: &str) -> Option<String> {
        self.names.get(&(name.to_owned(), 0)).cloned()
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
                let with = self.with(&name, &value, &inside, [at, home]);
                self.more.push(row(&now, &value, kept, with));
                continue;
            }
            // One of everybody's, made of another that is not: a copy of it in each environment.
            if let Some((value, kept, inside)) = self.of_base(&name) {
                let value = self.written(&value, home, Itself::AsOthers);
                self.works(value.len() * AGAIN);
                let with = self.with(&name, &value, &inside, [0, home]);
                self.more.push(row(&now, &value, kept, with));
            }
            for n in 0..self.environments.len() {
                if let Some((value, kept, inside)) = self.of_environment(n, &name, home) {
                    self.works(value.len() * AGAIN);
                    let with = self.with(&name, &value, &inside, [0, home]);
                    self.more_of[n].push(row(&now, &value, kept, with));
                }
            }
        }
    }

    /// The others that have a part of what `name` is worth in the first `depth` levels, or all of
    /// it, as they are called here: the ones `inside` it, the one that it is a copy of, where only
    /// the first `at` levels say what it is made of, and what is given to all that is worked out in
    /// its `value`, as it is written here.
    fn with(
        &mut self,
        name: &str,
        value: &str,
        inside: &[String],
        [at, depth]: [usize; 2],
    ) -> Vec<String> {
        let mut with = Vec::new();
        if at != depth {
            with.push(self.name_of(name, at));
        }
        for part in inside {
            with.push(self.name_of(part, depth));
        }
        if !self.made_of.is_empty() {
            let own = self.name_of(name, depth);
            let worked: BTreeSet<&str> = names_in(value).collect();
            let given = worked.into_iter().filter_map(|one| self.made_of.get(one));
            let given = given.flatten().filter(|one| **one != own);
            with.extend(given.cloned());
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
        if self.works(text.len() + pieces_of(text)) {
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
                    uses,
                } => {
                    let called = self.worked_out(&called, shown, whole);
                    self.is_made_of(&called, uses, depth);
                    now.push_str(&format!("{{{{{called}}}}}"));
                }
                Piece::MadeUp { name, shown } => {
                    // Where nothing is made up it is a variable, and is told so.
                    now.push_str(&format!("{{{{{name}}}}}"));
                    self.shown.entry(name).or_insert(shown);
                }
                Piece::Kept {
                    called,
                    shown,
                    whole,
                    uses,
                } => {
                    let called = self.kept(&called, shown, whole);
                    self.is_made_of(&called, uses, depth);
                    now.push_str(&format!("{{{{{called}}}}}"));
                }
                Piece::Braces => {
                    let called = self.braces();
                    now.push_str(&format!("{{{{{called}}}}}"));
                }
            }
        }
        now
    }

    /// `$uuid`, and `$uuid_2` for another one that is not written the same. Never what is made up
    /// here with the same name: it would be sent, and nobody knows that it is the same thing.
    fn worked_out(&mut self, called: &str, shown: String, whole: String) -> String {
        if let Some(there) = self.worked.get(&whole) {
            return there.clone();
        }
        let mut base = format!("${}", as_variable(&for_people(called)));
        if made_up::is_one(&base) {
            // What is after a dot is only a label here, and there it can be another thing.
            base = base.replace('.', "_");
        }
        let mut name = base.clone();
        let next = self.next.entry(base.to_lowercase()).or_insert(2);
        while self.shown.contains_key(&name) || made_up::is_one(&name) {
            name = format!("{base}_{next}");
            *next += 1;
        }
        self.shown.insert(name.clone(), shown);
        self.worked.insert(whole, name.clone());
        name
    }

    /// A variable for a secret that is not here: the same one each time that it is written.
    fn kept(&mut self, called: &str, shown: String, whole: String) -> String {
        if let Some(there) = self.worked.get(&whole) {
            return there.clone();
        }
        let name = self.free(&as_variable(&for_people(called)));
        self.more.push(row(&name, "", Kept::Secret, Vec::new()));
        self.left_out.push(LeftOut {
            place: Vec::new(),
            what: What::Dynamic {
                from: shown,
                to: name.clone(),
            },
        });
        self.worked.insert(whole, name.clone());
        name
    }

    /// The variable that is worth two braces: what one is worth is never read again.
    fn braces(&mut self) -> String {
        if let Some(there) = &self.braces {
            return there.clone();
        }
        let name = self.free("braces");
        self.more.push(row(&name, "{{", Kept::InClear, Vec::new()));
        self.left_out.push(LeftOut {
            place: Vec::new(),
            what: What::Renamed {
                from: "{{".to_owned(),
                to: name.clone(),
            },
        });
        self.braces = Some(name.clone());
        name
    }

    /// The variables of everybody, and those of each environment, as Postman's files have them.
    pub fn rows(&mut self) -> (Vec<Value>, Named<Vec<Value>>) {
        self.levels.clear();
        let mut base = Vec::new();
        for name in self.base.order.clone() {
            if let Some((value, kept, inside)) = self.of_base(&name) {
                let value = self.written(&value, 0, Itself::AsOthers);
                let with = self.with(&name, &value, &inside, [0, 0]);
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
                    let with = self.with(&name, &value, &inside, [0, 0]);
                    rows.push(row(&self.name_of(&name, 0), &value, kept, with));
                }
            }
            rows.append(&mut self.more_of[n]);
            environments.push((self.environments[n].0.clone(), rows));
        }
        // One that is asked for can be named only there.
        base.append(&mut self.more);
        (base, environments)
    }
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
