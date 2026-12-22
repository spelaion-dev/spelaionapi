//! The app's window: built from `tauri.conf.json`, titled and made full screen by its page, and
//! closed only once its page has had the chance to ask about what is not saved.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_desktop_macros::command;
use tauri::{Manager, WebviewWindow};
use tauri_specta::Event;

use crate::error::{CmdResult, CommandError};

/// Whether the page closes the window itself (`page_closes_window`). Until it says so the
/// window closes at once: a page that never started never holds its window open.
#[derive(Default)]
pub struct ClosedByPage(AtomicBool);

/// The person asked to close the window: its page asks about what is not saved, then calls
/// `close_window`; or keeps it open.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct WindowCloseRequested;

/// The window, built from its description in `tauri.conf.json` (`"create": false` there), at
/// the settings' interface size. The page draws its own title bar: on Windows and Linux the
/// window has no system decorations, and on macOS the system's title bar is laid over the page,
/// its traffic lights kept and its title hidden.
pub(crate) fn build(app: &tauri::AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .ok_or("tauri.conf.json has no \"main\" window")?
        .clone();
    let builder = tauri::WebviewWindowBuilder::from_config(app, &config)?;
    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.decorations(false);
    let window = builder.build()?;
    let size = crate::settings::current().appearance.interface_size;
    let _ = window.set_zoom(crate::settings::interface_scale(size));
    Ok(())
}

/// What the app does when the window is asked to close.
pub(crate) fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    if let tauri::WindowEvent::CloseRequested { api, .. } = event
        && window.state::<ClosedByPage>().0.load(Ordering::Relaxed)
    {
        api.prevent_close();
        let _ = WindowCloseRequested.emit(window.app_handle());
    }
}

fn refused(error: tauri::Error) -> CommandError {
    CommandError::Window {
        detail: error.to_string(),
    }
}

/// The window's title, as the system's task switcher shows it.
#[command]
pub async fn set_window_title(title: String, window: WebviewWindow) -> CmdResult<()> {
    window.set_title(&title).map_err(refused)
}

#[command]
pub async fn toggle_full_screen(window: WebviewWindow) -> CmdResult<()> {
    let full = window.is_fullscreen().map_err(refused)?;
    window.set_fullscreen(!full).map_err(refused)
}

/// The page closes the window itself from now on: asked to close, the window waits for it
/// (`WindowCloseRequested`, then `close_window`).
#[command]
pub async fn page_closes_window(closed_by_page: tauri::State<'_, ClosedByPage>) -> CmdResult<()> {
    closed_by_page.0.store(true, Ordering::Relaxed);
    Ok(())
}

/// Closes the window: its page has asked what it had to.
#[command]
pub async fn close_window(window: WebviewWindow) -> CmdResult<()> {
    window.destroy().map_err(refused)
}
