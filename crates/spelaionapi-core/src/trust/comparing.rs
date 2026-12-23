//! What a send uses of a team's folder, or all that the folder has, against what is trusted.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use spelaion_files::FileOf;
use spelaion_files::keychain_names::FolderRoot;
use spelaion_files::trust::Snapshot;
use spelaion_files::types::{CONNECTION_TYPES_FILE, TypeConfig};

use super::kept::{KeptFolder, TrustError, TrustedFolders, root_of};
use super::snapshots::{Contents, differences, snapshot};
use super::{Change, Now, Review, Reviewed, Said};
use crate::collections::{
    Beside, Body, CollectionsFolder, DEFAULTS_FILE, Defaults, Folder, Inherited, Request,
    open_body_file,
};
use crate::environments::{EnvironmentsFolder, OpenEnvironment};

/// What a file has.
pub(crate) fn contents_of(file: &mut File) -> io::Result<Contents> {
    Contents::of_file(file)
}

/// A file of a team that is not as it was trusted, with what it has now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileNow {
    root: PathBuf,
    is_new: bool,
    file: Reviewed,
}

impl From<FileNow> for Review {
    fn from(FileNow { root, is_new, file }: FileNow) -> Self {
        Self {
            root,
            is_new,
            items: vec![file],
        }
    }
}

/// A send whose request, folders and environment are as they were trusted. Its files are looked
/// at with this as each one is opened.
#[derive(Debug)]
pub(crate) struct Vetted {
    root: FolderRoot,
    files: BTreeMap<String, Contents>,
}

impl Vetted {
    /// Whether the file that is really in `path` can be sent, having `contents`.
    pub fn check(&self, path: &Path, contents: Contents) -> Result<(), Box<FileNow>> {
        let item = item_of(&self.root, path);
        let before = self.files.get(&item);
        match changed_file(item, before, contents) {
            None => Ok(()),
            Some(file) => Err(Box::new(FileNow {
                root: self.root.as_path().to_path_buf(),
                is_new: false,
                file,
            })),
        }
    }

    pub fn check_bytes(&self, path: &Path, bytes: &[u8]) -> Result<(), Box<FileNow>> {
        self.check(path, Contents::of(bytes))
    }
}

/// `path` from the folder, with `/`.
fn item_of(root: &FolderRoot, path: &Path) -> String {
    let inside = path.strip_prefix(root.as_path()).unwrap_or(path);
    let parts: Vec<_> = inside.iter().map(|part| part.to_string_lossy()).collect();
    parts.join("/")
}

fn request_item(id: &str) -> String {
    format!("apis/{id}.toml")
}

fn folder_item(id: &str) -> String {
    format!("apis/{id}/{DEFAULTS_FILE}")
}

fn environment_item(id: &str) -> String {
    format!("environments/{id}.toml")
}

fn type_item(id: &str) -> String {
    format!("{CONNECTION_TYPES_FILE}: {id}")
}

fn changed_file(item: String, before: Option<&Contents>, now: Contents) -> Option<Reviewed> {
    if before == Some(&now) {
        return None;
    }
    let bytes = |contents: &Contents| Said::Bytes(contents.bytes);
    Some(Reviewed {
        item,
        changes: vec![Change {
            field: String::new(),
            before: before.map(bytes),
            after: Some(bytes(&now)),
        }],
        now: Now::Has(now),
    })
}

/// What was looked at, and what of it is not as it was trusted.
struct Comparing {
    root: FolderRoot,
    kept: Option<KeptFolder>,
    items: Vec<Reviewed>,
    seen: BTreeSet<String>,
}

impl Comparing {
    fn new(trusted: &TrustedFolders, folder: &Path) -> Result<Self, TrustError> {
        let root = root_of(folder)?;
        Ok(Self {
            kept: trusted.folder(&root)?,
            root,
            items: Vec::new(),
            seen: BTreeSet::new(),
        })
    }

    fn says<T: Serialize>(&mut self, item: String, says: Option<&T>) -> Result<(), TrustError> {
        let place = format!("{}\n{item}", self.root);
        let now = match says {
            None => None,
            Some(says) => Some(snapshot(says, &place).ok_or_else(|| TrustError::File {
                file: self.root.as_path().join(&item),
                detail: "what it says cannot be compared".to_owned(),
            })?),
        };
        self.says_now(item, now);
        Ok(())
    }

    fn says_now(&mut self, item: String, now: Option<Snapshot>) {
        let before = self.kept.as_ref().and_then(|kept| kept.items.get(&item));
        let changes = differences(before, now.as_ref());
        if !changes.is_empty() {
            self.items.push(Reviewed {
                item,
                changes,
                now: now.map_or(Now::Gone, Now::Says),
            });
        }
    }

    /// What the file that is really in `path` has. One that cannot be read is not sent, which is
    /// told when it is opened for that.
    fn has(&mut self, path: &Path, opened: &mut File) {
        let item = item_of(&self.root, path);
        if !self.seen.insert(item.clone()) {
            return;
        }
        let Ok(contents) = Contents::of_file(opened) else {
            return;
        };
        let before = self.kept.as_ref().and_then(|kept| kept.files.get(&item));
        self.items.extend(changed_file(item, before, contents));
    }

    /// The same, when its size does not say already that it changed or may not have: it is read
    /// again when it is opened to be sent.
    fn has_another_size(&mut self, path: &Path, opened: &mut File) {
        let item = item_of(&self.root, path);
        let before = self.kept.as_ref().and_then(|kept| kept.files.get(&item));
        let bytes = opened.metadata().map(|meta| meta.len()).ok();
        if before.map(|before| before.bytes) != bytes {
            self.has(path, opened);
        }
    }

    fn environment(&mut self, environment: &OpenEnvironment) -> Result<(), TrustError> {
        self.says(environment_item(&environment.id), Some(&environment.says))?;
        for path in environment.authority_files() {
            if let Ok(mut opened) = File::open(&path) {
                self.has(&path, &mut opened);
            }
        }
        Ok(())
    }

    /// A type that says nothing still counts: with it the person's own waives nothing.
    fn kind(&mut self, id: &str, says: Option<&TypeConfig>) -> Result<(), TrustError> {
        self.says(type_item(id), says)
    }

    fn review(self) -> Review {
        Review {
            root: self.root.as_path().to_path_buf(),
            is_new: self.kept.is_none(),
            items: self.items,
        }
    }
}

/// The names of the files of `body`, without the ones that have a variable: which file that is
/// is known when it is sent.
fn files_of(body: Option<&Body>) -> impl Iterator<Item = &String> {
    let files = body.map(crate::send::files_of).unwrap_or_default();
    files.into_iter().filter(|file| !file.contains("{{"))
}

/// What a send uses of a team.
pub(crate) struct Used<'a> {
    /// What its folders give, when they are the team's.
    pub given: Option<&'a Inherited>,
    /// The saved request that it was, as its file said.
    pub request: Option<(&'a str, &'a Request)>,
    pub body: Option<&'a Body>,
    /// When it is the team's.
    pub environment: Option<&'a OpenEnvironment>,
}

impl TrustedFolders {
    /// All that is not as it was trusted in the team's `folder`, a `.spelaion/`. A file that does
    /// not load is not in it: nothing of it can be sent.
    pub fn review(&self, folder: &Path) -> Result<Review, TrustError> {
        let mut comparing = Comparing::new(self, folder)?;
        // Nothing of the person's is looked at: an environment of a team is what the team says.
        let environments = EnvironmentsFolder::team(folder, folder);
        for environment in environments.of_the_team() {
            comparing.environment(&environment)?;
        }
        let types = environments.types_of_the_team();
        for (id, says) in types.iter().flatten() {
            comparing.kind(id, Some(says))?;
        }
        let requests = CollectionsFolder::new(folder, FileOf::Team);
        for collection in &requests.load().collections {
            of_folder(&mut comparing, &requests, collection)?;
        }
        comparing.items.sort_by(|a, b| a.item.cmp(&b.item));

        // What is gone gives nothing any more, and that can change what is sent too.
        let items = comparing.kept.iter().flat_map(|kept| kept.items.keys());
        let is_gone = |item: &&String| match item.strip_prefix(&type_item("")) {
            Some(id) => types.as_ref().is_some_and(|types| !types.contains_key(id)),
            None => {
                item.ends_with(&format!("/{DEFAULTS_FILE}"))
                    && !comparing.root.as_path().join(item).exists()
            }
        };
        let gone: Vec<String> = items.filter(is_gone).cloned().collect();
        for item in gone {
            comparing.says_now(item, None);
        }
        Ok(comparing.review())
    }

    /// Whether what a send uses is as it was trusted: what it needs to go on, or what has to be
    /// reviewed first.
    pub(crate) fn vet(
        &self,
        folder: &Path,
        used: &Used<'_>,
    ) -> Result<Result<Vetted, Review>, TrustError> {
        let mut comparing = Comparing::new(self, folder)?;
        if let Some(environment) = used.environment {
            comparing.environment(environment)?;
            if let Some((id, says)) = environment.teams_type() {
                comparing.kind(&id, says)?;
            }
        }
        if let Some(given) = used.given {
            for (id, says) in given.levels() {
                comparing.says(folder_item(id), says.as_ref())?;
            }
            if let Some((id, says)) = used.request {
                comparing.says(request_item(id), Some(says))?;
            }
            for file in files_of(used.body) {
                if let Ok((path, mut opened)) = open_body_file(file, given.beside()) {
                    comparing.has_another_size(&path, &mut opened);
                }
            }
        }
        // Without having been trusted there is no yes to go on with, even if there is nothing to
        // show.
        if !comparing.items.is_empty() || comparing.kept.is_none() {
            return Ok(Err(comparing.review()));
        }
        let files = comparing.kept.map(|kept| kept.files).unwrap_or_default();
        Ok(Ok(Vetted {
            root: comparing.root,
            files,
        }))
    }
}

fn of_folder(
    comparing: &mut Comparing,
    requests: &CollectionsFolder,
    folder: &Folder,
) -> Result<(), TrustError> {
    match &folder.defaults {
        Defaults::Loaded { says, .. } => {
            comparing.says(folder_item(&folder.id), Some(says))?;
        }
        Defaults::None | Defaults::Broken(_) => {}
    }
    for request in &folder.requests {
        let Ok(says) = &request.content else { continue };
        comparing.says(request_item(&request.id), Some(says))?;
        let beside: Beside = requests.beside(&folder.id);
        for file in files_of(says.body.as_ref()) {
            if let Ok((path, mut opened)) = open_body_file(file, Some(&beside)) {
                comparing.has(&path, &mut opened);
            }
        }
    }
    for inner in &folder.folders {
        of_folder(comparing, requests, inner)?;
    }
    Ok(())
}
