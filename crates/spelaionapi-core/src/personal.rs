//! The personal folder: the brand's, which the three products share. SpelaionAPI's own state is
//! under `api/` in it (ADR-002). Copied from SpelaionSSH's `spelaionssh-config` (`a854f14`)
//! until `spelaion-files` holds it (ADR-001).

use std::ffi::OsString;
use std::path::PathBuf;

/// The environment variable that puts the personal folder somewhere else. The three products
/// read the same one.
pub const USER_DIR_VARIABLE: &str = "SPELAION_USER_DIR";

/// The personal folder: `SPELAION_USER_DIR`, else `%APPDATA%\spelaion` on Windows,
/// `~/Library/Application Support/spelaion` on macOS, `$XDG_CONFIG_HOME/spelaion` or
/// `~/.config/spelaion` on Linux. `None` when the system names no folder for it.
pub fn personal_folder() -> Option<PathBuf> {
    personal_folder_from(&|name| std::env::var_os(name))
}

type Lookup<'a> = &'a dyn Fn(&str) -> Option<OsString>;

fn personal_folder_from(env: Lookup<'_>) -> Option<PathBuf> {
    env(USER_DIR_VARIABLE)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| default_personal_folder_from(env))
}

fn default_personal_folder_from(env: Lookup<'_>) -> Option<PathBuf> {
    let absolute = |name: &str| env(name).map(PathBuf::from).filter(|p| p.is_absolute());
    #[cfg(windows)]
    let base = absolute("APPDATA");
    #[cfg(target_os = "macos")]
    let base = absolute("HOME").map(|home| home.join("Library/Application Support"));
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = absolute("XDG_CONFIG_HOME").or_else(|| absolute("HOME").map(|h| h.join(".config")));
    base.map(|dir| dir.join("spelaion"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        }
    }

    #[test]
    fn the_variable_moves_the_personal_folder() {
        let lookup = env(&[(USER_DIR_VARIABLE, "/somewhere/else")]);
        assert_eq!(
            personal_folder_from(&lookup),
            Some(PathBuf::from("/somewhere/else"))
        );
        // Empty is the same as unset.
        let lookup = env(&[(USER_DIR_VARIABLE, "")]);
        assert_eq!(personal_folder_from(&lookup), None);
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_personal_folder_is_in_appdata() {
        let lookup = env(&[("APPDATA", r"C:\Users\ana\AppData\Roaming")]);
        assert_eq!(
            personal_folder_from(&lookup),
            Some(PathBuf::from(r"C:\Users\ana\AppData\Roaming\spelaion"))
        );
        // A relative APPDATA is not trusted to mean anything.
        assert_eq!(personal_folder_from(&env(&[("APPDATA", "Roaming")])), None);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn on_linux_the_personal_folder_follows_xdg() {
        let lookup = env(&[("HOME", "/home/ana")]);
        assert_eq!(
            personal_folder_from(&lookup),
            Some(PathBuf::from("/home/ana/.config/spelaion"))
        );
        let lookup = env(&[("HOME", "/home/ana"), ("XDG_CONFIG_HOME", "/cfg")]);
        assert_eq!(
            personal_folder_from(&lookup),
            Some(PathBuf::from("/cfg/spelaion"))
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_personal_folder_is_in_application_support() {
        let lookup = env(&[("HOME", "/Users/ana")]);
        assert_eq!(
            personal_folder_from(&lookup),
            Some(PathBuf::from(
                "/Users/ana/Library/Application Support/spelaion"
            ))
        );
    }
}
