//! What is a secret, for some collections that have the same environments. Each one has a copy of
//! them, with its own variables, and is read by itself: a token that only one of them sends would
//! be in clear in the copies of the others.

use std::collections::BTreeSet;

use super::levels::{AsPostman, Language, Theirs, as_postman};
use crate::postman::{Import, NotPostman, SaidElsewhere, Work, Worth, put_together_more};

/// What a letter that is read again counts. The largest files can be so a few times.
const ONCE_MORE: usize = 4;

/// How many times all of them are read. Each time after the second is for a secret that goes from
/// one to another through variables that each has as its own: nobody does so this many times.
const TIMES: usize = 16;

/// Some collections of a program. They only know of each other what is a secret of what they have
/// in common.
pub(super) fn import(all: Vec<Theirs>, language: Language) -> Result<Vec<Import>, NotPostman> {
    let has_common = all.iter().any(|theirs| !theirs.shared.is_empty());
    let read = |theirs: Theirs| One::new(as_postman(theirs, language)?);
    if !has_common {
        // Nothing but what each one is waits for the others.
        let all = all.into_iter().map(|theirs| Ok(read(theirs)?.told()));
        return all.collect();
    }
    let mut all: Vec<One> = all.into_iter().map(read).collect::<Result<_, _>>()?;
    agree(&mut all)?;
    Ok(all.into_iter().map(One::told).collect())
}

struct One {
    says: AsPostman,
    elsewhere: SaidElsewhere,
    import: Import,
    /// Its variables that are of a credential, or are a secret.
    credentials: BTreeSet<String>,
    secrets: BTreeSet<String>,
}

impl One {
    fn new(says: AsPostman) -> Result<Self, NotPostman> {
        let elsewhere = SaidElsewhere::default();
        let (import, credentials) =
            put_together_more(&says.collections, &says.environments, &elsewhere)?;
        Ok(Self {
            secrets: secrets_of(&import),
            says,
            elsewhere,
            import,
            credentials,
        })
    }

    fn read_again(&mut self) -> Result<(), NotPostman> {
        let AsPostman {
            collections,
            environments,
            ..
        } = &self.says;
        (self.import, self.credentials) =
            put_together_more(collections, environments, &self.elsewhere)?;
        self.secrets = secrets_of(&self.import);
        Ok(())
    }

    /// Learns which of the variables that others have too are of a credential there, or are a
    /// secret. `true` when it did not know of some.
    fn learns(&mut self, credentials: &BTreeSet<String>, secrets: &BTreeSet<String>) -> bool {
        let mut is_new = false;
        for (name, here) in &self.says.shared {
            if credentials.contains(name) {
                if !self.credentials.contains(here) {
                    is_new |= self.elsewhere.credentials.insert(here.clone());
                }
            } else if secrets.contains(name) && !self.secrets.contains(here) {
                is_new |= self.elsewhere.secrets.insert(here.clone());
            }
        }
        is_new
    }

    fn letters(&self) -> usize {
        let all = self.says.collections.iter().chain(&self.says.environments);
        all.map(|says| says.to_string().len()).sum()
    }

    fn told(self) -> Import {
        self.says.told(self.import)
    }
}

/// The variables that are a secret in some environment: then they are so in all of them.
fn secrets_of(import: &Import) -> BTreeSet<String> {
    let all = import.environments.iter().flat_map(|one| &one.variables);
    let secrets = all.filter(|variable| match variable.worth {
        Worth::Secret(_) | Worth::Asked => true,
        Worth::Text(_) => false,
    });
    secrets.map(|variable| variable.name.clone()).collect()
}

/// Until none has anything to learn: what one is told can make another a secret, of its own or of
/// all, that the others do not know of.
fn agree(all: &mut [One]) -> Result<(), NotPostman> {
    let mut work = Work::default();
    for _ in 0..TIMES {
        let mut credentials: BTreeSet<String> = BTreeSet::new();
        let mut secrets: BTreeSet<String> = BTreeSet::new();
        for one in &*all {
            for (name, here) in &one.says.shared {
                if one.credentials.contains(here) {
                    credentials.insert(name.clone());
                }
                if one.secrets.contains(here) {
                    secrets.insert(name.clone());
                }
            }
        }
        let mut is_new = false;
        for one in &mut *all {
            if one.learns(&credentials, &secrets) {
                if work.adds(one.letters().saturating_mul(ONCE_MORE)) {
                    return Err(NotPostman::TooLarge);
                }
                one.read_again()?;
                is_new = true;
            }
        }
        if !is_new {
            return Ok(());
        }
    }
    // Some could still be in clear.
    Err(NotPostman::TooLarge)
}
