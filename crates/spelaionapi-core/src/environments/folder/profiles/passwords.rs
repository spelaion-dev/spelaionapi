//! The passwords of a network profile that are in the system's keychain, in entries that are its
//! alone and that every product reads. What `keychain:<name>` names is the person's, and is never
//! changed here.

use std::collections::BTreeMap;

use spelaion_files::Secret;
use spelaion_files::keychain::{Keychain, KeychainError};
use spelaion_files::profiles::{PasswordRef, ProfileFile, ProfileHop, ProfileProxy};
use spelaion_files::reference::SecretReference;

use super::is_same_server;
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

/// Leaves the entries of a profile as it says `now`, having said `was`: what was `typed` is kept, a
/// password goes with its server when its place changes, and every other one is forgotten. Of a new
/// one, so are those that another of its name left. All of it or, with an error, nothing.
pub(super) fn keep(
    keychain: &dyn Keychain,
    entry: &impl Fn(PasswordOf) -> String,
    was: Option<&ProfileFile>,
    now: Option<&ProfileFile>,
    typed: &BTreeMap<PasswordOf, Secret>,
) -> Result<Changed, KeychainError> {
    let old = was.map(own).unwrap_or_default();
    let new = now.map(own).unwrap_or_default();
    let mut changed = Changed::default();
    match change(keychain, entry, &old, &new, typed, &mut changed) {
        Ok(()) => Ok(changed),
        Err(error) => {
            changed.undo(keychain);
            Err(error)
        }
    }
}

fn change(
    keychain: &dyn Keychain,
    entry: &impl Fn(PasswordOf) -> String,
    old: &[(PasswordOf, Server)],
    new: &[(PasswordOf, Server)],
    typed: &BTreeMap<PasswordOf, Secret>,
    changed: &mut Changed,
) -> Result<(), KeychainError> {
    if !keychain.available() && !new.iter().any(|(of, _)| typed.contains_key(of)) {
        return Ok(());
    }
    let mut written = Vec::new();
    let mut left = Vec::new();
    // Read before any is written: two can change places.
    for (of, server) in new {
        if let Some(secret) = typed.get(of) {
            written.push((*of, secret.clone()));
            continue;
        }
        let same = || old.iter().filter(|(_, other)| server.is(other));
        let from = same().find(|(from, _)| from == of).or(same().next());
        match from {
            Some((from, _)) if from == of => {}
            Some((from, _)) => match keychain.get(&entry(*from))? {
                Some(secret) => written.push((*of, secret)),
                None => left.push(*of),
            },
            None => left.push(*of),
        }
    }
    let gone = old.iter().map(|(of, _)| *of);
    left.extend(gone.filter(|of| !new.iter().any(|(own, _)| own == of)));
    for (of, secret) in &written {
        changed.remember(keychain, entry(*of), secret)?;
    }
    for of in left {
        changed.forget(keychain, entry(of))?;
    }
    Ok(())
}
