//! The file of what the person trusts, `api/trusted-folders.toml` in their folder. A team's
//! folder has none: `spelaionapi check` refuses its `api`.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use spelaion_files::atomic::{self, NewFileMode};
use spelaion_files::keychain_names::FolderRoot;
use spelaion_files::trust::Snapshot;

use super::snapshots::Contents;
use super::{Now, Review, Reviewed};

/// In the personal folder.
const FILE: &str = "api/trusted-folders.toml";
const VERSION: u32 = 1;

/// The team folders that a person trusts, each as it was when they said so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedFolders {
    file: PathBuf,
}

/// Why it is not known what is trusted. Nothing of a team is sent then.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TrustError {
    #[error("{}: {detail}", file.display())]
    File { file: PathBuf, detail: String },
    /// It is not written over: what is in it may be another version's.
    #[error("{} does not say what is trusted in a way that this version reads", file.display())]
    NotRead { file: PathBuf },
    #[error("the team's folder {} could not be found: {detail}", folder.display())]
    Folder { folder: PathBuf, detail: String },
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    schema_version: u32,
    #[serde(default)]
    folders: Vec<KeptFolder>,
}

/// What is trusted of a team's folder.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct KeptFolder {
    root: String,
    /// What each one said.
    #[serde(default)]
    pub items: BTreeMap<String, Snapshot>,
    /// What each file had. One can be an item too: a body can be the file of a request.
    #[serde(default)]
    pub files: BTreeMap<String, Contents>,
}

impl TrustedFolders {
    /// Of the person whose folder is `personal`.
    pub fn new(personal: &Path) -> Self {
        Self {
            file: personal.join(FILE),
        }
    }

    fn failed(&self, error: &io::Error) -> TrustError {
        TrustError::File {
            file: self.file.clone(),
            detail: error.to_string(),
        }
    }

    fn load(&self) -> Result<Kept, TrustError> {
        let text = match std::fs::read_to_string(&self.file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Kept::default()),
            Err(error) => return Err(self.failed(&error)),
        };
        let kept = toml::from_str::<Kept>(&text).ok();
        kept.filter(|kept| kept.schema_version == VERSION)
            .ok_or_else(|| TrustError::NotRead {
                file: self.file.clone(),
            })
    }

    fn save(&self, mut kept: Kept) -> Result<(), TrustError> {
        kept.schema_version = VERSION;
        let text = toml::to_string(&kept).map_err(|error| self.failed(&io::Error::other(error)))?;
        let folder = self.file.parent().unwrap_or(&self.file);
        std::fs::create_dir_all(folder)
            .and_then(|()| atomic::replace(&self.file, text.as_bytes(), NewFileMode::OwnerOnly))
            .map_err(|error| self.failed(&error))
    }

    /// What is trusted of the folder that is really in `root`; `None`, nothing.
    pub(super) fn folder(&self, root: &FolderRoot) -> Result<Option<KeptFolder>, TrustError> {
        let folders = self.load()?.folders;
        Ok(folders.into_iter().find(|one| one.root == root.as_str()))
    }

    /// The person said yes to all of `review`: to what it shows, whatever the files say by now.
    /// What they had trusted and is not in it stays so.
    pub fn trust(&self, review: &Review) -> Result<(), TrustError> {
        let root = review.root.to_str().ok_or_else(|| TrustError::Folder {
            folder: review.root.clone(),
            detail: "its path is not text".to_owned(),
        })?;
        let mut kept = self.load()?;
        let at = kept.folders.iter().position(|one| one.root == root);
        let at = at.unwrap_or_else(|| {
            kept.folders.push(KeptFolder {
                root: root.to_owned(),
                ..KeptFolder::default()
            });
            kept.folders.len() - 1
        });
        let folder = &mut kept.folders[at];
        for Reviewed { item, now, .. } in &review.items {
            match now {
                Now::Says(snapshot) => {
                    folder.items.insert(item.clone(), snapshot.clone());
                }
                Now::Has(contents) => {
                    folder.files.insert(item.clone(), contents.clone());
                }
                Now::Gone => {
                    folder.items.remove(item);
                }
            }
        }
        self.save(kept)
    }

    /// Trusts nothing of the team's `folder` from now on.
    pub fn forget(&self, folder: &Path) -> Result<(), TrustError> {
        let root = root_of(folder)?;
        let mut kept = self.load()?;
        kept.folders.retain(|one| one.root != root.as_str());
        self.save(kept)
    }
}

/// Where the team's `folder` really is: another path to it is the same folder, and another folder
/// put in its place is not told apart but by what it has.
pub(super) fn root_of(folder: &Path) -> Result<FolderRoot, TrustError> {
    FolderRoot::of(folder).map_err(|error| TrustError::Folder {
        folder: folder.to_path_buf(),
        detail: error.to_string(),
    })
}
