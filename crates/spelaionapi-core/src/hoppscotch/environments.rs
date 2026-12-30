//! The variables of Hoppscotch's: those of each environment, those of all of them, and those
//! that a collection has. One with nothing in it is as if it was not there, and another place can
//! say what it is worth: for one of a collection, an environment, and not what that is in.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::importing::{Flat, INSIDE, Named, Variables};
use crate::postman::{NotPostman, is_true, list, text_of};

/// What it calls the environment that is of all of them.
pub(super) const OF_ALL: &str = "Global";

#[derive(Default)]
pub(super) struct Environments {
    pub base: Variables,
    pub chosen: Named<Variables>,
    /// The names that are worth something in one of them.
    given: BTreeSet<String>,
}

/// Which one is read, when a name is twice in a list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reads {
    First,
    Last,
}

fn text(says: &Value, field: &str) -> String {
    says.get(field).map(text_of).unwrap_or_default()
}

impl Environments {
    pub fn add(&mut self, says: &Value) -> Result<(), NotPostman> {
        let name = text(says, "name");
        if name.is_empty() || text(says, "id") == OF_ALL {
            return self.of_all(says);
        }
        let own = list(says, "variables");
        self.chosen
            .push((name, read(own, Reads::First, |_| false)?));
        Ok(())
    }

    /// `says` has variables that are of all, or is a list of them.
    pub fn of_all(&mut self, says: &Value) -> Result<(), NotPostman> {
        let own = says.as_array().map(Vec::as_slice);
        let own = own.unwrap_or_else(|| list(says, "variables"));
        self.base.extend(read(own, Reads::First, |_| false)?);
        Ok(())
    }

    /// All of them are here: what is worth nothing in one is what it is in the one of all.
    pub fn settle(&mut self) {
        let of_all = given_by(&self.base);
        for (_, own) in &mut self.chosen {
            let secrets = &own.secrets;
            own.all.retain(|one| {
                !one.value.is_empty() || secrets.contains(&one.name) || !of_all.contains(&one.name)
            });
            self.given.extend(given_by(own));
        }
        self.given.extend(of_all);
    }

    /// The ones that a collection has.
    pub fn of_collection(&self, own: &[Value]) -> Result<Variables, NotPostman> {
        read(own, Reads::Last, |name| self.given.contains(name))
    }

    /// The ones that a request has, which can be off.
    pub fn of_request(&self, own: &[Value]) -> Result<Variables, NotPostman> {
        read(own, Reads::First, |name| self.given.contains(name))
    }
}

/// The names of `variables` that are worth something: a secret always is, somewhere.
fn given_by(variables: &Variables) -> BTreeSet<String> {
    let is_one = |name: &str, value: &str| !value.is_empty() || variables.secrets.contains(name);
    let all = variables.all.iter();
    all.filter(|one| is_one(&one.name, &one.value))
        .map(|one| one.name.clone())
        .collect()
}

/// The variables of a list. One that has nothing in it is not there when `is_given` in another
/// place.
fn read(
    own: &[Value],
    reads: Reads,
    is_given: impl Fn(&str) -> bool,
) -> Result<Variables, NotPostman> {
    let mut found = Flat::new(INSIDE, str::to_owned, false);
    let mut there: BTreeSet<String> = BTreeSet::new();
    let mut without: Vec<String> = Vec::new();
    let mut of_environments: BTreeSet<String> = BTreeSet::new();
    for says in own {
        let name = text(says, "key");
        if name.is_empty() || says.get("active").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let is_secret = is_true(says, "secret");
        if is_secret {
            found.keep_secret(name.clone())?;
        }
        let fields = ["currentValue", "initialValue", "value"];
        let values = fields.map(|field| text(says, field));
        let value = values.into_iter().find(|value| !value.is_empty());
        match (value, reads) {
            (Some(_), Reads::First) if !there.insert(name.clone()) => {}
            (Some(value), _) => found.add(name, value)?,
            // With a secret, somebody has to say it.
            (None, Reads::Last) if is_secret || !is_given(&name) => {
                found.add(name, String::new())?;
            }
            (None, Reads::First) => without.push(name),
            (None, Reads::Last) => {
                of_environments.insert(name);
            }
        }
    }
    for name in without {
        let is_secret = found.variables.secrets.contains(&name);
        if (is_secret || !is_given(&name)) && there.insert(name.clone()) {
            found.add(name, String::new())?;
        }
    }
    found.variables.of_environments = of_environments;
    Ok(found.variables)
}
