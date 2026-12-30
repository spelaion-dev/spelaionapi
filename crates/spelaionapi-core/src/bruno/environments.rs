//! An environment of Bruno's, which can have what another has.

use std::collections::{BTreeMap, BTreeSet};

use crate::importing::{DEEPEST, Named, Variable, Variables};
use crate::postman::{LARGEST, LeftOut, NotPostman, What, for_people};

#[derive(Default)]
pub(super) struct Environment {
    pub name: String,
    pub own: Variables,
    /// The one that gives it all that it does not say itself.
    pub extends: Option<String>,
    pub left_out: Vec<What>,
}

/// Every environment, each with all that it has, and what is left out of them.
pub(super) fn whole(all: Vec<Environment>) -> Result<(Named<Variables>, Vec<LeftOut>), NotPostman> {
    let mut left_out = Vec::new();
    let mut by_name: BTreeMap<&str, &Environment> = BTreeMap::new();
    for one in &all {
        by_name.entry(&one.name).or_insert(one);
    }
    let mut found = Vec::new();
    let mut letters = 0;
    for one in &all {
        let mut tell = |what: What| {
            left_out.push(LeftOut {
                place: vec![for_people(&one.name)],
                what,
            });
        };
        for what in &one.left_out {
            tell(what.clone());
        }
        let mut chain = vec![one];
        let mut seen = BTreeSet::from([one.name.as_str()]);
        let mut last = one;
        while let Some(name) = &last.extends {
            let next = by_name
                .get(name.as_str())
                .filter(|next| chain.len() <= DEEPEST && seen.insert(&next.name));
            let Some(next) = next else {
                tell(What::NotRead(for_people(name)));
                break;
            };
            chain.push(next);
            last = next;
        }
        letters += chain
            .iter()
            .map(|one| one.own.letters() as u64)
            .sum::<u64>();
        if letters > LARGEST {
            return Err(NotPostman::TooLarge);
        }
        // What one of them says that is a secret is one, whichever gives it a value.
        let secrets = chain.iter().flat_map(|one| &one.own.secrets).cloned();
        let secrets = secrets.collect();
        let mut variables: BTreeMap<&str, &Variable> = BTreeMap::new();
        let mut order = Vec::new();
        for variable in chain.iter().rev().flat_map(|one| &one.own.all) {
            if variables.insert(&variable.name, variable).is_none() {
                order.push(variable.name.as_str());
            }
        }
        let own = order.iter().filter_map(|name| variables.get(name));
        let all = own.copied().cloned().collect();
        let own = Variables {
            all,
            secrets,
            ..Variables::default()
        };
        found.push((one.name.clone(), own));
    }
    Ok((found, left_out))
}
