//! The last requests, folders and environments that the person used, kept in their folder: only
//! their ids. It is a help and nothing else depends on it, so one that cannot be read is none.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use spelaion_files::atomic::{self, NewFileMode};

use super::Target;

/// In the personal folder.
const FILE: &str = "api/last-used.toml";
const VERSION: u32 = 1;
const MOST: usize = 50;
/// In bytes, of the file.
const LONGEST: u64 = 256 * 1024;

static WRITING: Mutex<()> = Mutex::new(());

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    schema_version: u32,
    /// The newest first.
    #[serde(default)]
    used: Vec<Target>,
}

/// Of the person whose folder is `personal`.
#[derive(Debug, Clone)]
pub struct LastUsed {
    file: PathBuf,
}

impl LastUsed {
    pub fn new(personal: &Path) -> Self {
        Self {
            file: personal.join(FILE),
        }
    }

    /// `None`: it is a newer version's, or no file of these.
    fn kept(&self) -> io::Result<Option<Kept>> {
        let mut text = String::new();
        match File::open(&self.file) {
            Ok(file) => file.take(LONGEST).read_to_string(&mut text)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Some(Kept::default()));
            }
            Err(error) => return Err(error),
        };
        let kept = toml::from_str::<Kept>(&text).ok();
        Ok(kept.filter(|kept| kept.schema_version == VERSION))
    }

    /// The newest first.
    pub fn read(&self) -> Vec<Target> {
        let kept = self.kept().ok().flatten();
        kept.map_or_else(Vec::new, |kept| kept.used)
    }

    /// Puts `target` before the others. A file that is not known is left as it is.
    pub fn add(&self, target: Target) -> io::Result<()> {
        // Two at once would each write over the other's.
        let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(Kept { mut used, .. }) = self.kept()? else {
            return Ok(());
        };
        if used.first() == Some(&target) {
            return Ok(());
        }
        used.retain(|one| *one != target);
        used.insert(0, target);
        used.truncate(MOST);
        let kept = Kept {
            schema_version: VERSION,
            used,
        };
        let text = toml::to_string(&kept).map_err(io::Error::other)?;
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        atomic::replace(&self.file, text.as_bytes(), NewFileMode::OwnerOnly)
    }
}
