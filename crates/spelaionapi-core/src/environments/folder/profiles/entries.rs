//! What the entries of a profile's passwords are called in the keychain, and what they were.
//!
//! SpelaionDB before its 0.22 and SpelaionSSH before its 0.11 called a team folder's in another
//! way, and both still read an older name where there is nothing under the one of today. So what is
//! under one is moved and forgotten here too: left behind, those two would say it to the server
//! that is in that place now.

use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use spelaion_files::keychain_names::{KeychainScope, older_name, only_this_folder};

use super::passwords::PasswordOf;
use crate::collections::SaveError;
use crate::problem::{FileProblem, ProblemReason};

/// SpelaionDB's list of the folders that the person trusts, in their folder.
const LIST: &str = "trusted-workspaces.toml";

/// The newest one whose folders are known to be where they are looked for.
const LIST_VERSION: u32 = 2;

/// Those of one profile.
pub(super) struct Entries {
    pub scope: KeychainScope,
    /// The person's folder.
    pub personal: PathBuf,
    pub profile: String,
}

impl Entries {
    pub fn today(&self, of: PasswordOf) -> String {
        match of {
            PasswordOf::Proxy => self.scope.proxy_password(&self.profile),
            PasswordOf::Hop(n) => self.scope.hop_password(&self.profile, n),
        }
    }

    /// The older names, in the order that the other two look for them. One that another folder can
    /// have written is not here, and those two do not read it either.
    ///
    /// SpelaionSSH asks its own list too, and so reads no name that SpelaionDB would not: whether
    /// any of them reads it is for SpelaionDB's to say. An error when that cannot be known.
    pub fn older(&self, of: PasswordOf) -> Result<Vec<String>, SaveError> {
        let KeychainScope::Folder(root) = &self.scope else {
            return Ok(Vec::new());
        };
        let today = self.today(of);
        let list = OnceCell::new();
        let was_trusted = |folder: &Path| {
            let list = list.get_or_init(|| trusted_in_spelaiondb(&self.personal));
            list.as_ref().map_or(true, |all| all.contains(folder))
        };
        let mut older: Vec<String> = older_name(root, &today, &was_trusted).into_iter().collect();
        // SpelaionSSH wrote a folder of Windows without its `\\?\`.
        let own = today.strip_prefix(&self.scope.entry(""));
        if let (Some(own), Some(plain)) = (own, without_prefix(root.as_str()))
            && only_this_folder(plain, own, &was_trusted)
        {
            older.push(format!("repo:{plain}/{own}"));
        }
        match list.into_inner() {
            Some(Err(problem)) => Err(SaveError::DoesNotLoad(problem)),
            Some(Ok(_)) | None => Ok(older),
        }
    }
}

/// `root`, a path on a drive of Windows in its full form, as every other program writes it.
fn without_prefix(root: &str) -> Option<&str> {
    let plain = root.strip_prefix(r"\\?\")?;
    (plain.as_bytes().get(1) == Some(&b':')).then_some(plain)
}

/// What is read of the list. Nothing is trusted because of it.
#[derive(Deserialize)]
struct List {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    trusted: BTreeSet<PathBuf>,
    #[serde(default)]
    legacy: BTreeSet<PathBuf>,
    #[serde(default)]
    pinned: Vec<Pinned>,
}

#[derive(Deserialize)]
struct Pinned {
    root: PathBuf,
}

/// The folders that it names, also the ones that are not on the disk now.
fn trusted_in_spelaiondb(personal: &Path) -> Result<BTreeSet<PathBuf>, FileProblem> {
    let file = personal.join(LIST);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => return Err(FileProblem::unreadable(&file, &error)),
    };
    let list: List =
        toml::from_str(&text).map_err(|error| FileProblem::from_toml(&file, &text, &error))?;
    if list.version > LIST_VERSION {
        let detail = "a newer version of SpelaionDB wrote it".to_owned();
        return Err(FileProblem::new(&file, ProblemReason::Shared { detail }));
    }
    let pinned = list.pinned.into_iter().map(|one| one.root);
    let named = list.trusted.into_iter().chain(list.legacy);
    Ok(named.chain(pinned).collect())
}
