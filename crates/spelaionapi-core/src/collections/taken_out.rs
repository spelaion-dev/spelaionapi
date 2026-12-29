//! What a request or a folder is written as to be taken out of its place, for a team's folder of
//! somebody else's: its own file, with only the lines that change.

use std::path::Path;

use spelaion_files::FileOf;

use super::model::{FolderDefaults, Request};
use super::reading::{Whose, check_new_defaults, check_new_request, parse_defaults, parse_request};
use super::saving::{SaveError, as_text};

/// The text of `file`, or a new one when it is not there.
fn old(file: &Path) -> Option<String> {
    std::fs::read_to_string(file).ok()
}

/// The text of `file`, saying `now`, as the request `id` of a team.
pub(crate) fn request_text(file: &Path, id: &str, now: &Request) -> Result<String, SaveError> {
    let whose = Whose {
        of: FileOf::Team,
        id,
    };
    check_new_request(file, now, whose).map_err(SaveError::Invalid)?;
    let parse = |text: &str| parse_request(file, text, whose);
    as_text(file, old(file).as_deref(), now, parse).or_else(|_| as_text(file, None, now, parse))
}

/// The same for the `_folder.toml` of a folder.
pub(crate) fn folder_text(file: &Path, now: &FolderDefaults) -> Result<String, SaveError> {
    check_new_defaults(file, now).map_err(SaveError::Invalid)?;
    let parse = |text: &str| parse_defaults(file, text);
    as_text(file, old(file).as_deref(), now, parse).or_else(|_| as_text(file, None, now, parse))
}
