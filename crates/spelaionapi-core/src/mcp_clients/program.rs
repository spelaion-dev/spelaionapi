//! Which `spelaionapi` the clients start.

use std::ffi::OsStr;
use std::path::Path;

use super::System;

/// What a client runs to start the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub command: String,
    pub args: Vec<String>,
    /// Whether it was found. If not, `command` is only its name.
    pub is_found: bool,
}

impl Program {
    fn new(command: String, is_found: bool) -> Self {
        let args = vec!["mcp".to_owned()];
        Self {
            command,
            args,
            is_found,
        }
    }
}

/// The one beside the app, where the installers put it, or the first of `path`. One that goes away
/// when the app closes does not count: a client keeps its path. `mounted` is the folder where an
/// AppImage is while it is open, which its start puts in `path` too.
pub fn find_program(
    app: Option<&Path>,
    mounted: Option<&Path>,
    path: Option<&OsStr>,
    system: System,
) -> Program {
    let name = match system {
        System::Windows => "spelaionapi.exe",
        System::MacOs | System::Linux => "spelaionapi",
    };
    let beside = app.and_then(Path::parent);
    let folders = path.map(std::env::split_paths).into_iter().flatten();
    beside
        .map(Path::to_path_buf)
        .into_iter()
        .chain(folders)
        .map(|folder| folder.join(name))
        // The client starts it from a folder of its own.
        .filter(|file| file.is_absolute() && file.is_file())
        .filter(|file| !mounted.is_some_and(|folder| is_inside(file, folder)))
        .filter(|file| !matches!(system, System::MacOs) || !is_of_a_download(file))
        // A name that is not text cannot be written in the file.
        .find_map(|file| {
            file.to_str()
                .map(|file| Program::new(file.to_owned(), true))
        })
        .unwrap_or_else(|| Program::new("spelaionapi".to_owned(), false))
}

/// Whether `file` is in `folder`, by the names that they are given or by where they really are.
fn is_inside(file: &Path, folder: &Path) -> bool {
    // Everything would be inside of an empty one.
    folder.is_absolute()
        && (file.starts_with(folder)
            || file
                .canonicalize()
                .and_then(|file| Ok(file.starts_with(folder.canonicalize()?)))
                .unwrap_or(false))
}

/// Whether macOS has `file` only while its app is open: in the image that was downloaded, whose app
/// is in the first folder of its volume, or in the copy that it makes of what was not moved to
/// where the applications are. An app that is deeper in a volume is of another disk, and stays.
pub(super) fn is_of_a_download(file: &Path) -> bool {
    let names: Vec<_> = file.iter().filter_map(OsStr::to_str).collect();
    let is_in_image =
        matches!(names.as_slice(), [_, "Volumes", _, app, ..] if app.ends_with(".app"));
    is_in_image || names.contains(&"AppTranslocation")
}
