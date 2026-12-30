//! A command that panics answers the page with an error, as in SpelaionDB and SpelaionSSH: a panic is a bug, and
//! the window that waited is told the command failed and can call it again. Async commands go
//! through [`guard`] (`#[command]`, `spelaionapi-desktop-macros`); sync ones run inside the
//! invoke handler, which catches them with [`catch_sync`].

use std::future::Future;
use std::panic::AssertUnwindSafe;

use futures_util::FutureExt;

use crate::error::{CmdResult, CommandError};

/// The error a command answers when it panicked.
fn internal_error(command: &str) -> CommandError {
    CommandError::Internal {
        command: command.to_string(),
    }
}

/// Runs an async command's body: a panic becomes its error.
pub(crate) async fn guard<T>(
    command: &'static str,
    body: impl Future<Output = CmdResult<T>>,
) -> CmdResult<T> {
    AssertUnwindSafe(body)
        .catch_unwind()
        .await
        .unwrap_or_else(|_| Err(internal_error(command)))
}

/// Runs the invoke handler for one call: a sync command that panics is answered with an error
/// (`reject`) instead of unwinding into the webview, which would end the app.
pub(crate) fn catch_sync<R: tauri::Runtime>(
    invoke: tauri::ipc::Invoke<R>,
    handle: impl FnOnce(tauri::ipc::Invoke<R>) -> bool,
) -> bool {
    let resolver = invoke.resolver.clone();
    let command = invoke.message.command().to_string();
    match std::panic::catch_unwind(AssertUnwindSafe(|| handle(invoke))) {
        Ok(handled) => handled,
        Err(_) => {
            // Answering cannot itself be allowed to unwind into the webview.
            let _ = std::panic::catch_unwind(AssertUnwindSafe(|| {
                resolver.reject(internal_error(&command))
            }));
            true
        }
    }
}

/// Commands that panic, through Tauri's own invoke path (its mock runtime). Without the guard an
/// async command that panicked never answered (the page's promise waited for ever) and a sync
/// one unwound into the webview's callback, which ends the app. These tests run on Linux only:
/// on Windows a Tauri test executable does not start (`Cargo.toml`).
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use spelaionapi_desktop_macros::command;
    use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
    use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context};
    use tauri::webview::InvokeRequest;

    use crate::error::CmdResult;

    #[command]
    async fn async_panics() -> CmdResult<u32> {
        if std::hint::black_box(true) {
            panic!("an async command panicked");
        }
        Ok(1)
    }

    #[command]
    fn sync_panics() -> CmdResult<u32> {
        if std::hint::black_box(true) {
            panic!("a sync command panicked");
        }
        Ok(2)
    }

    #[command]
    async fn answers() -> CmdResult<u32> {
        Ok(7)
    }

    fn webview() -> tauri::WebviewWindow<MockRuntime> {
        let app = mock_builder()
            .invoke_handler(|invoke| {
                super::catch_sync(
                    invoke,
                    tauri::generate_handler![async_panics, sync_panics, answers],
                )
            })
            .build(mock_context(tauri::test::noop_assets()))
            .expect("the mock app");
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("the mock window");
        // The app must outlive its window for the test.
        std::mem::forget(app);
        webview
    }

    /// Where the app's page is. A call from any other address is a remote one, which is refused.
    const PAGE: &str = if cfg!(windows) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };

    /// Invokes `command` and waits for its answer, at most 10 seconds.
    fn invoke(
        webview: &tauri::WebviewWindow<MockRuntime>,
        command: &str,
    ) -> Result<InvokeResponseBody, serde_json::Value> {
        let webview = webview.clone();
        let request = InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: PAGE.parse().expect("a URL"),
            body: InvokeBody::default(),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(get_ipc_response(&webview, request));
        });
        rx.recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| panic!("{command} never answered"))
    }

    /// The error is the typed internal error the page tells apart, naming the command and
    /// nothing of the panic's message.
    fn assert_internal_error(answer: Result<InvokeResponseBody, serde_json::Value>, command: &str) {
        let error = answer.expect_err("a panic is an error");
        assert_eq!(
            error,
            serde_json::json!({ "kind": "internal", "command": command })
        );
    }

    #[test]
    fn commands_that_panic_answer_with_an_error_and_the_app_keeps_working() {
        let webview = webview();
        assert_internal_error(invoke(&webview, "async_panics"), "async_panics");
        assert_internal_error(invoke(&webview, "sync_panics"), "sync_panics");
        // The app goes on answering, the commands that panicked included.
        assert_internal_error(invoke(&webview, "async_panics"), "async_panics");
        match invoke(&webview, "answers") {
            Ok(InvokeResponseBody::Json(json)) => assert_eq!(json, "7"),
            other => panic!("{other:?}"),
        }
    }

    /// A command whose body keeps a lot across an await.
    #[command]
    async fn big_body() -> CmdResult<u8> {
        let held = std::hint::black_box([7u8; 256 * 1024]);
        std::future::ready(()).await;
        Ok(held[held.len() - 1])
    }

    /// Tauri builds a command's future on the main thread, whose stack is 1 MB on Windows, and
    /// moves it before spawning it: `#[command]` keeps the body on the heap, so that future
    /// stays small however big the body is.
    #[test]
    fn a_commands_future_stays_small_however_big_its_body() {
        let future = big_body();
        assert!(
            std::mem::size_of_val(&future) < 1024,
            "{} bytes",
            std::mem::size_of_val(&future)
        );
    }
}
