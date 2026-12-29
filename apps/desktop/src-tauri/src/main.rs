// No extra console window on Windows in release builds. DO NOT REMOVE.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

use spelaionapi_core::drawer;

fn main() -> ExitCode {
    // The app calls itself to draw what a server sent: then this is not an app.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|first| first == drawer::ARGUMENT)
    {
        return drawer::serve();
    }
    spelaionapi_desktop_lib::run();
    ExitCode::SUCCESS
}
