//! A server's page of HTML, drawn in a window of its own. A page can be written to take for ever
//! to draw, and a frame inside the app's page can be drawn by the same process as the app: then
//! the app would not answer until the end. Another window has another process. One that is not
//! drawn in `LONGEST` is closed.
//!
//! It is hostile, though the core has already taken out of it all that is not how it looks
//! (`spelaionapi_core::drawer`): its window runs no script, loads nothing, goes nowhere, and no
//! command of the app answers it (`is_from_the_app`).

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tauri::http::{Response, header};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{Manager, Runtime, Webview, WebviewUrl, WebviewWindowBuilder};

use crate::window::MAIN;

/// What the window asks its page by, and where that is.
pub const SCHEME: &str = "page";
const ADDRESS: &str = "page://localhost/";
/// What `ADDRESS` is for the window itself: WebView2 only knows the web's own schemes.
const SEEN_ADDRESS: &str = if cfg!(windows) {
    "http://page.localhost/"
} else {
    ADDRESS
};

/// Said again by the window that draws it: no script, nothing from outside, nowhere to go.
const POLICY: &str = "sandbox; default-src 'none'; img-src data:; style-src 'unsafe-inline'; \
     form-action 'none'; base-uri 'none'; frame-ancestors 'none'";

/// How long a page is waited for: as what the core draws.
const LONGEST: Duration = Duration::from_secs(10);

const WIDTH: f64 = 1000.0;
const HEIGHT: f64 = 760.0;

#[derive(Debug)]
struct Page {
    /// The label of its window.
    window: String,
    html: String,
    /// Told when it is drawn. It goes with the page, and who waits for it knows.
    drawn: Sender<()>,
}

/// A page that has been opened.
struct New {
    /// The label of its window.
    window: String,
    drawn: Receiver<()>,
    /// The label of the window of the page before, to be closed.
    before: Option<String>,
}

/// The page that is open: one at the most.
#[derive(Debug, Default)]
pub struct OpenPage(Mutex<Opened>);

#[derive(Debug, Default)]
struct Opened {
    /// How many have been. A label is never used again: its window may still be closing.
    amount: u32,
    page: Option<Page>,
}

impl OpenPage {
    fn now(&self) -> MutexGuard<'_, Opened> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the place of the page before.
    fn open(&self, html: String) -> New {
        let (tell, drawn) = channel();
        let mut opened = self.now();
        opened.amount += 1;
        let window = format!("page-{}", opened.amount);
        let page = Page {
            window: window.clone(),
            html,
            drawn: tell,
        };
        let before = opened.page.replace(page).map(|page| page.window);
        New {
            window,
            drawn,
            before,
        }
    }

    fn drawn(&self, window: &str) {
        let opened = self.now();
        if let Some(page) = opened.page.as_ref().filter(|page| page.window == window) {
            // Nobody waits for a page that is drawn again.
            let _ = page.drawn.send(());
        }
    }

    fn html_of(&self, window: &str) -> Option<String> {
        let opened = self.now();
        let page = opened.page.as_ref().filter(|page| page.window == window)?;
        Some(page.html.clone())
    }

    /// Whether the page of `window` is the one that is open.
    fn is_open(&self, window: &str) -> bool {
        self.now()
            .page
            .as_ref()
            .is_some_and(|page| page.window == window)
    }

    /// Shows `html` in the window that `make` makes, and says `false` if it took too long. A
    /// window is closed with `close`, which does nothing while it is still being made.
    fn show(
        &self,
        html: String,
        make: impl FnOnce(&str) -> tauri::Result<()>,
        close: impl Fn(&str),
    ) -> tauri::Result<bool> {
        let new = self.open(html);
        if let Some(before) = new.before {
            close(&before);
        }
        if let Err(error) = make(&new.window) {
            self.closed(&new.window);
            return Err(error);
        }
        // Another page took its place while it was made, when there was no window to close.
        if !self.is_open(&new.window) {
            close(&new.window);
        }
        match new.drawn.recv_timeout(LONGEST) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => Ok(true),
            Err(RecvTimeoutError::Timeout) => {
                close(&new.window);
                Ok(false)
            }
        }
    }

    /// The window `window` is no more.
    pub fn closed(&self, window: &str) {
        let mut opened = self.now();
        opened.page.take_if(|page| page.window == window);
    }
}

/// What the window `window` gets, whatever it asks for: its page, and never another one's.
pub fn answer<R: Runtime>(app: &tauri::AppHandle<R>, window: &str) -> Response<Vec<u8>> {
    let html = app.state::<OpenPage>().html_of(window).unwrap_or_default();
    let mut response = Response::new(html.into_bytes());
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "no-store"),
    ] {
        headers.insert(name, header::HeaderValue::from_static(value));
    }
    response
}

/// Whether a command is called by the app's own page. Tauri answers any window that shows
/// something of the app's, and a server's page is shown by the app.
pub fn is_from_the_app<R: Runtime>(webview: &Webview<R>) -> bool {
    webview.label() == MAIN
}

/// Ends what draws the window `label`. WebKitGTK leaves it running when its window is closed, with
/// more memory each second. WebView2 ends it. macOS ends it only with the app: until then it has
/// no window and holds nothing, but it goes on.
pub fn end(app: &tauri::AppHandle, label: &str) {
    #[cfg(target_os = "linux")]
    if let Some(window) = app.get_webview_window(label) {
        use webkit2gtk::WebViewExt;
        let _ = window.with_webview(|webview| webview.inner().terminate_web_process());
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (app, label);
}

/// Closes the window `label`, whatever its page is doing.
pub fn close(app: &tauri::AppHandle, label: &str) {
    end(app, label);
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.destroy();
    }
}

/// Opens `html`, which the core has cleaned, in a window with this title. The one of the page
/// before is closed. It waits until the page is drawn, or closed, and says `false` if it had to
/// be closed because it took too long.
pub fn open(app: &tauri::AppHandle, html: String, title: &str) -> tauri::Result<bool> {
    app.state::<OpenPage>().show(
        html,
        |window| build(app, window, title),
        |window| close(app, window),
    )
}

fn build(app: &tauri::AppHandle, label: &str, title: &str) -> tauri::Result<()> {
    // What the app's window is made with: on Windows, two with other switches cannot share a
    // WebView2.
    let main = app
        .config()
        .app
        .windows
        .iter()
        .find(|one| one.label == MAIN);
    let mut config = main.cloned().unwrap_or_default();
    config.label = label.to_owned();
    config.title = title.to_owned();
    config.url = WebviewUrl::CustomProtocol(ADDRESS.parse().map_err(tauri::Error::InvalidUrl)?);
    config.width = WIDTH;
    config.height = HEIGHT;
    config.min_width = None;
    config.min_height = None;
    WebviewWindowBuilder::from_config(app, &config)?
        // The system's own bar: a page cannot draw it, and it closes one that does not answer.
        .decorations(true)
        .disable_javascript()
        .on_navigation(|to| to.as_str() == SEEN_ADDRESS)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .on_page_load(|window, load| match load.event() {
            PageLoadEvent::Started => {}
            PageLoadEvent::Finished => window.state::<OpenPage>().drawn(window.label()),
        })
        .build()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    use super::*;

    /// The windows that there are.
    type Windows = RefCell<BTreeSet<String>>;

    #[test]
    fn a_window_gets_its_own_page_and_no_other() {
        let open = OpenPage::default();
        let New {
            window: first,
            before,
            ..
        } = open.open("one".to_owned());
        assert_eq!(before, None);
        assert_eq!(open.html_of(&first).as_deref(), Some("one"));
        assert_eq!(open.html_of(MAIN), None);

        let New {
            window: second,
            before,
            ..
        } = open.open("two".to_owned());
        assert_eq!(before.as_ref(), Some(&first));
        assert_ne!(first, second);
        assert_eq!(open.html_of(&first), None);
        assert!(!open.is_open(&first));
        assert!(open.is_open(&second));

        // The first one ends of closing once the second is open.
        open.closed(&first);
        assert_eq!(open.html_of(&second).as_deref(), Some("two"));
        open.closed(&second);
        assert_eq!(open.html_of(&second), None);
        assert!(!open.is_open(&second));
    }

    /// Shows a page in a window that is there from the end of `meanwhile`, as a real one is.
    fn show_meanwhile(open: &OpenPage, windows: &Windows, meanwhile: impl FnOnce()) {
        let make = |window: &str| {
            meanwhile();
            windows.borrow_mut().insert(window.to_owned());
            open.drawn(window);
            Ok(())
        };
        let close = |window: &str| {
            windows.borrow_mut().remove(window);
        };
        assert!(open.show(String::new(), make, close).unwrap());
    }

    #[test]
    fn a_window_whose_page_is_replaced_while_it_is_made_does_not_stay() {
        let (open, windows) = (OpenPage::default(), Windows::default());
        show_meanwhile(&open, &windows, || show_meanwhile(&open, &windows, || {}));
        assert_eq!(windows.into_inner(), BTreeSet::from(["page-2".to_owned()]));
    }

    #[test]
    fn who_waits_for_a_page_knows_that_it_is_drawn_or_closed() {
        let open = OpenPage::default();
        let first = open.open("one".to_owned());
        open.drawn("page-7");
        assert!(first.drawn.try_recv().is_err());
        open.drawn(&first.window);
        assert_eq!(first.drawn.try_recv(), Ok(()));

        let second = open.open("two".to_owned());
        open.drawn(&first.window);
        open.closed(&second.window);
        let told = second.drawn.recv_timeout(LONGEST);
        assert_eq!(told, Err(RecvTimeoutError::Disconnected));
    }

    #[test]
    fn no_window_but_the_apps_is_answered() {
        let app = tauri::test::mock_app();
        for (label, answered) in [(MAIN, true), ("page-1", false)] {
            let window = WebviewWindowBuilder::new(&app, label, WebviewUrl::default());
            let window = window.build().unwrap();
            assert_eq!(is_from_the_app(window.as_ref()), answered, "{label}");
        }
    }
}
