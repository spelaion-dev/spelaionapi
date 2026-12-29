//! A part of an answer, found by its path: the core looks for it and keeps what it finds, which
//! the page reads as any other body (`read_body`). And the paths that each request was asked
//! before.

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::body::{Format, Look};
use spelaionapi_core::paths::{
    self, BodyPath, KeptAs, Mistake, NotFound, PathProblem, RecentPath, Stop,
};
use spelaionapi_core::personal_folder;
use spelaionapi_core::send::Answer;
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::{BodyViewItem, blocking};
use crate::error::{CmdResult, CommandError};
use crate::sends::Sends;

/// Why there is nothing to show of a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PathProblemItem {
    /// Of the path: `at` is where it goes wrong, as JavaScript counts, or `null` when nobody
    /// knows.
    Written {
        #[specta(type = Option<Number>)]
        at: Option<usize>,
        mistake: MistakeItem,
    },
    /// Of the path, and only for this answer: it has no such prefix.
    Prefix {
        #[specta(type = Number)]
        at: usize,
        name: String,
    },
    Stopped,
    /// The answer is neither JSON nor XML.
    NotOne,
    Malformed,
    TooLong,
    TooDeep,
    TooMany,
    NotRun {
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MistakeItem {
    Empty,
    TooLong,
    Written,
    Function { name: String },
    Variable,
    TooDeep,
}

impl From<Mistake> for MistakeItem {
    fn from(mistake: Mistake) -> Self {
        match mistake {
            Mistake::Empty => Self::Empty,
            Mistake::TooLong => Self::TooLong,
            Mistake::Written => Self::Written,
            Mistake::Function { name } => Self::Function { name },
            Mistake::Variable => Self::Variable,
            Mistake::TooDeep => Self::TooDeep,
        }
    }
}

/// How many units of UTF-16 the first `bytes` of `path` are.
fn units(path: &str, bytes: usize) -> usize {
    let before = path.char_indices().take_while(|(at, _)| *at < bytes);
    before.map(|(_, letter)| letter.len_utf16()).sum()
}

pub(crate) fn not_written(path: &str, problem: PathProblem) -> CommandError {
    CommandError::NoPath {
        problem: PathProblemItem::Written {
            at: problem.at.map(|at| units(path, at)),
            mistake: problem.mistake.into(),
        },
    }
}

pub(crate) fn not_found(path: &str, problem: NotFound) -> CommandError {
    let problem = match problem {
        NotFound::Stopped => PathProblemItem::Stopped,
        NotFound::Malformed => PathProblemItem::Malformed,
        NotFound::TooLong => PathProblemItem::TooLong,
        NotFound::TooDeep => PathProblemItem::TooDeep,
        NotFound::TooMany => PathProblemItem::TooMany,
        NotFound::Prefix { name, at } => PathProblemItem::Prefix {
            at: units(path, at),
            name,
        },
        NotFound::NotRun { detail } => PathProblemItem::NotRun { detail },
        NotFound::NotRead { detail } => return CommandError::NotRead { detail },
    };
    CommandError::NoPath { problem }
}

fn format_of(answer: &Answer) -> CmdResult<Format> {
    match answer.look() {
        Look::Formatted(format) => Ok(format),
        Look::Text | Look::Csv | Look::Picture(_) => Err(CommandError::NoPath {
            problem: PathProblemItem::NotOne,
        }),
    }
}

/// What a path found in an answer: a body of its own, laid out to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FilteredItem {
    /// The number that `BodyViewItem` calls it by.
    pub filter: u32,
    /// How many it found.
    #[specta(type = Number)]
    pub found: usize,
    #[specta(type = Number)]
    pub length: u64,
    #[specta(type = Number)]
    pub rows: u64,
}

/// Looks for a path in an answer, a JSONPath in JSON and an XPath in XML, instead of the one that
/// was being looked for in it. What the one before found stays until this one finds something.
#[command]
pub async fn filter_body(
    send: u32,
    path: String,
    sends: State<'_, Sends>,
) -> CmdResult<FilteredItem> {
    let answer = sends.answer(send)?;
    let format = format_of(&answer)?;
    let read = BodyPath::read(&path, format).map_err(|problem| not_written(&path, problem))?;
    let stop = Stop::default();
    let filter = sends.filtering(send, stop.clone())?;
    let (found, body) = blocking(move || {
        let matches = answer.body.matches(&read, &stop);
        let made = matches.and_then(|matches| Ok((matches.len(), matches.laid_out(&stop)?)));
        made.map_err(|problem| not_found(&path, problem))
    })
    .await?;
    let item = FilteredItem {
        filter,
        found,
        length: body.len(),
        rows: body.rows(),
    };
    sends.filtered(send, filter, body)?;
    Ok(item)
}

/// Stops looking for a path in an answer, and lets go of what one found.
#[command]
pub async fn stop_filter(send: u32, sends: State<'_, Sends>) -> CmdResult<()> {
    sends.stop_filter(send);
    Ok(())
}

/// A place of a body.
#[derive(Debug, Clone, Copy, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaceItem {
    /// From 0.
    #[specta(type = Number)]
    pub row: u64,
    /// In the row's text, as JavaScript counts.
    pub column: u32,
}

/// The way from the root to a place of an answer's body. The steps together are a path that finds
/// it; `null`: nothing is there.
#[command]
pub async fn place_in_body(
    send: u32,
    view: BodyViewItem,
    place: PlaceItem,
    sends: State<'_, Sends>,
) -> CmdResult<Option<Vec<String>>> {
    let answer = sends.answer(send)?;
    let format = format_of(&answer)?;
    let body = sends.body(send, view)?;
    blocking(move || {
        body()?
            .way_to(format, place.row, place.column as usize)
            .map_err(|problem| not_found("", problem))
    })
    .await
}

/// A path that a request was asked before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RecentPathItem {
    pub path: String,
    pub pinned: bool,
}

impl From<RecentPath> for RecentPathItem {
    fn from(RecentPath { path, pinned }: RecentPath) -> Self {
        Self { path, pinned }
    }
}

impl From<RecentPathItem> for RecentPath {
    fn from(RecentPathItem { path, pinned }: RecentPathItem) -> Self {
        Self { path, pinned }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum KeptAsItem {
    Used,
    Pinned,
    Unpinned,
}

impl From<KeptAsItem> for KeptAs {
    fn from(kept_as: KeptAsItem) -> Self {
        match kept_as {
            KeptAsItem::Used => Self::Used,
            KeptAsItem::Pinned => Self::Pinned,
            KeptAsItem::Unpinned => Self::Unpinned,
        }
    }
}

/// The paths that a saved request was asked, the pinned ones first.
#[command]
pub async fn recent_paths(request: String) -> CmdResult<Vec<RecentPathItem>> {
    blocking(move || {
        let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
        let paths = paths::recent_paths(&personal, &request);
        Ok(paths.into_iter().map(RecentPathItem::from).collect())
    })
    .await
}

/// Keeps a path among those of a request, and says them all. `known` has the tab's: they are the
/// only ones of a request that is not saved, whose `request` is `null`. One that may have a
/// secret is not kept.
#[command]
pub async fn keep_path(
    request: Option<String>,
    known: Vec<RecentPathItem>,
    path: String,
    kept_as: KeptAsItem,
) -> CmdResult<Vec<RecentPathItem>> {
    blocking(move || {
        let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
        let known = known.into_iter().map(RecentPath::from).collect();
        let kept = paths::keep_path(&personal, request.as_deref(), known, &path, kept_as.into())
            .map_err(|error| CommandError::NotSaved {
                detail: error.to_string(),
            })?;
        Ok(kept.into_iter().map(RecentPathItem::from).collect())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mistake_is_where_a_page_counts_it() {
        let path = "$['😀é'].";
        let problem = BodyPath::read(path, Format::Json).unwrap_err();
        let CommandError::NoPath {
            problem: PathProblemItem::Written { at: Some(at), .. },
        } = not_written(path, problem)
        else {
            panic!("it has a place");
        };
        assert!((8..=9).contains(&at), "{at}");
        assert_eq!((units(path, 0), units(path, 7), units(path, 9)), (0, 5, 6));
    }
}
