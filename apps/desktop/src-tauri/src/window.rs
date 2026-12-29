//! The app's window: built from `tauri.conf.json`, titled and made full screen by its page, and
//! closed only once its page has had the chance to ask about what is not saved.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_desktop_macros::command;
use tauri::{Manager, WebviewWindow};
use tauri_specta::Event;

use crate::error::{CmdResult, CommandError};
use crate::page_window::{self, OpenPage};

/// The label of the app's own window.
pub(crate) const MAIN: &str = "main";

/// How long the page has to say that it heard the window's close. A page that is alive says so
/// at once, unless it is busy; one that failed never does, and must not hold its window open.
const PAGE_ANSWERS_IN: Duration = Duration::from_secs(5);

/// What closing the window takes. Its transitions are its methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Closing {
    /// The page has not started, or has failed: the window closes at once.
    #[default]
    AtOnce,
    /// The page asks about what is not saved, and closes the window itself.
    ByPage,
    /// The page was told at that moment that the person closes the window, and has not said that
    /// it heard.
    Told(Instant),
}

/// What to do when the person closes the window.
#[derive(Debug, PartialEq, Eq)]
enum Close {
    Now,
    /// Tell the page, and close the window if it does not answer.
    TellPage,
    /// The page was told and its time runs.
    Wait,
}

impl Closing {
    fn asked(&mut self, now: Instant) -> Close {
        match self {
            Self::AtOnce => Close::Now,
            Self::ByPage => {
                *self = Self::Told(now);
                Close::TellPage
            }
            Self::Told(_) => Close::Wait,
        }
    }

    fn heard(&mut self) {
        match self {
            Self::Told(_) => *self = Self::ByPage,
            Self::AtOnce | Self::ByPage => {}
        }
    }

    /// Whether the page told at `told` still has not answered.
    fn unanswered(self, told: Instant) -> bool {
        match self {
            Self::Told(at) => at == told,
            Self::AtOnce | Self::ByPage => false,
        }
    }
}

#[derive(Default)]
pub struct WindowClosing {
    closing: Mutex<Closing>,
    /// Something is being done that must not be cut in the middle.
    held: AtomicBool,
}

impl WindowClosing {
    fn now(&self) -> MutexGuard<'_, Closing> {
        self.closing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The window does not close until what this gives goes.
    pub(crate) fn hold(&self) -> HeldOpen<'_> {
        self.held.store(true, Ordering::Relaxed);
        HeldOpen(self)
    }

    fn is_held(&self) -> bool {
        self.held.load(Ordering::Relaxed)
    }
}

pub(crate) struct HeldOpen<'a>(&'a WindowClosing);

impl Drop for HeldOpen<'_> {
    fn drop(&mut self) {
        self.0.held.store(false, Ordering::Relaxed);
    }
}

/// The person asked to close the window: its page says that it heard (`close_request_heard`),
/// asks about what is not saved, then calls `close_window`; or keeps it open.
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
        .find(|window| window.label == MAIN)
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

/// What the app does when a window is asked to close, and once it has. The one of a server's page
/// closes at once, and with the app's own.
pub(crate) fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    if let tauri::WindowEvent::Destroyed = event {
        window.state::<OpenPage>().closed(window.label());
        if window.label() == MAIN {
            for other in window.app_handle().webview_windows().keys() {
                page_window::close(window.app_handle(), other);
            }
        }
        return;
    }
    let tauri::WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if window.label() != MAIN {
        page_window::end(window.app_handle(), window.label());
        return;
    }
    if window.state::<WindowClosing>().is_held() {
        api.prevent_close();
        return;
    }
    let told = Instant::now();
    let close = window.state::<WindowClosing>().now().asked(told);
    match close {
        Close::Now => {}
        Close::Wait => api.prevent_close(),
        Close::TellPage => {
            api.prevent_close();
            let _ = WindowCloseRequested.emit(window.app_handle());
            let window = window.clone();
            std::thread::spawn(move || {
                std::thread::sleep(PAGE_ANSWERS_IN);
                let unanswered = window.state::<WindowClosing>().now().unanswered(told);
                if unanswered {
                    let _ = window.destroy();
                }
            });
        }
    }
}

pub(crate) fn refused(error: tauri::Error) -> CommandError {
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

/// Whether the page closes the window itself from now on: asked to close, the window tells it
/// (`WindowCloseRequested`) and waits. A page that failed says `false`: it has nothing to ask.
#[command]
pub async fn page_closes_window(
    closes: bool,
    closing: tauri::State<'_, WindowClosing>,
) -> CmdResult<()> {
    *closing.now() = if closes {
        Closing::ByPage
    } else {
        Closing::AtOnce
    };
    Ok(())
}

/// The page heard that the person closes the window: from here on it is the page's.
#[command]
pub async fn close_request_heard(closing: tauri::State<'_, WindowClosing>) -> CmdResult<()> {
    closing.now().heard();
    Ok(())
}

/// Closes the window: its page has asked what it had to. One that is held open stays.
#[command]
pub async fn close_window(
    window: WebviewWindow,
    closing: tauri::State<'_, WindowClosing>,
) -> CmdResult<()> {
    if closing.is_held() {
        return Ok(());
    }
    window.destroy().map_err(refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_held_open_only_while_something_must_end() {
        let closing = WindowClosing::default();
        assert!(!closing.is_held());
        let held = closing.hold();
        assert!(closing.is_held());
        drop(held);
        assert!(!closing.is_held());
    }

    #[test]
    fn a_window_whose_page_never_started_closes_at_once() {
        let mut closing = Closing::default();
        assert_eq!(closing.asked(Instant::now()), Close::Now);
    }

    #[test]
    fn a_page_that_answers_keeps_its_window_open() {
        let mut closing = Closing::ByPage;
        let told = Instant::now();
        assert_eq!(closing.asked(told), Close::TellPage);
        closing.heard();
        assert!(!closing.unanswered(told));
    }

    #[test]
    fn a_page_that_does_not_answer_does_not_hold_its_window() {
        let mut closing = Closing::ByPage;
        let told = Instant::now();
        assert_eq!(closing.asked(told), Close::TellPage);
        // Closing it again meanwhile does not give the page more time.
        assert_eq!(closing.asked(told + PAGE_ANSWERS_IN / 2), Close::Wait);
        assert!(closing.unanswered(told));
    }

    #[test]
    fn the_time_of_an_answered_close_does_not_end_a_later_one() {
        let mut closing = Closing::ByPage;
        let first = Instant::now();
        closing.asked(first);
        closing.heard();
        closing.asked(first + Duration::from_secs(4));
        assert!(!closing.unanswered(first));
    }
}
