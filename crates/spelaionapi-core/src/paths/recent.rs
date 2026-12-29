//! The last paths that were looked for in the answers of each saved request, and the pinned ones,
//! in the personal folder. One that may have a secret in it is not kept.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use spelaion_files::atomic::{self, NewFileMode};

use super::MAX_PATH;
use crate::secrets::places_in_text;

/// In the personal folder.
const FILE: &str = "api/response-paths.toml";
const VERSION: u32 = 1;
/// Of a request, apart from the pinned ones.
const MOST_RECENT: usize = 10;
const MOST_PINNED: usize = 50;
/// In bytes, of the file: one that is longer was not written here.
const MOST: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentPath {
    pub path: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    schema_version: u32,
    /// By the id of the request: the pinned ones first, in the order in which they were pinned,
    /// and then the last one that was used.
    #[serde(default)]
    requests: BTreeMap<String, Vec<RecentPath>>,
}

/// A file that cannot be read says none: it is only what is offered.
fn read(personal: &Path) -> Kept {
    let file = personal.join(FILE);
    let is_long = std::fs::metadata(&file).is_ok_and(|it| it.len() > MOST as u64);
    let text = (!is_long).then(|| std::fs::read_to_string(&file).ok());
    let kept = text.flatten().and_then(|text| toml::from_str(&text).ok());
    kept.filter(|kept: &Kept| kept.schema_version == VERSION)
        .unwrap_or_default()
}

/// Changes what the file says, one at a time: what is written is read before it.
fn change(personal: &Path, change: impl FnOnce(&mut Kept)) -> io::Result<()> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut kept = read(personal);
    let before = kept.requests.clone();
    change(&mut kept);
    kept.requests.retain(|_, paths| !paths.is_empty());
    if kept.requests == before {
        return Ok(());
    }
    kept.schema_version = VERSION;
    let text = toml::to_string(&kept).map_err(io::Error::other)?;
    if text.len() > MOST {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let file = personal.join(FILE);
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    atomic::replace(&file, text.as_bytes(), NewFileMode::OwnerOnly)
}

/// The paths of a request, as they are offered.
pub fn recent_paths(personal: &Path, request: &str) -> Vec<RecentPath> {
    read(personal).requests.remove(request).unwrap_or_default()
}

/// Why a path is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptAs {
    /// It was looked for: it is the first that is offered after the pinned ones.
    Used,
    Pinned,
    /// No longer pinned: it is the last one that was used.
    Unpinned,
}

/// Keeps `path` among those of `request`, and says them all. `known` has the ones of a tab: a
/// request that is not saved yet has no others, and takes them with it once it is.
pub fn keep_path(
    personal: &Path,
    request: Option<&str>,
    known: Vec<RecentPath>,
    path: &str,
    kept_as: KeptAs,
) -> io::Result<Vec<RecentPath>> {
    let Some(request) = request else {
        return Ok(placed(known, path, kept_as));
    };
    let mut now = Vec::new();
    change(personal, |kept| {
        let paths = kept.requests.remove(request).unwrap_or(known);
        now = placed(paths, path, kept_as);
        kept.requests.insert(request.to_owned(), now.clone());
    })?;
    Ok(now)
}

fn placed(mut paths: Vec<RecentPath>, path: &str, kept_as: KeptAs) -> Vec<RecentPath> {
    let was_pinned = paths.iter().any(|it| it.pinned && it.path == path);
    // One that is pinned stays where it is.
    let stays = was_pinned && kept_as != KeptAs::Unpinned;
    let is_kept = path.chars().count() <= MAX_PATH && places_in_text(path).is_empty();
    if stays || !is_kept {
        return paths;
    }
    paths.retain(|it| it.path != path);
    let pinned = kept_as == KeptAs::Pinned;
    let mut pins = paths.iter().take_while(|it| it.pinned).count();
    let path = path.to_owned();
    paths.insert(pins, RecentPath { path, pinned });
    pins += usize::from(pinned);
    paths.truncate(pins + MOST_RECENT);
    if pins > MOST_PINNED {
        paths.remove(0);
    }
    paths
}

/// Goes on with the paths of requests that have another id: `after` says it from the one before,
/// and `None` for one that is gone.
pub fn moved_paths(personal: &Path, after: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    change(personal, |kept| {
        let requests = std::mem::take(&mut kept.requests).into_iter();
        let moved = requests.filter_map(|(id, paths)| Some((after(&id)?, paths)));
        kept.requests = moved.collect();
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(personal: &Path, id: &str, path: &str) -> Vec<RecentPath> {
        keep_path(personal, Some(id), Vec::new(), path, KeptAs::Used).unwrap()
    }

    fn pin(personal: &Path, path: &str, kept_as: KeptAs) -> Vec<RecentPath> {
        keep_path(personal, Some("c/r"), Vec::new(), path, kept_as).unwrap()
    }

    fn said(paths: &[RecentPath]) -> Vec<String> {
        let said = |it: &RecentPath| format!("{}{}", if it.pinned { "*" } else { "" }, it.path);
        paths.iter().map(said).collect()
    }

    #[test]
    fn the_last_one_used_is_the_first_and_the_pinned_stay() {
        let dir = tempfile::tempdir().unwrap();
        let personal = dir.path();
        assert_eq!(recent_paths(personal, "c/r"), []);
        for path in ["$.a", "$.b", "$.a", "$.c", "$.c"] {
            used(personal, "c/r", path);
        }
        assert_eq!(said(&recent_paths(personal, "c/r")), ["$.c", "$.a", "$.b"]);
        assert_eq!(recent_paths(personal, "c/other"), []);
        pin(personal, "$.b", KeptAs::Pinned);
        let paths = pin(personal, "$.new", KeptAs::Pinned);
        assert_eq!(said(&paths), ["*$.b", "*$.new", "$.c", "$.a"]);
        // Using one that is pinned leaves it where it is.
        assert_eq!(used(personal, "c/r", "$.new"), paths);
        for at in 0..20 {
            used(personal, "c/r", &format!("$[{at}]"));
        }
        let paths = recent_paths(personal, "c/r");
        assert_eq!(
            (paths.len(), &said(&paths)[..3]),
            (12, &["*$.b", "*$.new", "$[19]"].map(String::from)[..])
        );
        let paths = pin(personal, "$.b", KeptAs::Unpinned);
        assert_eq!(said(&paths)[..2], ["*$.new", "$.b"]);
        for at in 0..60 {
            pin(personal, &format!("$.p{at}"), KeptAs::Pinned);
        }
        assert_eq!(
            recent_paths(personal, "c/r")
                .iter()
                .filter(|it| it.pinned)
                .count(),
            50
        );
    }

    #[test]
    fn one_that_may_have_a_secret_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        for path in [
            "$[?@.token == 'ghp_hunter0123456789abcdefghijklmnopqrst']",
            "$[?@.password == 'hunter2']",
            "//user[password='hunter2']",
        ] {
            used(dir.path(), "c/r", path);
            pin(dir.path(), path, KeptAs::Pinned);
            assert_eq!(recent_paths(dir.path(), "c/r"), [], "{path}");
        }
        assert!(!dir.path().join(FILE).exists());
        // Asking for the name of one is not saying it.
        used(dir.path(), "c/r", "$.password");
        assert_eq!(recent_paths(dir.path(), "c/r").len(), 1);
    }

    #[test]
    fn they_follow_their_request() {
        let dir = tempfile::tempdir().unwrap();
        used(dir.path(), "c/r", "$.a");
        used(dir.path(), "c/gone", "$.b");
        used(dir.path(), "d/r", "$.c");
        moved_paths(dir.path(), |id| match id {
            "c/r" => Some("e/r".to_owned()),
            "c/gone" => None,
            _ => Some(id.to_owned()),
        })
        .unwrap();
        let of = |id| said(&recent_paths(dir.path(), id));
        assert_eq!(
            (of("e/r"), of("c/r"), of("c/gone"), of("d/r")),
            (vec!["$.a".into()], vec![], vec![], vec!["$.c".into()])
        );
    }

    #[test]
    fn a_request_takes_its_paths_with_it_when_it_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let keep = |request, known, path, kept_as| {
            keep_path(dir.path(), request, known, path, kept_as).unwrap()
        };
        let known = keep(None, Vec::new(), "$.a", KeptAs::Used);
        let known = keep(None, known, "$.b", KeptAs::Pinned);
        assert!(!dir.path().join(FILE).exists());
        let saved = keep(Some("c/r"), known.clone(), "$.c", KeptAs::Used);
        assert_eq!(said(&saved), ["*$.b", "$.c", "$.a"]);
        assert_eq!(recent_paths(dir.path(), "c/r"), saved);
        // It has its own by then.
        let saved = keep(Some("c/r"), known, "$.d", KeptAs::Used);
        assert_eq!(said(&saved), ["*$.b", "$.d", "$.c", "$.a"]);
    }

    #[test]
    fn a_file_that_is_not_understood_says_none() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("api")).unwrap();
        for text in [
            "nonsense",
            "schema_version = 2\n[requests]\n'c/r' = [{ path = '$' }]\n",
        ] {
            std::fs::write(dir.path().join(FILE), text).unwrap();
            assert_eq!(recent_paths(dir.path(), "c/r"), []);
        }
        used(dir.path(), "c/r", "$.a");
        assert_eq!(recent_paths(dir.path(), "c/r").len(), 1);
    }
}
