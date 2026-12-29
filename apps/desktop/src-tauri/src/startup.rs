//! When the window could be used, for what the app promises to take (docs/performance.md). The
//! page calls `page_ready` once it has drawn for the first time; with `SPELAION_REPORT_STARTUP`
//! set, the app writes one line to its standard error, which `scripts/budgets.mjs` times from
//! the moment it started the app. Without the variable it does nothing: what is measured is what
//! is installed.

use spelaionapi_desktop_macros::command;

use crate::error::CmdResult;

/// The line `scripts/budgets.mjs` waits for.
const READY_LINE: &str = "spelaionapi: the window can be used";

/// The page has drawn for the first time.
#[command]
pub async fn page_ready() -> CmdResult<()> {
    if std::env::var_os("SPELAION_REPORT_STARTUP").is_some() {
        eprintln!("{READY_LINE}");
    }
    Ok(())
}
