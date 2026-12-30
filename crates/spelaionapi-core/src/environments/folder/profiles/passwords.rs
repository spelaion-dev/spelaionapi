//! The passwords of a network profile that are in the system's keychain, in entries that are its
//! alone and that every product reads. What `keychain:<name>` names is the person's, and is never
//! changed here.

use std::collections::BTreeMap;

use spelaion_files::Secret;
use spelaion_files::keychain::{Keychain, KeychainError, look};
use spelaion_files::profiles::{PasswordRef, ProfileFile, ProfileHop, ProfileProxy};
use spelaion_files::reference::SecretReference;

use super::entries::Entries;
use super::is_same_server;
use crate::environments::folder::ChangeError;
use crate::environments::secret_values::Changed;

/// Whose a password of a profile is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PasswordOf {
    Proxy,
    /// The one of this number, from 0.
    Hop(usize),
}

/// Whom a password is said to.
#[derive(Clone)]
enum Server {
    Proxy(ProfileProxy),
    Hop(ProfileHop),
}

impl Server {
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Proxy(one), Self::Proxy(other)) => {
                // As they are used: with no space around.
                let server = |proxy: &ProfileProxy| {
                    let ProfileProxy {
                        kind,
                        host,
                        port,
                        user,
                        password: _,
                    } = proxy;
                    let trimmed = |text: &str| text.trim().to_owned();
                    let user = user.as_deref().map(trimmed);
                    (*kind, trimmed(host), *port, user)
                };
                server(one) == server(other)
            }
            (Self::Hop(one), Self::Hop(other)) => is_same_server(one, other),
            (Self::Proxy(_), Self::Hop(_)) | (Self::Hop(_), Self::Proxy(_)) => false,
        }
    }
}

/// The passwords that `says` has in its own entries.
fn own(says: &ProfileFile) -> Vec<(PasswordOf, Server)> {
    let is_own = |password: &Option<PasswordRef>| {
        let reference = password.as_ref().map(|password| password.secret.parse());
        matches!(reference, Some(Ok(SecretReference::Keychain)))
    };
    let way = says.way_as_written();
    let proxy = way.proxy.into_iter().filter(|one| is_own(&one.password));
    let hops = way.hops.into_iter().enumerate();
    let hops = hops.filter(|(_, hop)| is_own(&hop.password));
    let hops = hops.map(|(n, hop)| (PasswordOf::Hop(n), Server::Hop(hop)));
    proxy
        .map(|proxy| (PasswordOf::Proxy, Server::Proxy(proxy)))
        .chain(hops)
        .collect()
}

/// What a place has from now on.
enum Has {
    Typed(Secret),
    /// What this other place had, if it had one: its server is here now.
    From(PasswordOf),
    Nothing,
}

/// What each place that changes has now: a password goes with its server, and one that is of no
/// server any more goes away.
fn changes(
    old: &[(PasswordOf, Server)],
    new: &[(PasswordOf, Server)],
    typed: &BTreeMap<PasswordOf, Secret>,
) -> Vec<(PasswordOf, Has)> {
    let mut changes = Vec::new();
    for (of, server) in new {
        let same = || old.iter().filter(|(_, other)| server.is(other));
        let has = match (typed.get(of), same().next()) {
            (Some(secret), _) => Has::Typed(secret.clone()),
            (None, _) if same().any(|(from, _)| from == of) => continue,
            (None, Some((from, _))) => Has::From(*from),
            (None, None) => Has::Nothing,
        };
        changes.push((*of, has));
    }
    let gone = old.iter().map(|(of, _)| *of);
    let gone = gone.filter(|of| !new.iter().any(|(own, _)| own == of));
    changes.extend(gone.map(|of| (of, Has::Nothing)));
    changes
}

/// Leaves the entries of a profile as it says `now`, having said `was`: what was `typed` is kept, a
/// password goes with its server when its place changes, and every other one is forgotten. Of a new
/// one, so are those that another of its name left. All of it or, with an error, nothing.
///
/// With no keychain, what would move or forget one that is kept there is an error too: once it is
/// back, each would be the one of another server.
pub(super) fn keep(
    keychain: &dyn Keychain,
    entries: &Entries,
    was: Option<&ProfileFile>,
    now: Option<&ProfileFile>,
    typed: &BTreeMap<PasswordOf, Secret>,
) -> Result<Changed, ChangeError> {
    let why = match now {
        Some(_) => ChangeError::SecretsNotKept,
        None => ChangeError::SecretsNotForgotten,
    };
    let old = was.map(own).unwrap_or_default();
    let new = now.map(own).unwrap_or_default();
    let changes = changes(&old, &new, typed);
    let mut changed = Changed::default();
    if !keychain.available() {
        let may_be_kept = |of: &PasswordOf| old.iter().any(|(own, _)| own == of);
        let needs_it = |(of, has): &(_, Has)| matches!(has, Has::Typed(_)) || may_be_kept(of);
        return match changes.iter().any(needs_it) {
            true => Err(why(KeychainError::Unavailable)),
            false => Ok(changed),
        };
    }
    match change(keychain, entries, changes, why, &mut changed) {
        Ok(()) => Ok(changed),
        Err(error) => Err(changed.undo_or_say(keychain, error)),
    }
}

fn change(
    keychain: &dyn Keychain,
    entries: &Entries,
    changes: Vec<(PasswordOf, Has)>,
    why: fn(KeychainError) -> ChangeError,
    changed: &mut Changed,
) -> Result<(), ChangeError> {
    let mut now = Vec::new();
    // Read before any is written: two can change places.
    for (of, has) in changes {
        let secret = match has {
            Has::Typed(secret) => Some(secret),
            Has::From(from) => {
                look(keychain, &entries.today(from), &entries.older(from)?).map_err(why)?
            }
            Has::Nothing => None,
        };
        now.push((of, secret));
    }
    for (of, secret) in now {
        let today = entries.today(of);
        match secret {
            Some(secret) => changed.remember(keychain, today, &secret),
            None => changed.forget(keychain, today),
        }
        .map_err(why)?;
        for older in entries.older(of)? {
            changed.forget(keychain, older).map_err(why)?;
        }
    }
    Ok(())
}
