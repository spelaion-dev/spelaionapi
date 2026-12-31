//! Signed updates of the app itself, after SpelaionSSH's. The source is the project's GitHub
//! releases: Tauri's updater plugin downloads the installer for this system and checks its
//! signature, and the version it was signed for, against the public key of
//! `tauri.update.conf.json` before anything is installed. One that was tampered with, or that
//! another key signed, is refused.
//!
//! Only an installer of the release workflow updates itself: that file gives it the key and where
//! to look. Any other build has no updater and says so (`UpdateCheckItem::NotConfigured`).
//!
//! An update is installed only when the person asks, in two steps: it is downloaded and checked,
//! and then the page keeps the open tabs as they are and has it installed. Only in the one copy of
//! the app that runs: the installer of Windows closes the others without asking.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_core::running::{Alone, Running};
use spelaionapi_desktop_macros::command;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};
use tauri_specta::Event;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::open_tabs::Keeping;
use crate::sends::Sends;
use crate::window::WindowClosing;

/// Whether this build can update itself, and the update on its way.
pub struct Updates {
    configured: bool,
    /// This copy, for the others to see. `None` without a personal folder, or when it cannot be
    /// written: then nothing tells whether there are others.
    running: Option<Running>,
    /// What the last check found, for the person's answer.
    offered: Mutex<Option<Update>>,
    /// What was downloaded and is what SpelaionAPI's key signed, to be installed.
    downloaded: Mutex<Option<(Update, Vec<u8>)>>,
}

impl Updates {
    pub fn new<R: tauri::Runtime>(context: &tauri::Context<R>, personal: Option<&Path>) -> Self {
        let configured = context.config().plugins.0.contains_key("updater");
        Self {
            configured,
            running: personal
                .filter(|_| configured)
                .and_then(|personal| Running::new(personal).ok()),
            offered: Mutex::new(None),
            downloaded: Mutex::new(None),
        }
    }

    pub fn configured(&self) -> bool {
        self.configured
    }

    /// Refuses while another copy of the app runs. No other counts until what this gives goes.
    fn alone(&self) -> CmdResult<Option<Alone<'_>>> {
        match &self.running {
            Some(running) => match running.alone() {
                None => Err(CommandError::UpdateNotAlone),
                alone => Ok(alone),
            },
            None => Ok(None),
        }
    }
}

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The updater. The page is given no permission on its commands: it goes through this module's.
pub fn plugin<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R, tauri_plugin_updater::Config> {
    tauri_plugin_updater::Builder::new().build()
}

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UpdateCheckItem {
    /// This build cannot update itself: the release workflow did not make it.
    NotConfigured {
        current: String,
    },
    UpToDate {
        current: String,
    },
    /// A newer version, kept until the person installs it or another check is made.
    Available {
        current: String,
        version: String,
        /// The release's notes, as it says them.
        notes: Option<String>,
    },
}

/// How much of the update has arrived.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    /// In bytes.
    pub received: u32,
    /// Its size, when the server says it.
    pub total: Option<u32>,
}

fn bytes(amount: u64) -> u32 {
    u32::try_from(amount).unwrap_or(u32::MAX)
}

/// Why an update that was asked for is not installed: refused when it is not what SpelaionAPI's
/// key signed for that version, failed otherwise.
fn not_installed(version: &str, error: &tauri_plugin_updater::Error) -> CommandError {
    use tauri_plugin_updater::Error as E;
    let detail = error.to_string();
    if matches!(
        error,
        E::Minisign(_)
            | E::Base64(_)
            | E::SignatureUtf8(_)
            | E::SignedVersionMismatch { .. }
            | E::MissingSignedVersion
    ) {
        CommandError::UpdateRefused {
            version: version.to_owned(),
            detail,
        }
    } else {
        CommandError::UpdateFailed { detail }
    }
}

/// Looks for a newer version of the app.
#[command]
pub async fn check_for_update(
    app: AppHandle,
    updates: State<'_, Updates>,
) -> CmdResult<UpdateCheckItem> {
    let current = app.package_info().version.to_string();
    if !updates.configured() {
        return Ok(UpdateCheckItem::NotConfigured { current });
    }
    let failed = |error: tauri_plugin_updater::Error| CommandError::UpdateCheckFailed {
        detail: error.to_string(),
    };
    let found = app
        .updater()
        .map_err(failed)?
        .check()
        .await
        .map_err(failed)?;
    let item = match &found {
        Some(update) => UpdateCheckItem::Available {
            current,
            version: update.version.clone(),
            notes: update.body.clone(),
        },
        None => UpdateCheckItem::UpToDate { current },
    };
    *locked(&updates.offered) = found;
    Ok(item)
}

/// The page hears of the download each time that this much more has arrived.
const HEARD_EVERY: u64 = 200_000;

/// Downloads `version`, the update that the last check offered, and checks that it is what
/// SpelaionAPI's key signed for that version. Nothing is installed yet.
#[command]
pub async fn download_update(
    version: String,
    app: AppHandle,
    updates: State<'_, Updates>,
) -> CmdResult<()> {
    let update = locked(&updates.offered)
        .clone()
        .filter(|update| update.version == version)
        .ok_or(CommandError::UpdateGone)?;
    // Asked again to install it: this is only to say it before the download.
    drop(updates.alone()?);
    let (mut received, mut heard) = (0, 0);
    let installer = update
        .download(
            |chunk, total| {
                received += chunk as u64;
                if received - heard < HEARD_EVERY {
                    return;
                }
                heard = received;
                // A page that misses one hears the next.
                let _ = UpdateProgress {
                    received: bytes(received),
                    total: total.map(bytes),
                }
                .emit(&app);
            },
            || {},
        )
        .await
        .map_err(|error| not_installed(&version, &error))?;
    *locked(&updates.downloaded) = Some((update, installer));
    Ok(())
}

/// Installs `version`, which was downloaded, and the app starts again as that version. When it
/// cannot, the app goes on as it was. Meanwhile its window does not close: ending halfway could
/// leave half a program.
#[command]
pub async fn install_update(
    version: String,
    app: AppHandle,
    updates: State<'_, Updates>,
    keeping: State<'_, Keeping>,
    sends: State<'_, Sends>,
    closing: State<'_, WindowClosing>,
) -> CmdResult<()> {
    let alone = updates.alone()?;
    let held = closing.hold();
    let (update, installer) = locked(&updates.downloaded)
        .take_if(|(update, _)| update.version == version)
        .ok_or(CommandError::UpdateGone)?;
    // It checks the signature once more. On Windows this ends the app, and its installer starts
    // the new version. On Linux it may ask for the password of whoever administers the computer.
    let installed = blocking(move || {
        update
            .install(&installer)
            .map_err(|error| not_installed(&version, &error))
    })
    .await;
    if installed.is_err() {
        // On Windows it hides the window before it starts the installer, which may not start.
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.show();
        }
        return installed;
    }
    // The one that starts now finds everything free.
    keeping.let_go();
    let client = sends.client().clone();
    // What is being written ends before. If this fails the app starts again all the same.
    let _ = blocking(move || {
        client.let_go_of_cookies();
        Ok(())
    })
    .await;
    drop((alone, held));
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_signature_is_a_refusal_and_a_lost_connection_is_a_failure() {
        use tauri_plugin_updater::Error as E;
        for refused in [
            E::SignedVersionMismatch {
                signed: "0.1.0".into(),
                announced: "0.2.0".into(),
            },
            E::MissingSignedVersion,
        ] {
            assert!(matches!(
                not_installed("0.2.0", &refused),
                CommandError::UpdateRefused { version, .. } if version == "0.2.0"
            ));
        }
        assert!(matches!(
            not_installed("0.2.0", &E::Network("reset".into())),
            CommandError::UpdateFailed { .. }
        ));
    }

    // The check that every update goes through before anything is installed: the plugin's
    // `Update::verify`, which its `download` and `install` call, with the updater's configuration
    // of an installer and no installer built. In place of the owners' key, the throwaway one whose
    // public half is `scripts/fixtures/update-probe.key.pub`, SpelaionSSH's too: it signed
    // `update-probe.txt` for version 0.2.0 with Tauri's CLI, as a release's installers are signed.
    // `update-probe.other-key.sig` is the same file, signed for the same version by another. Their
    // private halves were thrown away.

    const PROBE: &[u8] = include_bytes!("../../scripts/fixtures/update-probe.txt");
    const PROBE_SIGNATURE: &str = include_str!("../../scripts/fixtures/update-probe.txt.sig");
    const OTHER_KEY_SIGNATURE: &str =
        include_str!("../../scripts/fixtures/update-probe.other-key.sig");
    const PROBE_KEY: &str = include_str!("../../scripts/fixtures/update-probe.key.pub");
    const UPDATE_CONFIG: &str = include_str!("../tauri.update.conf.json");

    /// What an app of version 0.1.0 is offered by a manifest that announces `version` with
    /// `signature`.
    fn offered(version: &str, signature: &str) -> Update {
        let mut config: serde_json::Value = serde_json::from_str(UPDATE_CONFIG).unwrap();
        let mut updater = config["plugins"]["updater"].take();
        updater["pubkey"] = PROBE_KEY.trim().into();
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context
            .config_mut()
            .plugins
            .0
            .insert("updater".into(), updater);
        assert!(Updates::new(&context, None).configured());
        let app = tauri::test::mock_builder()
            .plugin(plugin())
            .build(context)
            .unwrap();
        app.updater_builder()
            .target("probe")
            .build()
            .unwrap()
            .restore_update(serde_json::json!({
                "version": version,
                "platforms": {
                    "probe": {
                        "url": "https://github.com/spelaion-dev/spelaionapi/releases/download/v0.2.0/update-probe.txt",
                        "signature": signature.trim(),
                    }
                }
            }))
            .unwrap()
            .expect("it is newer than 0.1.0")
    }

    fn is_refused(update: &Update, installer: &[u8]) -> bool {
        let Err(error) = update.verify(installer) else {
            return false;
        };
        matches!(
            not_installed(&update.version, &error),
            CommandError::UpdateRefused { version, .. } if version == update.version
        )
    }

    #[test]
    fn an_update_signed_by_the_apps_key_for_its_version_is_taken() {
        assert!(offered("0.2.0", PROBE_SIGNATURE).verify(PROBE).is_ok());
    }

    #[test]
    fn an_update_that_is_not_byte_for_byte_what_was_signed_is_refused() {
        let update = offered("0.2.0", PROBE_SIGNATURE);
        for at in [0, PROBE.len() / 2, PROBE.len() - 1] {
            let mut tampered = PROBE.to_vec();
            tampered[at] ^= 0x01;
            assert!(is_refused(&update, &tampered), "byte {at}");
        }
        assert!(is_refused(&update, &[PROBE, b"\n"].concat()));
        assert!(is_refused(&update, &PROBE[..PROBE.len() - 1]));
        assert!(is_refused(&update, b""));
    }

    #[test]
    fn an_update_signed_by_another_key_is_refused() {
        assert!(is_refused(&offered("0.2.0", OTHER_KEY_SIGNATURE), PROBE));
    }

    /// An old installer, with what was fixed since, would come back as a newer one.
    #[test]
    fn an_update_announced_as_another_version_than_it_was_signed_for_is_refused() {
        assert!(is_refused(&offered("0.3.0", PROBE_SIGNATURE), PROBE));
    }

    #[test]
    fn an_update_without_a_signature_is_refused() {
        for nothing in ["", "bm90IGEgc2lnbmF0dXJl", "not base64"] {
            assert!(is_refused(&offered("0.2.0", nothing), PROBE), "{nothing:?}");
        }
    }

    #[test]
    fn nothing_is_installed_while_another_copy_of_the_app_runs() {
        let personal = tempfile::tempdir().unwrap();
        let mut context =
            tauri::test::mock_context::<tauri::test::MockRuntime, _>(tauri::test::noop_assets());
        context
            .config_mut()
            .plugins
            .0
            .insert("updater".into(), serde_json::json!({}));
        let copy = || Updates::new(&context, Some(personal.path()));
        let (one, other) = (copy(), copy());
        assert!(matches!(one.alone(), Err(CommandError::UpdateNotAlone)));
        drop(other);
        assert!(matches!(one.alone(), Ok(Some(_))));
    }

    #[test]
    fn a_build_that_the_release_workflow_did_not_make_has_no_updater() {
        let context =
            tauri::test::mock_context::<tauri::test::MockRuntime, _>(tauri::test::noop_assets());
        let personal = tempfile::tempdir().unwrap();
        let updates = Updates::new(&context, Some(personal.path()));
        assert!(!updates.configured());
        // Nor does it write anything for updates that it does not have.
        assert_eq!(std::fs::read_dir(personal.path()).unwrap().count(), 0);
        let own: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert!(own["plugins"]["updater"].is_null());
    }
}
