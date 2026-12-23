//! The cookies of each environment, to be seen and deleted. The core has them, only in memory, and
//! decides where each one goes. Its value may be a session: it is given apart, when it is asked
//! for.

use std::time::UNIX_EPOCH;

use serde::Serialize;
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::send::CookieShown;
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::environments::key;
use crate::error::CmdResult;
use crate::sends::Sends;

/// A cookie, without its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CookieItem {
    pub id: u32,
    pub name: String,
    pub domain: String,
    /// Whether the hosts below `domain` have it too.
    pub and_below: bool,
    pub path: String,
    /// Whether it goes only by HTTPS, or to this machine.
    pub secure: bool,
    pub http_only: bool,
    /// In milliseconds since 1970; `null` when it lasts until the app closes.
    #[specta(type = Option<Number>)]
    pub expires: Option<i64>,
}

impl From<CookieShown> for CookieItem {
    fn from(cookie: CookieShown) -> Self {
        let since = |end: std::time::SystemTime| end.duration_since(UNIX_EPOCH).unwrap_or_default();
        Self {
            id: cookie.id,
            name: cookie.name,
            domain: cookie.domain,
            and_below: cookie.and_below,
            path: cookie.path,
            secure: cookie.secure,
            http_only: cookie.http_only,
            expires: cookie
                .expires
                .map(|end| i64::try_from(since(end).as_millis()).unwrap_or(i64::MAX)),
        }
    }
}

/// The cookies of an environment; with `null`, the ones of what is sent in none.
#[command]
pub async fn list_cookies(
    environment: Option<String>,
    sends: State<'_, Sends>,
) -> CmdResult<Vec<CookieItem>> {
    let all = sends.client().cookies(key(environment.as_deref())?);
    Ok(all.into_iter().map(CookieItem::from).collect())
}

/// What one of them is worth; `null` when it is not there any more.
#[command]
pub async fn read_cookie(
    environment: Option<String>,
    id: u32,
    sends: State<'_, Sends>,
) -> CmdResult<Option<String>> {
    let key = key(environment.as_deref())?;
    Ok(sends.client().cookie_value(key, id))
}

#[command]
pub async fn delete_cookie(
    environment: Option<String>,
    id: u32,
    sends: State<'_, Sends>,
) -> CmdResult<()> {
    let key = key(environment.as_deref())?;
    sends.client().delete_cookie(key, id);
    Ok(())
}

/// Deletes the ones of that environment, and no other's.
#[command]
pub async fn clear_cookies(environment: Option<String>, sends: State<'_, Sends>) -> CmdResult<()> {
    let key = key(environment.as_deref())?;
    sends.client().clear_cookies(key);
    Ok(())
}
