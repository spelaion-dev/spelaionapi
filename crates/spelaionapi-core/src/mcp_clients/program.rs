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

/// The one beside the app, where the installers put it, or the first of `path`. An AppImage is each
/// time in another folder, so what is beside it does not count.
pub fn find_program(
    app: Option<&Path>,
    is_app_image: bool,
    path: Option<&OsStr>,
    system: System,
) -> Program {
    let name = match system {
        System::Windows => "spelaionapi.exe",
        System::MacOs | System::Linux => "spelaionapi",
    };
    let beside = app.filter(|_| !is_app_image).and_then(Path::parent);
    let folders = path.map(std::env::split_paths).into_iter().flatten();
    beside
        .map(Path::to_path_buf)
        .into_iter()
        .chain(folders)
        .map(|folder| folder.join(name))
        // The client starts it from a folder of its own.
        .filter(|file| file.is_absolute() && file.is_file())
        // A name that is not text cannot be written in the file.
        .find_map(|file| {
            file.to_str()
                .map(|file| Program::new(file.to_owned(), true))
        })
        .unwrap_or_else(|| Program::new("spelaionapi".to_owned(), false))
}
