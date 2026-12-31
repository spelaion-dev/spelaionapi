//! What a person does with the tree: makes, renames, copies, moves and deletes requests and
//! folders. A request that moves to another folder is another one (ADR-002), so each of these
//! gives the id that what it changed has now.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

use spelaion_files::atomic;

use super::model::{Body, Content, FolderDefaults, Request};
use super::ordering::put_back;
use super::reading::is_reserved;
use super::saving::SaveError;
use super::tree::{
    CollectionsFolder, EXTENSION, Folder, file_of, is_read, last_part, works_everywhere,
};

/// A request or a folder of the tree, by its id. A collection is a folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TreeItem {
    Request(String),
    Folder(String),
}

impl TreeItem {
    pub fn id(&self) -> &str {
        match self {
            Self::Request(id) | Self::Folder(id) => id,
        }
    }

    /// The same kind of item, with another id.
    pub fn called(&self, id: String) -> Self {
        match self {
            Self::Request(_) => Self::Request(id),
            Self::Folder(_) => Self::Folder(id),
        }
    }

    /// What the id `one` of a request is once this is `to`.
    pub fn id_after(&self, one: &str, to: &str) -> String {
        match self {
            Self::Request(id) if one == id => to.to_owned(),
            // A folder and a request beside it may have the same id: each keeps its own.
            Self::Request(_) => one.to_owned(),
            Self::Folder(id) if one == id => one.to_owned(),
            Self::Folder(id) => moved(one, id, to),
        }
    }

    /// What the saved request `id` says once this is `to`, when it said `was`.
    pub fn request_after(&self, was: &Request, id: &str, to: &str) -> Request {
        let mut now = was.clone();
        let from = Self::Request(id.to_owned());
        for file in body_files(&mut now) {
            *file = self.body_file_after(file, &from, to);
        }
        now
    }

    /// How a body names `file` once this is `to`: as `move_to` and `rename` write it in the
    /// saved ones. It is named from `from`: a request, or the folder that one will be in.
    pub fn body_file_after(&self, file: &str, from: &Self, to: &str) -> String {
        let id = match from {
            Self::Request(id) => id.clone(),
            Self::Folder(id) => one_in(id),
        };
        let new_id = self.id_after(&id, to);
        path_after(file, &id, &new_id, self, to).unwrap_or_else(|| file.to_owned())
    }
}

/// The id of a request that is not in the folder `folder` yet. No saved one has this name.
fn one_in(folder: &str) -> String {
    format!("{folder}/_")
}

/// How a request in the folder `to` names the file that is `file` for one in the folder `from`.
pub fn body_file_from(file: &str, from: &str, to: &str) -> String {
    let (from, to) = (one_in(from), one_in(to));
    let item = TreeItem::Request(from.clone());
    path_after(file, &from, &to, &item, &to).unwrap_or_else(|| file.to_owned())
}

/// The folder that `id` is in; `None` for a collection.
pub(super) fn parent(id: &str) -> Option<&str> {
    id.rsplit_once('/').map(|(parent, _)| parent)
}

fn joined(inside: Option<&str>, own: &str) -> String {
    match inside {
        Some(folder) => format!("{folder}/{own}"),
        None => own.to_owned(),
    }
}

/// `name` without the spaces around it, as a person gave it.
pub(crate) fn given(name: &str) -> Result<&str, SaveError> {
    let name = name.trim();
    if name.is_empty() {
        Err(SaveError::NoName)
    } else {
        Ok(name)
    }
}

/// What a file writes as its `name`: nothing when its own name says it.
pub(crate) fn written_name(name: &str, own: &str) -> Option<String> {
    (name != own).then(|| name.to_owned())
}

/// `name` as a file's: `Search orders` is `search-orders`. Every system can have it, and it
/// needs no quotes in a terminal.
pub(crate) fn as_file_name(name: &str) -> String {
    const LONGEST: usize = 60;
    let mut file = String::new();
    for letter in name.chars().flat_map(char::to_lowercase) {
        if file.len() + letter.len_utf8() > LONGEST {
            break;
        }
        if letter.is_alphanumeric() {
            file.push(letter);
        } else if !file.is_empty() && !file.ends_with('-') {
            file.push('-');
        }
    }
    let file = file.trim_end_matches('-');
    if file.is_empty() { "unnamed" } else { file }.to_owned()
}

/// Whether the file `own` was named after what people see. A team that gave it another name
/// keeps it when that changes: with it go its history and its trust.
fn follows_its_name(own: &str, shown: &str) -> bool {
    let own = own.to_lowercase();
    let named = as_file_name(shown);
    own == shown.to_lowercase()
        || own.strip_prefix(&named).is_some_and(|rest| {
            rest.is_empty()
                || rest
                    .strip_prefix('-')
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
}

impl CollectionsFolder {
    /// A folder called `name` in the folder `inside`; with `None`, a collection.
    pub fn create_folder(&self, inside: Option<&str>, name: &str) -> Result<String, SaveError> {
        let says = FolderDefaults {
            order: self.order_of_new(inside, None)?,
            ..FolderDefaults::default()
        };
        self.create_folder_that(inside, name, says)
    }

    /// The same, which gives what `says` does to what is below it. Its number is the one that it
    /// says: what is beside it is not read.
    pub(crate) fn create_folder_that(
        &self,
        inside: Option<&str>,
        name: &str,
        says: FolderDefaults,
    ) -> Result<String, SaveError> {
        let name = given(name)?;
        let own = self.free_name(inside, &as_file_name(name), None)?;
        let id = joined(inside, &own);
        // Always with its file: git keeps no folder that has none.
        let says = FolderDefaults {
            name: written_name(name, &own),
            ..says
        };
        self.save_folder(&id, None, &says)?;
        Ok(id)
    }

    /// Saves `request` as a new one called `name`, in the folder `inside`. The files of its body
    /// are named from the folder `from`, when there is one, and go on being the same.
    pub fn create_request(
        &self,
        inside: &str,
        name: &str,
        request: &Request,
        from: Option<&str>,
    ) -> Result<String, SaveError> {
        let request = Request {
            order: self.order_of_new(Some(inside), request.order)?,
            ..request.clone()
        };
        self.create_request_that(inside, name, &request, from)
    }

    /// The same, with the number that it says: what is beside it is not read. An import writes
    /// many in a folder that it has just made.
    pub(crate) fn create_request_that(
        &self,
        inside: &str,
        name: &str,
        request: &Request,
        from: Option<&str>,
    ) -> Result<String, SaveError> {
        let name = given(name)?;
        let own = self.free_name(Some(inside), &as_file_name(name), None)?;
        let id = joined(Some(inside), &own);
        let mut request = Request {
            name: written_name(name, &own),
            ..request.clone()
        };
        if let Some(from) = from {
            for file in body_files(&mut request) {
                *file = body_file_from(file, from, inside);
            }
        }
        self.save_request(&id, None, &request)?;
        self.tell(|trusted, folder| trusted.wrote_request(folder, &id, &request));
        Ok(id)
    }

    /// Calls it `name`. Its file takes the name too, unless a person had given it another.
    pub fn rename(&self, item: &TreeItem, name: &str) -> Result<String, SaveError> {
        let name = given(name)?;
        let id = item.id();
        let own = last_part(id);
        let inside = parent(id);
        let new_own = |shown: Option<&str>| {
            if follows_its_name(own, shown.unwrap_or(own)) {
                self.free_name(inside, &as_file_name(name), Some(own))
            } else {
                Ok(own.to_owned())
            }
        };
        let new_own = match item {
            TreeItem::Request(_) => {
                let was = self.there(id)?;
                let new_own = new_own(was.name.as_deref())?;
                let now = Request {
                    name: written_name(name, &new_own),
                    ..was.clone()
                };
                self.save_request(id, Some(&was), &now)?;
                return self
                    .relocate(item, inside, &new_own)
                    .inspect_err(|problem| {
                        // Its examples may not go: then it is called as before too. One that went
                        // is not there any more.
                        if !matches!(problem, SaveError::MovedOnly { .. }) {
                            drop(self.save_request(id, Some(&now), &was));
                        }
                    });
            }
            TreeItem::Folder(_) => {
                let was = self.read_folder(id)?;
                let new_own = new_own(was.as_ref().and_then(|says| says.name.as_deref()))?;
                let now = FolderDefaults {
                    name: written_name(name, &new_own),
                    ..was.clone().unwrap_or_default()
                };
                if was.is_some() || now.name.is_some() {
                    self.save_folder(id, was.as_ref(), &now)?;
                }
                new_own
            }
        };
        self.relocate(item, inside, &new_own)
    }

    /// A copy beside it, called `name`, with its comments. A folder's has all that is in it.
    pub fn duplicate(&self, item: &TreeItem, name: &str) -> Result<String, SaveError> {
        let name = given(name)?;
        let id = item.id();
        let inside = parent(id);
        let own = self.free_name(inside, &as_file_name(name), None)?;
        let copy = joined(inside, &own);
        match item {
            // Before anything else is written: without them there is no copy, and nothing changes.
            TreeItem::Request(id) => {
                self.copy_examples(id, &copy)?;
                self.copy_as(item, name, &own)
                    .inspect_err(|_| drop(self.delete_examples(&copy)))?;
            }
            // They are in it.
            TreeItem::Folder(_) => self.copy_as(item, name, &own)?,
        }
        Ok(copy)
    }

    /// The copy of `item`, in its order, without the examples of a request.
    fn copy_as(&self, item: &TreeItem, name: &str, own: &str) -> Result<(), SaveError> {
        let numbers = self.numbers_of_copy(item)?;
        let order = numbers.as_ref().map(|numbers| numbers.own);
        let others = numbers.into_iter().flat_map(|numbers| numbers.others);
        // First: with one that cannot be written, there is no copy. Nor is there an order without it.
        let numbered = self.number(others.map(|(one, order)| (one, Some(order))))?;
        self.copy(item, name, own, order)
            .map_err(|problem| put_back(numbered, problem))
    }

    /// Makes the copy of `item`, whose file or folder is `own`, or nothing.
    fn copy(
        &self,
        item: &TreeItem,
        name: &str,
        own: &str,
        order: Option<i64>,
    ) -> Result<(), SaveError> {
        let id = item.id();
        let copy = joined(parent(id), own);
        let from = self.path_of(item)?;
        // Before what it is called is written: what was trusted of the one is of its copy.
        let copied = || self.tell(|trusted, folder| trusted.relocated(folder, item, &copy, true));
        let undone = |copy: TreeItem| self.tell(|trusted, folder| trusted.deleted(folder, &copy));
        match item {
            TreeItem::Request(_) => {
                let was = self.there(id)?;
                let to = self.path_of(&TreeItem::Request(copy.clone()))?;
                let text = std::fs::read(&from).map_err(io_error(&from))?;
                atomic::replace(&to, &text, self.new_file()).map_err(io_error(&to))?;
                let now = Request {
                    name: written_name(name, own),
                    order,
                    ..was.clone()
                };
                copied();
                self.save_request(&copy, Some(&was), &now)
                    .inspect_err(|_| {
                        drop(std::fs::remove_file(&to));
                        undone(TreeItem::Request(copy.clone()));
                    })?;
            }
            TreeItem::Folder(_) => {
                let was = self.read_folder(id)?;
                let to = self.path_of(&TreeItem::Folder(copy.clone()))?;
                let now = FolderDefaults {
                    name: written_name(name, own),
                    order,
                    ..was.clone().unwrap_or_default()
                };
                // Outside what is undone: one that somebody else made meanwhile is not ours.
                std::fs::create_dir(&to).map_err(io_error(&to))?;
                copy_into(&from, &to)
                    .map_err(io_error(&from))
                    .and_then(|()| {
                        copied();
                        self.save_folder(&copy, was.as_ref(), &now)
                    })
                    .inspect_err(|_| {
                        drop(std::fs::remove_dir_all(&to));
                        undone(TreeItem::Folder(copy.clone()));
                    })?;
            }
        }
        Ok(())
    }

    /// Moves it to the folder `inside`; with `None` a folder becomes a collection. What names a
    /// body file goes on naming the same one, and the examples of a request go with it. It goes last
    /// when what is there has an order.
    pub fn move_to(&self, item: &TreeItem, inside: Option<&str>) -> Result<String, SaveError> {
        let id = item.id();
        if parent(id) == inside {
            return Ok(id.to_owned());
        }
        let order = self.order_of_new(inside, None)?;
        self.move_with(item, inside, order)
    }

    /// Moves it to another folder, where its number is `order`. One that does not load is moved as
    /// it is.
    pub(super) fn move_with(
        &self,
        item: &TreeItem,
        inside: Option<&str>,
        order: Option<i64>,
    ) -> Result<String, SaveError> {
        let own = self.free_name(inside, last_part(item.id()), None)?;
        let (id, whole) = moved_all(self.relocate(item, inside, &own))?;
        let ordered = match self.set_order(&item.called(id.clone()), order) {
            Err(SaveError::DoesNotLoad(_)) => Ok(()),
            result => result.map(drop),
        };
        moved_as(id, whole.and(ordered))
    }

    /// Deletes it, with its examples when it is a request, and with all that is in it when it is a
    /// folder. A file that it names is not deleted: another request may name it too. A folder with
    /// a file that cannot be may lose others. When only the examples of a request cannot be, it is
    /// `DeletedOnly`.
    pub fn delete(&self, item: &TreeItem) -> Result<(), SaveError> {
        let path = self.path_of(item)?;
        let had = files_below(&path);
        let deleted = match item {
            TreeItem::Request(_) => std::fs::remove_file(&path),
            TreeItem::Folder(_) => std::fs::remove_dir_all(&path),
        };
        match deleted {
            // Somebody else already did.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(source) if files_below(&path) < had => {
                return Err(SaveError::DeletedInPart {
                    folder: path,
                    source,
                });
            }
            result => result.map_err(io_error(&path))?,
        }
        self.tell(|trusted, folder| trusted.deleted(folder, item));
        match item {
            TreeItem::Request(id) => {
                self.delete_examples(id)
                    .map_err(|problem| SaveError::DeletedOnly {
                        problem: problem.into(),
                    })
            }
            // They were in it.
            TreeItem::Folder(_) => Ok(()),
        }
    }

    /// The request `id`, which has to be there.
    pub(super) fn there(&self, id: &str) -> Result<Request, SaveError> {
        let file = self.path_of(&TreeItem::Request(id.to_owned()))?;
        self.read_request(id)?.ok_or(SaveError::Changed { file })
    }

    fn path_of(&self, item: &TreeItem) -> Result<PathBuf, SaveError> {
        match item {
            TreeItem::Request(id) => self.request_file(id),
            TreeItem::Folder(id) => self.folder_to_save_in(Some(id)),
        }
    }

    /// The first of `base`, `base-2`, `base-3`… that nothing in the folder has, in any case, nor
    /// the examples that a request left there.
    /// `own` is the name of what will take it.
    fn free_name(
        &self,
        inside: Option<&str>,
        base: &str,
        own: Option<&str>,
    ) -> Result<String, SaveError> {
        self.free_name_in(&self.folder_to_save_in(inside)?, base, own)
    }

    /// The same, in the folder that is in `folder`.
    pub(super) fn free_name_in(
        &self,
        folder: &Path,
        base: &str,
        own: Option<&str>,
    ) -> Result<String, SaveError> {
        let of_examples = Self::names_with_examples(folder).map_err(io_error(folder))?;
        let mut taken: HashSet<String> = of_examples.iter().map(|n| n.to_lowercase()).collect();
        match std::fs::read_dir(folder) {
            Ok(entries) => {
                for entry in entries {
                    let name = entry.map_err(io_error(folder))?.file_name();
                    let name = name.to_string_lossy().to_lowercase();
                    taken.insert(name.strip_suffix(EXTENSION).unwrap_or(&name).to_owned());
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(folder)(error)),
        }
        if let Some(own) = own.filter(|own| own.eq_ignore_ascii_case(base)) {
            return Ok(own.to_owned());
        }
        let can_be = |name: &String| {
            works_everywhere(name)
                && is_read(name)
                && !is_reserved(&file_of(name))
                && !taken.contains(&name.to_lowercase())
        };
        (1..=taken.len() + 3)
            .map(|n| match n {
                1 => base.to_owned(),
                n => format!("{base}-{n}"),
            })
            .find(can_be)
            .ok_or_else(|| SaveError::BadName {
                name: base.to_owned(),
            })
    }

    /// Puts it in `inside` as `own`, and writes again the path of every body file that would
    /// no longer be found.
    fn relocate(
        &self,
        item: &TreeItem,
        inside: Option<&str>,
        own: &str,
    ) -> Result<String, SaveError> {
        let from = item.id();
        let to = joined(inside, own);
        if to == from {
            return Ok(to);
        }
        match item {
            TreeItem::Request(_) if inside.is_none() => return Err(SaveError::NotInCollection),
            TreeItem::Folder(_) if to.starts_with(&format!("{from}/")) => {
                return Err(SaveError::IntoItself);
            }
            TreeItem::Request(_) | TreeItem::Folder(_) => {}
        }
        let new_item = item.called(to.clone());
        let (old_path, new_path) = (self.path_of(item)?, self.path_of(&new_item)?);
        if std::fs::symlink_metadata(&new_path).is_ok() {
            return Err(SaveError::Exists { file: new_path });
        }
        let renamed = self.with_new_body_files(item, &to);
        for (id, _, now) in &renamed {
            self.could_save(id, now)?;
        }
        std::fs::rename(&old_path, &new_path).map_err(io_error(&old_path))?;
        if let TreeItem::Request(id) = item {
            // Without them it stays where it was, whole.
            self.move_examples(id, &to)
                .inspect_err(|_| drop(std::fs::rename(&new_path, &old_path)))?;
        }
        self.tell(|trusted, folder| trusted.relocated(folder, item, &to, false));
        // One that cannot be written keeps no other from finding its file.
        let mut whole = Ok(());
        for (id, was, now) in &renamed {
            whole = whole.and(self.save_request(id, Some(was), now).map(drop));
        }
        moved_as(to, whole)
    }

    /// Each request that names a body file by a path that changes when `item` becomes `to`: its
    /// id then, and what it says before and after. One that does not load is left as it is.
    fn with_new_body_files(&self, item: &TreeItem, to: &str) -> Vec<(String, Request, Request)> {
        let mut changed = Vec::new();
        let mut look = |id: &str, was: &Request| {
            let mut now = was.clone();
            let new_id = item.id_after(id, to);
            for file in body_files(&mut now) {
                if let Some(path) = path_after(file, id, &new_id, item, to) {
                    *file = path;
                }
            }
            if now != *was {
                changed.push((new_id, was.clone(), now));
            }
        };
        match item {
            TreeItem::Request(id) => {
                if let Ok(Some(request)) = self.read_request(id) {
                    look(id, &request);
                }
            }
            // The ones outside may name a file that is in it.
            TreeItem::Folder(_) => {
                let all = self.load();
                let mut folders: Vec<&Folder> = all.collections.iter().collect();
                while let Some(folder) = folders.pop() {
                    folders.extend(&folder.folders);
                    for request in &folder.requests {
                        if let Ok(says) = &request.content {
                            look(&request.id, says);
                        }
                    }
                }
            }
        }
        changed
    }
}

/// The id of what was moved, and whether all that had to be written then was.
pub(super) fn moved_all(
    moved: Result<String, SaveError>,
) -> Result<(String, Result<(), SaveError>), SaveError> {
    match moved {
        Ok(id) => Ok((id, Ok(()))),
        Err(SaveError::MovedOnly { id, problem }) => Ok((id, Err(*problem))),
        Err(problem) => Err(problem),
    }
}

/// The other way round.
pub(super) fn moved_as(id: String, whole: Result<(), SaveError>) -> Result<String, SaveError> {
    match whole {
        Ok(()) => Ok(id),
        Err(problem) => Err(SaveError::MovedOnly {
            id,
            problem: problem.into(),
        }),
    }
}

/// How many files and folders there are in `folder`, and below. What is behind a link is not in it.
fn files_below(folder: &Path) -> usize {
    let mut count = 0;
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for one in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            count += 1;
            if one.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(one.path());
            }
        }
    }
    count
}

pub(super) fn io_error(file: &Path) -> impl Fn(io::Error) -> SaveError + '_ {
    |source| SaveError::Io {
        file: file.to_path_buf(),
        source,
    }
}

/// All that is in the folder `from`, without what is a link: what is behind it is not of the
/// folder.
pub(super) fn copy_into(from: &Path, to: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let to = to.join(entry.file_name());
        if kind.is_dir() {
            std::fs::create_dir(&to)?;
            copy_into(&entry.path(), &to)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

/// Every path of a file that a request sends.
pub(crate) fn body_files(request: &mut Request) -> Vec<&mut String> {
    match &mut request.body {
        Some(
            Body::Json(Content::File { file })
            | Body::Xml(Content::File { file })
            | Body::Text(Content::File { file })
            | Body::File { file },
        ) => vec![file],
        Some(Body::Multipart { parts }) => parts
            .iter_mut()
            .filter_map(|part| part.file.as_mut())
            .collect(),
        Some(
            Body::Json(Content::Text { .. })
            | Body::Xml(Content::Text { .. })
            | Body::Text(Content::Text { .. })
            | Body::Form { .. },
        )
        | None => Vec::new(),
    }
}

/// What the id or the path `one` is once `from` is `to`.
fn moved(one: &str, from: &str, to: &str) -> String {
    match one.strip_prefix(from) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{to}{rest}"),
        Some(_) | None => one.to_owned(),
    }
}

/// How the request `id` names the body file `file` once it is `new_id` and `item` is `to`;
/// `None` when it is still the same, or when it does not depend on where the request is.
fn path_after(file: &str, id: &str, new_id: &str, item: &TreeItem, to: &str) -> Option<String> {
    let whole = file.starts_with(['/', '\\']) || file.get(1..2) == Some(":");
    // A variable that starts it may give a whole one.
    if whole || file.starts_with("{{") {
        return None;
    }
    let folder = parent(id).unwrap_or_default();
    let new_folder = parent(new_id).unwrap_or_default();
    let target = shortened(&format!("{folder}/{file}")).join("/");
    let new_target = match item {
        TreeItem::Request(_) => target.clone(),
        TreeItem::Folder(from) => moved(&target, from, to),
    };
    let before = from_folder(folder, &target);
    let after = from_folder(new_folder, &new_target);
    (before != after).then_some(after)
}

/// The parts of a path, without its `.` and each `..` with what it leaves.
fn shortened(path: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts
}

/// How `target` is written from `folder`.
fn from_folder(folder: &str, target: &str) -> String {
    let (folder, target) = (shortened(folder), shortened(target));
    let same = folder.iter().zip(&target).take_while(|(a, b)| a == b);
    let same = same.count();
    let up = folder[same..].iter().map(|_| "..");
    let parts: Vec<&str> = up.chain(target[same..].iter().copied()).collect();
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_file_every_system_can_have() {
        for (name, file) in [
            ("Search orders", "search-orders"),
            ("  ¿Añadir pedido? ", "añadir-pedido"),
            ("GET /users/{id}", "get-users-id"),
            ("v1.2", "v1-2"),
            ("…", "unnamed"),
            ("../../etc", "etc"),
        ] {
            assert_eq!(as_file_name(name), file, "{name}");
        }
        assert_eq!(as_file_name(&"ñ".repeat(100)).chars().count(), 30);
    }

    #[test]
    fn a_file_somebody_named_keeps_its_name() {
        for (own, shown, follows) in [
            ("search-orders", "Search orders", true),
            ("search-orders-2", "Search orders", true),
            ("Search", "Search", true),
            ("search", "Search orders", false),
            ("search-orders-old", "Search orders", false),
        ] {
            assert_eq!(follows_its_name(own, shown), follows, "{own}, {shown}");
        }
    }

    #[test]
    fn a_body_file_is_named_from_where_the_request_is() {
        let request = |id: &str| TreeItem::Request(id.to_owned());
        let folder = |id: &str| TreeItem::Folder(id.to_owned());
        for (file, id, item, to, after) in [
            (
                "a.json",
                "c/x/r",
                request("c/x/r"),
                "c/y/r",
                Some("../x/a.json"),
            ),
            (
                "../a.json",
                "c/x/r",
                request("c/x/r"),
                "c/r",
                Some("a.json"),
            ),
            ("a.json", "c/x/r", request("c/x/r"), "c/x/s", None),
            ("a.json", "c/x/r", folder("c/x"), "c/y", None),
            (
                "../../a.json",
                "c/x/r",
                folder("c/x"),
                "c/y/x",
                Some("../../../a.json"),
            ),
            (
                "../x/a.json",
                "c/z/r",
                folder("c/x"),
                "c/y",
                Some("../y/a.json"),
            ),
            ("./b/../a.json", "c/r", folder("c/x"), "c/y", None),
            ("../xx/a.json", "c/z/r", folder("c/x"), "c/y", None),
            ("/home/a.json", "c/x/r", request("c/x/r"), "c/y/r", None),
            ("C:/a.json", "c/x/r", request("c/x/r"), "c/y/r", None),
            ("{{dir}}/a.json", "c/x/r", request("c/x/r"), "c/y/r", None),
        ] {
            let new_id = item.id_after(id, to);
            let read = path_after(file, id, &new_id, &item, to);
            assert_eq!(read.as_deref(), after, "{file} of {id}, {item:?} to {to}");
            // A tab that shows it, and one that will be a request beside it.
            let after = after.unwrap_or(file);
            assert_eq!(item.body_file_after(file, &request(id), to), after);
            if let TreeItem::Folder(_) = &item {
                let beside = folder(parent(id).unwrap());
                assert_eq!(item.body_file_after(file, &beside, to), after);
            }
        }
        let beside = request("c/x/r").body_file_after("a.json", &folder("c/x"), "c/y/r");
        assert_eq!(beside, "a.json", "the one that moves is another");
    }

    #[test]
    fn a_body_file_is_the_same_from_another_folder() {
        for (file, from, to, named) in [
            ("a.json", "c/x", "c/x", "a.json"),
            ("a.json", "c/x", "c", "x/a.json"),
            ("../a.json", "c/x", "c/y/z", "../../a.json"),
            ("a.json", "c/x", "d", "../c/x/a.json"),
            ("C:/a.json", "c/x", "c", "C:/a.json"),
            ("{{dir}}/a.json", "c/x", "c", "{{dir}}/a.json"),
        ] {
            assert_eq!(
                body_file_from(file, from, to),
                named,
                "{file}, {from}, {to}"
            );
        }
    }
}
