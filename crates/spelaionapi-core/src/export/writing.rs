//! The files of an export, in the folder that the person says: all of them, or none, and never
//! over one that is there without being told to.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use spelaion_files::atomic::{self, NewFileMode};

use super::Export;

/// Why an export is in no file.
#[derive(Debug, thiserror::Error)]
pub enum NotWritten {
    #[error("the folder has to be a whole path")]
    NotWhole,
    #[error("{} is not a folder", folder.display())]
    NoFolder { folder: PathBuf },
    /// By their names. Nothing was written.
    #[error("there already: {}", files.join(", "))]
    AlreadyThere { files: Vec<String> },
    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },
}

impl Export {
    /// Writes its files in `folder`, and says where each one is. Over one that is there only when
    /// its name is in `over`: the ones that the person was told.
    pub fn write(&self, folder: &Path, over: &[String]) -> Result<Vec<PathBuf>, NotWritten> {
        if !folder.is_absolute() {
            return Err(NotWritten::NotWhole);
        }
        if !folder.is_dir() {
            return Err(NotWritten::NoFolder {
                folder: folder.to_path_buf(),
            });
        }
        let is_there = |name: &String| std::fs::symlink_metadata(folder.join(name)).is_ok();
        let there: Vec<String> = self.files().into_iter().filter(is_there).collect();
        if there.iter().any(|name| !over.contains(name)) {
            return Err(NotWritten::AlreadyThere { files: there });
        }
        let mut made: Vec<PathBuf> = Vec::new();
        let mut written = Vec::new();
        for file in &self.files {
            let path = folder.join(&file.name);
            let is_new = !there.contains(&file.name);
            let done = if is_new {
                write_new(folder, &path, &file.bytes)
            } else {
                atomic::replace(&path, &file.bytes, NewFileMode::Default)
            };
            match done {
                Ok(()) if is_new => made.push(path.clone()),
                Ok(()) => {}
                Err(source) => {
                    for path in made {
                        let _ = std::fs::remove_file(path);
                    }
                    return Err(if source.kind() == io::ErrorKind::AlreadyExists {
                        NotWritten::AlreadyThere {
                            files: vec![file.name.clone()],
                        }
                    } else {
                        NotWritten::Io { file: path, source }
                    });
                }
            }
            written.push(path);
        }
        Ok(written)
    }
}

/// Never over one that somebody made a moment ago.
fn write_new(folder: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = tempfile::Builder::new()
        .prefix(".spelaionapi-")
        .tempfile_in(folder)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(())
}
