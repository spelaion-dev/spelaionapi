//! What requests took of their answers, for the ones sent after them (`docs/capture.md`), only in
//! memory: one can be a session, and a secret is never written to a file. Each environment has
//! its own, and none goes to another. Kept apart so that a change here needs a person
//! (`.github/CODEOWNERS`).

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use spelaion_files::Secret;

use super::NotTaken;
use crate::secrets::{is_secret_name, may_be_secret};

/// Of each who takes them in an environment. The oldest go first.
const MOST: usize = 1000;

/// Whether `value` can be shown when nobody said that it is a secret: neither its name nor its
/// shape say so.
pub(crate) fn may_be_shown(name: &str, value: &str) -> bool {
    !is_secret_name(name) && !may_be_secret(name, value)
}

/// Who has the request that takes a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Whose {
    Person,
    /// The team whose folder this is.
    Team(PathBuf),
}

/// From where a request takes values, and looks for the ones that were taken.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    /// The environment's key. `None`: in none.
    pub environment: Option<String>,
    /// Whether that environment is a team's: only its requests and the person's are sent there.
    pub is_teams: bool,
    pub whose: Whose,
}

impl Place {
    fn reads(&self, one: &Captured) -> bool {
        self.is_teams || one.whose == Whose::Person || one.whose == self.whose
    }
}

/// What a request got for a variable.
#[derive(Debug, Clone)]
pub(crate) struct Captured {
    pub id: u32,
    name: String,
    whose: Whose,
    pub took: Result<Secret, NotTaken>,
    /// Whether the person says that it is a secret.
    pub is_secret: bool,
}

/// What is taken for a variable, to be kept.
pub(crate) struct ToKeep {
    pub name: String,
    pub took: Result<Secret, NotTaken>,
    pub is_secret: bool,
}

#[derive(Default)]
struct Own {
    /// As they were taken: the last one, at the end.
    all: Vec<Captured>,
    /// How many times it was cleared: what a send that started before takes is not for the ones
    /// after it.
    cleared: u32,
}

#[derive(Default)]
struct Everyones {
    last: u32,
    by_environment: HashMap<Option<String>, Own>,
}

/// What was captured in every environment, by its key. Its clones are the same one.
#[derive(Clone, Default)]
pub struct Captures(Arc<Mutex<Everyones>>);

impl fmt::Debug for Captures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Captures").finish_non_exhaustive()
    }
}

impl Captures {
    fn everyones(&self) -> MutexGuard<'_, Everyones> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The last that was taken for the variable `name`, of what a request at `place` can read:
    /// what its own team took and what the person did. A team's file chooses what a variable is
    /// called, and in an environment that is not its own it would change what others send.
    pub(crate) fn get(&self, place: &Place, name: &str) -> Option<Captured> {
        let everyones = self.everyones();
        let mut own = everyones.by_environment.get(&place.environment)?.all.iter();
        let found = own.rfind(|one| one.name == name && place.reads(one));
        found.cloned()
    }

    /// The variables that `get` finds at `place`.
    pub(crate) fn names(&self, place: &Place) -> Vec<String> {
        let everyones = self.everyones();
        let own = everyones.by_environment.get(&place.environment);
        let all = own.into_iter().flat_map(|own| &own.all);
        all.filter(|one| place.reads(one))
            .map(|one| one.name.clone())
            .collect()
    }

    pub(super) fn times_cleared(&self, environment: &Option<String>) -> u32 {
        let everyones = self.everyones();
        let own = everyones.by_environment.get(environment);
        own.map_or(0, |own| own.cleared)
    }

    /// Keeps what an answer gave, each in the place of what the same one had before, unless the
    /// environment was cleared since it had been so `cleared` times.
    pub(super) fn keep(&self, place: &Place, cleared: u32, all: Vec<ToKeep>) {
        let mut everyones = self.everyones();
        let Everyones {
            last,
            by_environment,
        } = &mut *everyones;
        let own = by_environment.entry(place.environment.clone()).or_default();
        if own.cleared != cleared {
            return;
        }
        for ToKeep {
            name,
            took,
            is_secret,
        } in all
        {
            own.all
                .retain(|one| one.name != name || one.whose != place.whose);
            *last = last.wrapping_add(1);
            own.all.push(Captured {
                id: *last,
                name,
                whose: place.whose.clone(),
                took,
                is_secret,
            });
        }
        let is_theirs = |one: &Captured| one.whose == place.whose;
        let theirs = own.all.iter().filter(|one| is_theirs(one)).count();
        let mut over = theirs.saturating_sub(MOST);
        own.all.retain(|one| {
            let goes = over > 0 && is_theirs(one);
            over -= usize::from(goes);
            !goes
        });
    }

    /// The ones of an environment that must not be written anywhere, by their names.
    pub(crate) fn hidden(&self, environment: &Option<String>) -> Vec<(String, Secret)> {
        let everyones = self.everyones();
        let own = everyones.by_environment.get(environment).into_iter();
        own.flat_map(|own| &own.all)
            .filter_map(|one| {
                let value = one.took.as_ref().ok()?;
                let is_hidden = one.is_secret || !may_be_shown(&one.name, value.expose());
                is_hidden.then(|| (one.name.clone(), value.clone()))
            })
            .collect()
    }

    /// Forgets one of an environment, by its key and its number, and any other there for the same
    /// variable: an older one would be what is sent then.
    pub fn forget(&self, environment: &Option<String>, id: u32) {
        if let Some(own) = self.everyones().by_environment.get_mut(environment)
            && let Some(at) = own.all.iter().position(|one| one.id == id)
        {
            let name = own.all[at].name.clone();
            own.all.retain(|one| one.name != name);
        }
    }

    /// Forgets the ones of that environment, and no other's.
    pub fn clear(&self, environment: &Option<String>) {
        let mut everyones = self.everyones();
        let own = everyones
            .by_environment
            .entry(environment.clone())
            .or_default();
        own.all.clear();
        own.cleared = own.cleared.wrapping_add(1);
    }
}

/// What a send took of its answer, for the history: it is in what came back. Its clones are of the
/// same send.
#[derive(Clone, Default)]
pub(crate) struct CapturedNow(Arc<Mutex<Vec<(String, Secret, bool)>>>);

impl CapturedNow {
    pub(super) fn note(&self, all: &[ToKeep]) {
        let taken = all.iter().filter_map(|one| {
            let value = one.took.as_ref().ok()?;
            Some((one.name.clone(), value.clone(), one.is_secret))
        });
        let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        own.extend(taken);
    }

    /// Each with its name, and whether the person says that it is a secret.
    pub fn all(&self) -> Vec<(String, Secret, bool)> {
        let own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        own.clone()
    }
}
