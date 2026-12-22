//! What a request cannot do, whoever wrote it: send a file from outside its collection, hold a
//! secret, or have the app write somewhere else. A team's files come from whoever can push to
//! its repository. Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

use std::path::{Path, PathBuf};

use spelaion_files::FileOf;

use super::template::has_variable;

/// Whether the path `file` of the request `id` (`<collection>/…/<request>`), as it is written,
/// stays inside its collection. A team's request can name no other file: a pull could send
/// someone's private key.
///
/// This is half of the check. Whoever opens the file also asks after replacing its variables,
/// and refuses one that leaves through a link.
pub fn body_file_stays_inside(id: &str, file: &str) -> bool {
    // On Windows `\` separates too, and `:` starts at a drive or names a stream.
    if file.is_empty() || file.starts_with('/') || file.contains(['\\', ':', '\0']) {
        return false;
    }
    // Folders between the collection and the request: `shop/orders/import` has one.
    let mut inside = id.split('/').count().saturating_sub(2);
    for part in file.split('/') {
        match part {
            ".." => match inside.checked_sub(1) {
                Some(above) => inside = above,
                None => return false,
            },
            "" | "." => {}
            // Windows drops the dots and spaces a name ends in: `.. ` would be `..`.
            _ if part.ends_with(['.', ' ']) => return false,
            _ => inside += 1,
        }
    }
    true
}

/// Whether a `token`, a `password` or an API key's `value` leaves the secret to an environment.
/// One written here would be in git for everyone who can read it.
pub(super) fn is_by_variable(value: &str) -> bool {
    has_variable(value)
}

/// Whether `path` is a link, to a file or to a folder: what is written there lands elsewhere.
pub(super) fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_symlink())
}

/// The link that every request in `apis` would be read and written through, if there is one: a
/// pull can bring `apis`, or the whole `.spelaion/` it is in, as a link to anywhere. A person's
/// own requests are wherever they put them.
pub(super) fn link_to_all(apis: &Path, of: FileOf) -> Option<PathBuf> {
    match of {
        FileOf::Person => None,
        FileOf::Team => [apis.parent()?, apis]
            .into_iter()
            .find(|path| is_link(path))
            .map(Path::to_path_buf),
    }
}
