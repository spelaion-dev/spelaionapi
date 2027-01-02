//! The history of what was sent, which the core keeps without its secrets: its list, and one of
//! them opened again in a tab. Opening one sends nothing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::history::{
    Beside, BodyKept, History, HistoryError, Listed, OldSends, Outcome, Past, Sought, Trace,
};
use spelaionapi_core::send::SendState;
use spelaionapi_core::{KeepFor, personal_folder};
use spelaionapi_desktop_macros::command;
use tauri::{AppHandle, Manager, State};
use tauri_specta::Event;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::requests::{AuthItem, BodyItem, RowItem, TimesItem};
use crate::sends::{SendStateItem, Sends};
use crate::settings;

/// How many the page has at a time.
const PAGE: usize = 100;

/// The history, from the first time that something of it is asked for.
#[derive(Clone, Default)]
pub struct Histories {
    open: Arc<Mutex<Option<Arc<History>>>>,
    /// Why what is too old is still there.
    old_not_deleted: Arc<Mutex<Option<HistoryProblemItem>>>,
}

impl Histories {
    /// Waits for the disk.
    fn get(&self) -> CmdResult<Arc<History>> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(history) = open.as_ref() {
            return Ok(history.clone());
        }
        let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
        let history = Arc::new(History::open(&personal)?);
        *open = Some(history.clone());
        Ok(history)
    }

    /// Does `work` where waiting for the disk holds nothing else.
    async fn on<T: Send + 'static>(
        &self,
        work: impl FnOnce(&History) -> Result<T, HistoryError> + Send + 'static,
    ) -> CmdResult<T> {
        let histories = self.clone();
        blocking(move || Ok(work(&*histories.get()?)?)).await
    }

    fn old_not_deleted(&self) -> MutexGuard<'_, Option<HistoryProblemItem>> {
        let problem = self.old_not_deleted.lock();
        problem.unwrap_or_else(PoisonError::into_inner)
    }

    /// Deletes what is too old, in parts: meanwhile the rest can be read and kept.
    async fn delete_old(&self, app: &AppHandle) {
        let chosen = keep_for();
        if chosen.time().is_none() {
            // Of what is kept always, nothing is too old.
            *self.old_not_deleted() = None;
            return;
        }
        let since = move || since(chosen, keep_for(), SystemTime::now());
        let deleted = self.on(move |history| history.delete_old(since)).await;
        let (any, problem) = match deleted {
            Ok(OldSends::Deleted) => (true, None),
            Ok(OldSends::None) => (false, None),
            // There may be some still, so what was said of them stays.
            Ok(OldSends::Stopped { any }) => {
                if any {
                    tell(app, HistoryChangeItem::OldDeleted);
                }
                return;
            }
            // Some may have gone before it failed.
            Err(error) => (true, Some(error.into())),
        };
        let before = std::mem::replace(&mut *self.old_not_deleted(), problem.clone());
        if any || before != problem {
            tell(app, HistoryChangeItem::OldDeleted);
        }
    }
}

fn keep_for() -> KeepFor {
    settings::current().history.keep_for
}

/// Before when a send is too old, for a deletion that began when the person had `chosen` for how
/// long they are kept. With another time `now_chosen` nothing more goes until the next send: who
/// goes through what there is to choose has not chosen yet.
fn since(chosen: KeepFor, now_chosen: KeepFor, now: SystemTime) -> Option<i64> {
    if chosen != now_chosen {
        return None;
    }
    let time = chosen.time()?;
    let now = now.duration_since(UNIX_EPOCH);
    let since = now.unwrap_or_default().saturating_sub(time);
    Some(i64::try_from(since.as_millis()).unwrap_or(0))
}

/// The app opens: what is too old goes, though nobody looks at the history. If it cannot be
/// deleted, the list says so.
pub(crate) fn start(app: &AppHandle) {
    let (app, histories) = (app.clone(), app.state::<Histories>().inner().clone());
    tauri::async_runtime::spawn(async move { histories.delete_old(&app).await });
}

/// Why the history could not be read or written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HistoryProblemItem {
    /// A newer version of the app wrote it.
    Newer,
    Unreadable,
    System {
        detail: String,
    },
}

impl From<HistoryError> for HistoryProblemItem {
    fn from(error: HistoryError) -> Self {
        match error {
            HistoryError::Newer => Self::Newer,
            HistoryError::Unreadable => Self::Unreadable,
            HistoryError::Database(error) => Self::System {
                detail: error.to_string(),
            },
            HistoryError::Io(error) => Self::System {
                detail: error.to_string(),
            },
        }
    }
}

impl From<CommandError> for HistoryProblemItem {
    fn from(error: CommandError) -> Self {
        if let CommandError::History { problem } = error {
            return problem;
        }
        Self::System {
            detail: error.to_string(),
        }
    }
}

impl From<HistoryError> for CommandError {
    fn from(error: HistoryError) -> Self {
        Self::History {
            problem: error.into(),
        }
    }
}

/// What the history has now is not what it had.
#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct HistoryChanged {
    pub change: HistoryChangeItem,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HistoryChangeItem {
    /// The send of a tab ended, and is there.
    Kept { send: u32, id: PastId },
    /// One ended, and is not there.
    NotKept { problem: HistoryProblemItem },
    /// The person deleted something of it.
    Deleted,
    /// What was too old went, or could not go.
    OldDeleted,
}

/// How a send ended, in a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OutcomeItem {
    Answered { status: u16 },
    Failed,
    Cancelled,
}

/// What one of them is known by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct PastId(#[specta(type = Number)] i64);

#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ListedItem {
    pub id: PastId,
    /// In milliseconds since 1970.
    #[specta(type = Number)]
    pub at: i64,
    /// The environment's name.
    pub environment: Option<String>,
    /// Its server was not verified.
    pub unverified: bool,
    pub method: String,
    pub address: String,
    pub outcome: OutcomeItem,
    #[specta(type = Number)]
    pub milliseconds: f64,
}

impl From<Listed> for ListedItem {
    fn from(listed: Listed) -> Self {
        Self {
            id: PastId(listed.id),
            at: listed.at,
            environment: listed.environment,
            unverified: listed.unverified,
            method: listed.method,
            address: listed.address,
            outcome: match listed.outcome {
                Outcome::Answered { status } => OutcomeItem::Answered { status },
                Outcome::Failed => OutcomeItem::Failed,
                Outcome::Cancelled => OutcomeItem::Cancelled,
            },
            milliseconds: listed.took.as_secs_f64() * 1000.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPageItem {
    /// The last one first.
    pub sends: Vec<ListedItem>,
    /// Whether there are older ones.
    pub more: bool,
    /// Why what is too old is still there.
    pub old_not_deleted: Option<HistoryProblemItem>,
}

/// How much is kept of an answer's body, or why there is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum BodyKeptItem {
    Whole,
    Start,
    NotText,
    TurnedOff,
    MayHaveSecret,
    MadeRoom,
}

impl From<BodyKept> for BodyKeptItem {
    fn from(kept: BodyKept) -> Self {
        match kept {
            BodyKept::Whole => Self::Whole,
            BodyKept::Start => Self::Start,
            BodyKept::NotText => Self::NotText,
            BodyKept::TurnedOff => Self::TurnedOff,
            BodyKept::MayHaveSecret => Self::MayHaveSecret,
            BodyKept::MadeRoom => Self::MadeRoom,
        }
    }
}

/// A send of the history, for a tab to show its request.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PastItem {
    pub id: PastId,
    #[specta(type = Number)]
    pub at: i64,
    pub environment: Option<String>,
    /// The folder that the request was in: it may not be there any more.
    pub folder: Option<String>,
    pub method: String,
    /// With its query.
    pub address: String,
    pub path: HashMap<String, String>,
    pub headers: Vec<RowItem>,
    pub auth: Option<AuthItem>,
    pub body: BodyItem,
    /// `null`: what its folder says.
    pub follow_redirects: Option<bool>,
    pub times: TimesItem,
    /// What may be secret and was not kept, by its name.
    pub missing: Vec<String>,
    /// The request's body was too big to be kept.
    pub without_body: bool,
    /// How much there is of the answer's.
    pub kept: BodyKeptItem,
}

fn item(id: PastId, past: Past) -> PastItem {
    let request = past.request;
    PastItem {
        id,
        at: past.at,
        environment: past.environment,
        folder: past.folder,
        method: request.method,
        address: request.address,
        path: request.path.into_iter().collect(),
        headers: request.headers.iter().map(RowItem::from).collect(),
        auth: request.auth.as_ref().map(AuthItem::from),
        body: request.body.as_ref().map_or(BodyItem::None, BodyItem::from),
        follow_redirects: request.follow_redirects,
        times: request.times.into(),
        missing: request.missing,
        without_body: request.without_body,
        kept: past.body.into(),
    }
}

/// What is looked for in the history.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SoughtItem {
    /// Its words, in any order: of the address, the method, the status and the environment.
    pub text: String,
    /// The saved request that it was, or any with `null`.
    pub request: Option<String>,
}

/// What the same request sent before and after one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BesideItem {
    pub older: Option<PastId>,
    pub newer: Option<PastId>,
}

impl From<Beside> for BesideItem {
    fn from(beside: Beside) -> Self {
        Self {
            older: beside.older.map(PastId),
            newer: beside.newer.map(PastId),
        }
    }
}

/// How one of the history ended, with the number that its answer is read by.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RecalledItem {
    pub id: PastId,
    #[specta(type = Number)]
    pub at: i64,
    pub environment: Option<String>,
    /// How much there is of the answer's body.
    pub kept: BodyKeptItem,
    pub send: u32,
    pub state: SendStateItem,
    /// Its server was not verified.
    pub unverified: bool,
}

/// What keeps the send of the number `send` once it ends, and tells the page.
pub(crate) fn keep(app: AppHandle, send: u32) -> impl FnOnce(Trace, SendState) + Send + 'static {
    move |trace, state| {
        let histories = app.state::<Histories>().inner().clone();
        tauri::async_runtime::spawn(async move {
            let kept = histories
                .on(move |history| {
                    let responses = settings::current().history.keep_responses;
                    history.keep(&trace, &state, responses)
                })
                .await;
            let change = match kept {
                Ok(Some(id)) => HistoryChangeItem::Kept {
                    send,
                    id: PastId(id),
                },
                // It has not ended.
                Ok(None) => return,
                Err(error) => HistoryChangeItem::NotKept {
                    problem: error.into(),
                },
            };
            tell(&app, change);
            // After it is kept: deleting many takes a while, and the app may be closed meanwhile.
            histories.delete_old(&app).await;
        });
    }
}

/// A page that misses it reads the list again when it shows it.
fn tell(app: &AppHandle, change: HistoryChangeItem) {
    let _ = HistoryChanged { change }.emit(app);
}

/// The last sends of the ones that are what is `sought`, or the ones before `before`.
#[command]
pub async fn list_history(
    sought: SoughtItem,
    before: Option<PastId>,
    histories: State<'_, Histories>,
) -> CmdResult<HistoryPageItem> {
    let SoughtItem { text, request } = sought;
    let sought = Sought { text, request };
    let chosen = keep_for();
    let too_old = since(chosen, chosen, SystemTime::now());
    let problem = histories.old_not_deleted().clone();
    let (mut sends, old_not_deleted) = histories
        .on(move |history| {
            let sends = history.find(&sought, before.map(|PastId(id)| id), PAGE + 1)?;
            // Only while there is one: another time can be chosen, and the person can delete them.
            // If that cannot be known, it is said.
            let is_there = |at| history.has_before(at).unwrap_or(true);
            Ok((sends, problem.filter(|_| too_old.is_some_and(is_there))))
        })
        .await?;
    let more = sends.len() > PAGE;
    sends.truncate(PAGE);
    Ok(HistoryPageItem {
        sends: sends.into_iter().map(ListedItem::from).collect(),
        more,
        old_not_deleted,
    })
}

/// What the saved request `request` sent before and after `id`; with `null`, the last one is the
/// one before.
#[command]
pub async fn beside_past(
    request: String,
    id: Option<PastId>,
    histories: State<'_, Histories>,
) -> CmdResult<BesideItem> {
    let beside = histories
        .on(move |history| history.beside(&request, id.map(|PastId(id)| id)))
        .await?;
    Ok(beside.into())
}

/// The request of one of them, for a tab. `null` when it is not there any more.
#[command]
pub async fn open_past(id: PastId, histories: State<'_, Histories>) -> CmdResult<Option<PastItem>> {
    let past = histories.on(move |history| history.past(id.0)).await?;
    Ok(past.map(|past| item(id, past)))
}

/// How it ended, with what was kept of its answer, until `forget_send`. Nothing is sent.
#[command]
pub async fn recall_past(
    id: PastId,
    histories: State<'_, Histories>,
    sends: State<'_, Sends>,
) -> CmdResult<Option<RecalledItem>> {
    let past = histories.on(move |history| history.past(id.0)).await?;
    Ok(past.map(|past| RecalledItem {
        id,
        at: past.at,
        environment: past.environment,
        kept: past.body.into(),
        state: (&past.state).into(),
        unverified: past.unverified,
        send: sends.recall(past.state),
    }))
}

#[command]
pub async fn delete_past(
    id: PastId,
    app: AppHandle,
    histories: State<'_, Histories>,
) -> CmdResult<()> {
    histories.on(move |history| history.delete(id.0)).await?;
    tell(&app, HistoryChangeItem::Deleted);
    Ok(())
}

/// Deletes the whole history.
#[command]
pub async fn clear_history(app: AppHandle, histories: State<'_, Histories>) -> CmdResult<()> {
    histories.on(History::clear).await?;
    // Nothing old is there any more.
    *histories.old_not_deleted() = None;
    tell(&app, HistoryChangeItem::Deleted);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn choosing_another_time_deletes_nothing_until_the_next_send() {
        let day = 24 * 60 * 60;
        let now = UNIX_EPOCH + Duration::from_secs(100 * day);
        let all = [
            KeepFor::Week,
            KeepFor::Month,
            KeepFor::Year,
            KeepFor::Always,
        ];
        for chosen in all {
            for other in all.into_iter().filter(|one| *one != chosen) {
                assert_eq!(since(chosen, other, now), None, "{chosen:?}, {other:?}");
            }
        }
        let millis = |days: u64| i64::try_from(days * day * 1000).ok();
        assert_eq!(since(KeepFor::Week, KeepFor::Week, now), millis(93));
        assert_eq!(since(KeepFor::Month, KeepFor::Month, now), millis(70));
        // More than there has been since 1970.
        assert_eq!(since(KeepFor::Year, KeepFor::Year, now), Some(0));
        assert_eq!(since(KeepFor::Always, KeepFor::Always, now), None);
    }
}
