//! What the page reads of an answer. Its body stays in the core, as it came and laid out to be
//! read: the page has a window of its rows at a time. A picture is the one thing that is given
//! whole, to be drawn, and never a large one.

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::body::{
    Body, Format, Look, NotFormatted, NotShown, SearchProblem, SearchText, Start,
};
use spelaionapi_core::send::{Answer, Hop, HttpVersion, Phase, Timings};
use spelaionapi_desktop_macros::command;
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::error::{CmdResult, CommandError};
use crate::sends::{NotFollowedItem, PhaseItem, Sends};

/// What a body can be shown as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LookItem {
    Text,
    Json,
    Xml,
    Picture,
}

impl From<Look> for LookItem {
    fn from(look: Look) -> Self {
        match look {
            Look::Text => Self::Text,
            Look::Formatted(Format::Json) => Self::Json,
            Look::Formatted(Format::Xml) => Self::Xml,
            Look::Picture(_) => Self::Picture,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub enum HttpVersionItem {
    #[serde(rename = "1.0")]
    Http1_0,
    #[serde(rename = "1.1")]
    Http1_1,
    #[serde(rename = "2")]
    Http2,
}

impl From<HttpVersion> for HttpVersionItem {
    fn from(version: HttpVersion) -> Self {
        match version {
            HttpVersion::Http1_0 => Self::Http1_0,
            HttpVersion::Http1_1 => Self::Http1_1,
            HttpVersion::Http2 => Self::Http2,
        }
    }
}

/// How long a part of a send took.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PartItem {
    pub phase: PhaseItem,
    #[specta(type = Number)]
    pub milliseconds: f64,
}

/// How long a send took.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TimingsItem {
    /// The parts that happened, in order. By a connection already open there are only the last
    /// three.
    pub parts: Vec<PartItem>,
    #[specta(type = Number)]
    pub total: f64,
}

pub(crate) fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// An answer that was followed: what it said, and what was asked for then.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HopItem {
    pub status: u16,
    pub method: String,
    pub address: AddressItem,
    /// Whether that is another server: the request went without its credentials.
    pub elsewhere: bool,
    /// Of the request that it answered.
    #[specta(type = Number)]
    pub took: f64,
}

/// An address can have a secret: `Debug` does not say it.
#[derive(Clone, PartialEq, Eq, Serialize, Type)]
pub struct AddressItem(String);

impl std::fmt::Debug for AddressItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AddressItem")
    }
}

impl From<&Hop> for HopItem {
    fn from(hop: &Hop) -> Self {
        Self {
            status: hop.status,
            method: hop.method.clone(),
            address: AddressItem(hop.address.clone()),
            elsewhere: hop.elsewhere,
            took: milliseconds(hop.timings.total()),
        }
    }
}

impl From<Timings> for TimingsItem {
    fn from(timings: Timings) -> Self {
        let part = |(phase, time): (Phase, Duration)| PartItem {
            phase: phase.into(),
            milliseconds: milliseconds(time),
        };
        Self {
            parts: timings.parts().into_iter().map(part).collect(),
            total: milliseconds(timings.total()),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HeaderItem {
    pub name: String,
    pub value: String,
}

/// A header can carry a session: `Debug` says its name.
impl std::fmt::Debug for HeaderItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

/// A whole answer without its body, which is read by `read_body`.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AnswerItem {
    pub status: u16,
    pub reason: String,
    pub version: HttpVersionItem,
    /// One for each time a name came.
    pub headers: Vec<HeaderItem>,
    pub timings: TimingsItem,
    /// The ones that pointed somewhere else and were followed until this one.
    pub hops: Vec<HopItem>,
    /// Why it was not followed, if it points somewhere else and would have been.
    pub not_followed: Option<NotFollowedItem>,
    /// With the hops, in milliseconds.
    #[specta(type = Number)]
    pub took: f64,
    /// The body's bytes, decoded.
    #[specta(type = Number)]
    pub length: u64,
    /// The same as they came.
    #[specta(type = Number)]
    pub received: u64,
    /// The body's rows as it came, as `read_body` counts them.
    #[specta(type = Number)]
    pub rows: u64,
    pub look: LookItem,
}

impl From<&Answer> for AnswerItem {
    fn from(answer: &Answer) -> Self {
        let header = |(name, value): &(String, String)| HeaderItem {
            name: name.clone(),
            value: value.clone(),
        };
        Self {
            status: answer.head.status,
            reason: answer.head.reason.clone(),
            version: answer.head.version.into(),
            headers: answer.head.headers.iter().map(header).collect(),
            timings: answer.timings.into(),
            hops: answer.hops.iter().map(HopItem::from).collect(),
            not_followed: answer.not_followed.map(NotFollowedItem::from),
            took: milliseconds(answer.timings.total_after(&answer.hops)),
            length: answer.body.len(),
            received: answer.received,
            rows: answer.body.rows(),
            look: answer.look().into(),
        }
    }
}

/// Which of an answer's bodies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum BodyViewItem {
    /// As it came.
    Raw,
    /// Laid out to be read. The first time it is asked for, it is made.
    Formatted,
}

fn body_of(answer: &Answer, view: BodyViewItem) -> CmdResult<Body> {
    match view {
        BodyViewItem::Raw => Ok(answer.body.clone()),
        BodyViewItem::Formatted => {
            answer
                .formatted()
                .map_err(|problem| CommandError::NotFormatted {
                    problem: problem.into(),
                })
        }
    }
}

fn not_read(error: impl std::fmt::Display) -> CommandError {
    let detail = error.to_string();
    CommandError::NotRead { detail }
}

/// Runs what may wait for the disk, or for the person, where that holds nothing else.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(not_read)?
}

/// Why an answer is not laid out to be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NotFormattedItem {
    NotOne,
    Malformed,
    TooLong,
    NotKept { detail: String },
}

impl From<NotFormatted> for NotFormattedItem {
    fn from(problem: NotFormatted) -> Self {
        match problem {
            NotFormatted::NotOne => Self::NotOne,
            NotFormatted::Malformed => Self::Malformed,
            NotFormatted::TooLong => Self::TooLong,
            NotFormatted::NotKept { detail } => Self::NotKept { detail },
        }
    }
}

/// How long a body is once it is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FormattedItem {
    #[specta(type = Number)]
    pub length: u64,
    #[specta(type = Number)]
    pub rows: u64,
}

/// Lays an answer's body out to be read, once: `read_body` and `find_in_body` have it then.
#[command]
pub async fn format_body(send: u32, sends: State<'_, Sends>) -> CmdResult<FormattedItem> {
    let answer = sends.answer(send)?;
    let body = blocking(move || body_of(&answer, BodyViewItem::Formatted)).await?;
    Ok(FormattedItem {
        length: body.len(),
        rows: body.rows(),
    })
}

/// A row of a body: a line, or a piece of one that is too long.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BodyRowItem {
    /// Its line's number, from 1; `null` when it goes on with the line of the row before it.
    #[specta(type = Option<Number>)]
    pub line: Option<u64>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BodyWindowItem {
    /// The first row, from 0.
    #[specta(type = Number)]
    pub first: u64,
    pub count: u16,
}

/// The rows of a window of an answer's body.
#[command]
pub async fn read_body(
    send: u32,
    view: BodyViewItem,
    window: BodyWindowItem,
    sends: State<'_, Sends>,
) -> CmdResult<Vec<BodyRowItem>> {
    let answer = sends.answer(send)?;
    let rows = blocking(move || {
        let body = body_of(&answer, view)?;
        body.window(window.first, window.count.into())
            .map_err(not_read)
    })
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| BodyRowItem {
            line: row.line,
            text: row.text,
        })
        .collect())
}

/// Where a search starts from: `after` and `before` have the offset of the match they leave.
#[derive(Debug, Clone, Copy, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SearchStartItem {
    Top,
    After {
        #[specta(type = Number)]
        offset: u64,
    },
    Before {
        #[specta(type = Number)]
        offset: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FoundItem {
    #[specta(type = Number)]
    pub offset: u64,
    #[specta(type = Number)]
    pub row: u64,
    /// In the row's text, as JavaScript counts.
    pub column: u32,
    pub length: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SearchProblemItem {
    Empty,
    TooLong,
}

impl From<SearchProblem> for SearchProblemItem {
    fn from(problem: SearchProblem) -> Self {
        match problem {
            SearchProblem::Empty => Self::Empty,
            SearchProblem::TooLong => Self::TooLong,
        }
    }
}

/// Looks for a text in an answer's body, whatever its case, going round its end; `null` when it
/// is not there.
#[command]
pub async fn find_in_body(
    send: u32,
    view: BodyViewItem,
    text: String,
    start: SearchStartItem,
    sends: State<'_, Sends>,
) -> CmdResult<Option<FoundItem>> {
    let text = SearchText::new(&text, false).map_err(|problem| CommandError::NotSearched {
        problem: problem.into(),
    })?;
    let start = match start {
        SearchStartItem::Top => Start::Top,
        SearchStartItem::After { offset } => Start::After(offset),
        SearchStartItem::Before { offset } => Start::Before(offset),
    };
    let answer = sends.answer(send)?;
    let found = blocking(move || {
        let body = body_of(&answer, view)?;
        body.find(&text, start).map_err(not_read)
    })
    .await?;
    // A row is never longer than what these hold.
    let small = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
    Ok(found.map(|found| FoundItem {
        offset: found.offset,
        row: found.row,
        column: small(found.column),
        length: small(found.length),
    }))
}

/// Why a picture is not shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NotShownItem {
    NotPicture,
    TooLarge,
    Broken,
    NotRead { detail: String },
}

impl From<NotShown> for NotShownItem {
    fn from(problem: NotShown) -> Self {
        match problem {
            NotShown::NotPicture => Self::NotPicture,
            NotShown::TooLarge => Self::TooLarge,
            NotShown::Broken => Self::Broken,
            NotShown::NotRead { detail } => Self::NotRead { detail },
        }
    }
}

/// An answer's picture as a `data:` address, the only kind of picture that the page's policy lets
/// it draw. Its type is what its bytes are, never what the server says.
#[command]
pub async fn read_picture(send: u32, sends: State<'_, Sends>) -> CmdResult<String> {
    let answer = sends.answer(send)?;
    blocking(move || {
        let (picture, bytes) = answer
            .body
            .picture()
            .map_err(|problem| CommandError::NotShown {
                problem: problem.into(),
            })?;
        let mut address = format!("data:{};base64,", picture.media_type());
        STANDARD.encode_string(&bytes, &mut address);
        Ok(address)
    })
    .await
}

/// Asks the person for a file, in the system's own dialog, and writes the answer's body to it as
/// it came. Answers with the file, or `null` when the person closed the dialog.
#[command]
pub async fn save_body(
    send: u32,
    window: WebviewWindow,
    sends: State<'_, Sends>,
) -> CmdResult<Option<String>> {
    let answer = sends.answer(send)?;
    let dialog = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_file_name(answer.file_name());
    blocking(move || {
        let not_saved = |detail| CommandError::NotSaved { detail };
        let Some(chosen) = dialog.blocking_save_file() else {
            return Ok(None);
        };
        let path = chosen
            .into_path()
            .map_err(|error| not_saved(error.to_string()))?;
        answer
            .body
            .save(&path)
            .map_err(|error| not_saved(error.to_string()))?;
        Ok(Some(path.display().to_string()))
    })
    .await
}
