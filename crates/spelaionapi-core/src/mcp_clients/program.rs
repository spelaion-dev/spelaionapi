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
        .filter(|file| match system {
            System::Windows => true,
            System::MacOs => !is_of_a_download(file),
            System::Linux => !is_of_an_app_image(file),
        })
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

/// Whether `file` is in the folder of any AppImage that is open, by what its runtime calls it. After
/// an update the one before is still there, and in the `PATH` of the new one.
fn is_of_an_app_image(file: &Path) -> bool {
    let is_one = |file: &Path| {
        file.iter()
            .filter_map(OsStr::to_str)
            .any(|name| name.starts_with(".mount_") || name.starts_with("appimage_extracted_"))
    };
    is_one(file) || file.canonicalize().is_ok_and(|file| is_one(&file))
}

/// Whether macOS has `file` only while its app is open: in the image that was downloaded, whose
/// volume is called as the app, or in the copy that it makes of what was not moved to where the
/// applications are. An app in a volume of another name is of another disk, and stays.
pub(super) fn is_of_a_download(file: &Path) -> bool {
    let names: Vec<_> = file.iter().filter_map(OsStr::to_str).collect();
    let is_in_image = matches!(names.as_slice(), [_, "Volumes", volume, app, ..]
        // A second one is `SpelaionAPI 1`.
        if app.strip_suffix(".app").is_some_and(|app| volume.starts_with(app)));
    is_in_image || names.contains(&"AppTranslocation")
}
