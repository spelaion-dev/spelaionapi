//! The environment that the person chose last, kept in their folder so that it is still the one
//! when the app starts again. It is only what is offered: each send says its own.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use spelaion_files::atomic::{self, NewFileMode};

/// In the personal folder.
const FILE: &str = "api/active-environment.toml";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Kept {
    schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    environment: Option<String>,
}

/// Its id. A file that cannot be read says none: it holds nothing that is lost.
pub fn active_environment(personal: &Path) -> Option<String> {
    let text = std::fs::read_to_string(personal.join(FILE)).ok()?;
    let kept: Kept = toml::from_str(&text).ok()?;
    kept.environment.filter(|_| kept.schema_version == VERSION)
}

pub fn set_active_environment(personal: &Path, id: Option<&str>) -> io::Result<()> {
    let text = toml::to_string(&Kept {
        schema_version: VERSION,
        environment: id.map(str::to_owned),
    })
    .map_err(io::Error::other)?;
    let file = personal.join(FILE);
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    atomic::replace(&file, text.as_bytes(), NewFileMode::OwnerOnly)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_one_is_still_chosen_the_next_time() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(active_environment(dir.path()), None);
        set_active_environment(dir.path(), Some("prod")).unwrap();
        assert_eq!(active_environment(dir.path()).as_deref(), Some("prod"));
        set_active_environment(dir.path(), None).unwrap();
        assert_eq!(active_environment(dir.path()), None);
        std::fs::write(dir.path().join(FILE), "nonsense").unwrap();
        assert_eq!(active_environment(dir.path()), None);
    }
}
