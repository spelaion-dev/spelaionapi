//! What the person changes from the app in a team's folder is trusted as they left it, and nothing
//! else is: only what was as they had trusted it goes on being so. In a folder that they never
//! trusted, nothing is.
//!
//! What cannot be kept is not a problem of the change that was made: it is reviewed, as anything
//! else that changed.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::Path;

use serde::Serialize;
use spelaion_files::profiles::ProfileFile;

use super::comparing::{environment_item, folder_item, request_item, tunnel_item};
use super::kept::{KeptFolder, TrustedFolders, root_of};
use super::snapshots::{Contents, FOR_PEOPLE, For, snapshot};
use crate::collections::{FolderDefaults, Request, TreeItem};
use crate::environments::Environment;

impl TrustedFolders {
    /// Copies in `to` all that `opened` has, which is the file `item` of the team's `folder`, and
    /// says whether that is what the person trusts of it. What was copied is what was compared.
    pub(crate) fn copy_as_trusted(
        &self,
        folder: &Path,
        item: &str,
        opened: &mut File,
        to: &mut File,
    ) -> io::Result<bool> {
        let kept = root_of(folder).and_then(|root| self.folder(&root));
        let kept = kept.map_err(io::Error::other)?;
        let contents = Contents::copied(opened, to)?;
        Ok(kept.is_some_and(|kept| kept.files.get(item) == Some(&contents)))
    }

    /// Does `work` on what is trusted of the team's `folder`, when something is.
    fn follow(&self, folder: &Path, work: impl FnOnce(&str, &mut KeptFolder)) {
        let Ok(root) = root_of(folder) else { return };
        if !matches!(self.folder(&root), Ok(Some(_))) {
            return;
        }
        // It can only leave less trusted than there could be.
        let _ = self.change(|kept| {
            if let Some(kept) = kept.of(root.as_str()) {
                work(root.as_str(), kept);
            }
        });
    }

    /// `item` said `was` and says `now`, which the person wrote. With `None` it was not there, and
    /// all of it is theirs; unless they trusted one there, and it is gone.
    fn wrote<T: Serialize>(&self, folder: &Path, item: &str, was: Option<&T>, now: &T) {
        self.wrote_all_but(&FOR_PEOPLE, folder, item, was, now);
    }

    /// The same, of one that is compared by all of its fields but `skip`.
    fn wrote_all_but<T: Serialize>(
        &self,
        skip: &[&str],
        folder: &Path,
        item: &str,
        was: Option<&T>,
        now: &T,
    ) {
        self.follow(folder, |root, kept| {
            let place = format!("{root}\n{item}");
            let says = |says: &T| snapshot(says, skip, &place, For::Keeping);
            let is_theirs = match was {
                None => !kept.items.contains_key(item),
                Some(was) => {
                    let was = says(was);
                    was.is_some() && was.as_ref() == kept.items.get(item)
                }
            };
            if let Some(now) = says(now).filter(|_| is_theirs) {
                kept.items.insert(item.to_owned(), now);
            }
        });
    }

    /// The request `id` says `now`, which the person wrote over all of `were`: what its file said,
    /// and what they were shown of it.
    pub(crate) fn wrote_over(&self, folder: &Path, id: &str, were: [&Request; 2], now: &Request) {
        self.follow(folder, |root, kept| {
            let item = request_item(id);
            let place = format!("{root}\n{item}");
            let says = |says: &Request| snapshot(says, &FOR_PEOPLE, &place, For::Keeping);
            let trusted = kept.items.get(&item);
            let is_trusted = |was: &Request| trusted.is_some() && says(was).as_ref() == trusted;
            let are_trusted = were.into_iter().all(is_trusted);
            if let Some(now) = says(now).filter(|_| are_trusted) {
                kept.items.insert(item, now);
            }
        });
    }

    /// The person made the request `id`, which says `now`.
    pub(crate) fn wrote_request(&self, folder: &Path, id: &str, now: &Request) {
        self.wrote(folder, &request_item(id), None, now);
    }

    pub(crate) fn wrote_folder(
        &self,
        folder: &Path,
        id: &str,
        was: Option<&FolderDefaults>,
        now: &FolderDefaults,
    ) {
        let item = folder_item(id);
        // One that gives nothing is compared as if it was not there, and is not kept: it would be
        // missed if it went. It was not there either for who gives something in it now.
        if now.gives_nothing() && was.is_none_or(FolderDefaults::gives_nothing) {
            return;
        }
        let kept = root_of(folder).and_then(|root| self.folder(&root));
        let was_kept = matches!(&kept, Ok(Some(kept)) if kept.items.contains_key(&item));
        let was = was.filter(|was| was_kept || !was.gives_nothing());
        self.wrote(folder, &item, was, now);
    }

    pub(crate) fn wrote_environment(
        &self,
        folder: &Path,
        id: &str,
        was: Option<&Environment>,
        now: &Environment,
    ) {
        self.wrote(folder, &environment_item(id), was, now);
    }

    /// The person made the environment `to`, a copy of `from`; each one with what it says. A copy
    /// is no yes to what a pull brought: it is trusted only when the one that it came from is.
    pub(crate) fn copied_environment(
        &self,
        folder: &Path,
        (from, was): (&str, &Environment),
        (to, now): (&str, &Environment),
    ) {
        self.follow(folder, |root, kept| {
            let says = |item: &str, says: &Environment| {
                let place = format!("{root}\n{item}");
                snapshot(says, &FOR_PEOPLE, &place, For::Keeping)
            };
            let (from, to) = (environment_item(from), environment_item(to));
            let was = says(&from, was);
            let is_trusted = was.is_some() && was.as_ref() == kept.items.get(&from);
            // One that they trusted there, and is gone, is reviewed.
            if is_trusted
                && !kept.items.contains_key(&to)
                && let Some(now) = says(&to, now)
            {
                kept.items.insert(to, now);
            }
        });
    }

    /// `item` is `to` now, or with `is_copy` there is another one there: what was trusted of the
    /// one is of the other, whatever its files say, so that what had changed still has. One with a
    /// secret written in it is reviewed again: where it is, is part of how it is told.
    pub(crate) fn relocated(&self, folder: &Path, item: &TreeItem, to: &str, is_copy: bool) {
        self.follow(folder, |_, kept| {
            let new = |name: &str| new_name(name, item, to);
            move_names(&mut kept.items, new, is_copy);
            move_names(&mut kept.files, new, is_copy);
        });
    }

    /// The person deleted it: that it is gone is no news.
    pub(crate) fn deleted(&self, folder: &Path, item: &TreeItem) {
        self.follow(folder, |_, kept| {
            kept.items
                .retain(|name, _| new_name(name, item, "").is_none());
            kept.files
                .retain(|name, _| new_name(name, item, "").is_none());
        });
    }

    pub(crate) fn wrote_profile(
        &self,
        folder: &Path,
        name: &str,
        was: Option<&ProfileFile>,
        now: &ProfileFile,
    ) {
        self.wrote_all_but(&[], folder, &tunnel_item(name), was, now);
    }

    pub(crate) fn deleted_profile(&self, folder: &Path, name: &str) {
        self.follow(folder, |_, kept| {
            kept.items.remove(&tunnel_item(name));
        });
    }

    pub(crate) fn deleted_environment(&self, folder: &Path, id: &str) {
        self.follow(folder, |_, kept| {
            kept.items.remove(&environment_item(id));
        });
    }
}

/// What `name` is once `item` is `to`, when it is `item` or in it.
fn new_name(name: &str, item: &TreeItem, to: &str) -> Option<String> {
    match item {
        TreeItem::Request(id) => (name == request_item(id)).then(|| request_item(to)),
        TreeItem::Folder(id) => {
            let inside = name.strip_prefix(&format!("apis/{id}/"))?;
            Some(format!("apis/{to}/{inside}"))
        }
    }
}

fn move_names<T: Clone>(
    all: &mut BTreeMap<String, T>,
    new: impl Fn(&str) -> Option<String>,
    is_copy: bool,
) {
    let moved: Vec<(String, String)> = all
        .keys()
        .filter_map(|name| Some((name.clone(), new(name)?)))
        .collect();
    let mut arrived = Vec::new();
    for (name, new) in moved {
        let one = if is_copy {
            all.get(&name).cloned()
        } else {
            all.remove(&name)
        };
        arrived.extend(one.map(|one| (new, one)));
    }
    all.extend(arrived);
}
