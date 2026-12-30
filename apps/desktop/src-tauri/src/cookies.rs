//! The cookies of each environment, to be seen, written and deleted. The core has them, keeps the
//! ones that the person chose (ADR-018), and decides where each one goes. Its value may be a session: it is given apart, when it is asked
//! for.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::environments::Keeping;
use spelaionapi_core::send::{
    Client, CookieProblem, CookieShown, CookieWritten, Kept, KeptProblem,
};
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::blocking;
use crate::environments::{SecretProblemItem, key, opened};
use crate::error::{CmdResult, CommandError};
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
    /// In milliseconds since 1970; `null` when it lasts until the app closes, or until
    /// nobody uses it where they are kept.
    #[specta(type = Option<Number>)]
    pub expires: Option<i64>,
}

impl From<CookieShown> for CookieItem {
    fn from(cookie: CookieShown) -> Self {
        Self {
            id: cookie.id,
            name: cookie.name,
            domain: cookie.domain,
            and_below: cookie.and_below,
            path: cookie.path,
            secure: cookie.secure,
            http_only: cookie.http_only,
            expires: cookie.expires.map(millis),
        }
    }
}

fn millis(end: SystemTime) -> i64 {
    let since = end.duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

/// A cookie as the person writes it. It has no `Debug`: its value may be a session.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CookieWrittenItem {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub and_below: bool,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    /// In milliseconds since 1970; `null` when it lasts until the app closes, or until
    /// nobody uses it where they are kept.
    #[specta(type = Option<Number>)]
    pub expires: Option<i64>,
}

impl From<CookieWritten> for CookieWrittenItem {
    fn from(cookie: CookieWritten) -> Self {
        Self {
            name: cookie.name,
            value: cookie.value,
            domain: cookie.domain,
            and_below: cookie.and_below,
            path: cookie.path,
            secure: cookie.secure,
            http_only: cookie.http_only,
            expires: cookie.expires.map(millis),
        }
    }
}

impl From<CookieWrittenItem> for CookieWritten {
    fn from(cookie: CookieWrittenItem) -> Self {
        // One from before 1970 is as over as that.
        let since = |end: i64| Duration::from_millis(u64::try_from(end).unwrap_or(0));
        Self {
            name: cookie.name,
            value: cookie.value,
            domain: cookie.domain,
            and_below: cookie.and_below,
            path: cookie.path,
            secure: cookie.secure,
            http_only: cookie.http_only,
            expires: cookie
                .expires
                .and_then(|end| UNIX_EPOCH.checked_add(since(end))),
        }
    }
}

/// Why a cookie is not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CookieProblemItem {
    NotSetCookie,
    NotName,
    NotValue,
    TooLong,
    NotDomain,
    OfOthers,
    NotPath,
    SecurePrefix,
    HostPrefix,
    Over,
    Repeated,
    Gone,
}

impl From<CookieProblem> for CookieProblemItem {
    fn from(problem: CookieProblem) -> Self {
        match problem {
            CookieProblem::NotSetCookie => Self::NotSetCookie,
            CookieProblem::NotName => Self::NotName,
            CookieProblem::NotValue => Self::NotValue,
            CookieProblem::TooLong => Self::TooLong,
            CookieProblem::NotDomain => Self::NotDomain,
            CookieProblem::OfOthers => Self::OfOthers,
            CookieProblem::NotPath => Self::NotPath,
            CookieProblem::SecurePrefix => Self::SecurePrefix,
            CookieProblem::HostPrefix => Self::HostPrefix,
            CookieProblem::Over => Self::Over,
            CookieProblem::Repeated => Self::Repeated,
            CookieProblem::Gone => Self::Gone,
        }
    }
}

impl From<CookieProblem> for CommandError {
    fn from(problem: CookieProblem) -> Self {
        Self::Cookie {
            problem: problem.into(),
        }
    }
}

/// Why the cookies of an environment are not kept, or the ones that were are not there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum KeptProblemItem {
    NoPlace,
    /// Another window of the app has them.
    InUse,
    Keychain {
        problem: SecretProblemItem,
    },
    /// Its key is gone, or it is not the file that was written.
    NotOpened,
    NotRead {
        detail: String,
    },
    NotWritten {
        detail: String,
    },
    NotDeleted {
        detail: String,
    },
}

impl From<KeptProblem> for KeptProblemItem {
    fn from(problem: KeptProblem) -> Self {
        match problem {
            KeptProblem::NoPlace => Self::NoPlace,
            KeptProblem::InUse => Self::InUse,
            KeptProblem::Keychain(error) => Self::Keychain {
                problem: error.into(),
            },
            KeptProblem::NotOpened => Self::NotOpened,
            KeptProblem::NotRead(detail) => Self::NotRead { detail },
            KeptProblem::NotWritten(detail) => Self::NotWritten { detail },
            KeptProblem::NotDeleted(detail) => Self::NotDeleted { detail },
        }
    }
}

impl From<KeptProblem> for CommandError {
    fn from(problem: KeptProblem) -> Self {
        Self::CookiesNotKept {
            problem: problem.into(),
        }
    }
}

/// Whether the cookies of an environment are kept after closing the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct KeptItem {
    pub on: bool,
    pub problem: Option<KeptProblemItem>,
}

impl From<Kept> for KeptItem {
    fn from(kept: Kept) -> Self {
        Self {
            on: kept.on,
            problem: kept.problem.map(KeptProblemItem::from),
        }
    }
}

/// What comes of asking for them to be kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum KeepingItem {
    Kept,
    /// Nothing is kept: its environment asks before.
    Asks,
}

impl From<Keeping> for KeepingItem {
    fn from(keeping: Keeping) -> Self {
        match keeping {
            Keeping::Kept => Self::Kept,
            Keeping::Asks => Self::Asks,
        }
    }
}

/// The cookies of an environment; with `null`, the ones of what is sent in none.
#[command]
pub async fn list_cookies(
    environment: Option<String>,
    sends: State<'_, Sends>,
) -> CmdResult<Vec<CookieItem>> {
    let client = sends.client().clone();
    blocking(move || {
        let all = client.cookies(key(environment.as_deref())?);
        Ok(all.into_iter().map(CookieItem::from).collect())
    })
    .await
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

/// What a pasted `Set-Cookie` says. Nothing is kept: it is looked at first.
#[command]
pub async fn read_set_cookie(text: String) -> CmdResult<CookieWrittenItem> {
    Ok(CookieWritten::pasted(&text, SystemTime::now())?.into())
}

/// Keeps a new one, or changes the one of that number.
#[command]
pub async fn write_cookie(
    environment: Option<String>,
    id: Option<u32>,
    cookie: CookieWrittenItem,
    sends: State<'_, Sends>,
) -> CmdResult<()> {
    let client = sends.client().clone();
    blocking(move || {
        let key = key(environment.as_deref())?;
        Ok(client.write_cookie(key, id, cookie.into())?)
    })
    .await
}

#[command]
pub async fn delete_cookie(
    environment: Option<String>,
    id: u32,
    sends: State<'_, Sends>,
) -> CmdResult<()> {
    let client = sends.client().clone();
    blocking(move || {
        client.delete_cookie(key(environment.as_deref())?, id);
        Ok(())
    })
    .await
}

/// Deletes the ones of that environment, and no other's.
#[command]
pub async fn clear_cookies(environment: Option<String>, sends: State<'_, Sends>) -> CmdResult<()> {
    let client = sends.client().clone();
    blocking(move || {
        client.clear_cookies(key(environment.as_deref())?);
        Ok(())
    })
    .await
}

/// Whether the ones of an environment are kept, and what is wrong with it. They are read now, if
/// nobody had.
#[command]
pub async fn cookies_kept(environment: String, sends: State<'_, Sends>) -> CmdResult<KeptItem> {
    let client = sends.client().clone();
    blocking(move || Ok(client.cookies_kept(&key(Some(&environment))?).into())).await
}

/// Keeps them from now on. A guarded environment asks first: `said_yes` is what the person answered.
#[command]
pub async fn keep_cookies(
    environment: String,
    said_yes: bool,
    sends: State<'_, Sends>,
) -> CmdResult<KeepingItem> {
    let client = sends.client().clone();
    blocking(move || match opened(Some(&environment))? {
        Some(own) => Ok(own.keep_cookies(&client, said_yes)?.into()),
        None => Err(CommandError::NoEnvironment { id: environment }),
    })
    .await
}

/// Deletes what was kept of the cookies of an environment, or says that they are still kept.
pub fn keep_no_more(client: &Client, environment: &str) -> CmdResult<()> {
    let done = client.keep_cookies_no_more(environment);
    done.map_err(|problem| CommandError::CookiesStillKept {
        problem: problem.into(),
    })
}

/// Deletes what was kept of them. The ones that there are go on until the app closes.
#[command]
pub async fn keep_cookies_no_more(environment: String, sends: State<'_, Sends>) -> CmdResult<()> {
    let client = sends.client().clone();
    blocking(move || {
        // It may not load, and this is done all the same.
        if let Some(key) = key(Some(&environment))? {
            keep_no_more(&client, &key)?;
        }
        Ok(())
    })
    .await
}
