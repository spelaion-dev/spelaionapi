//! What a request takes of its answer for the ones sent after it: as a tab writes it, and what
//! became of it. The core has the values, only in memory, and says which can be shown.

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::captures::{CaptureResult, NotTaken};
use spelaionapi_core::collections::{Capture, CaptureFrom, NamedCapture};
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::environments::key;
use crate::error::CmdResult;
use crate::sends::Sends;

/// Where in an answer a value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CaptureFromItem {
    Json,
    Xml,
    Header,
    Cookie,
    Body,
    Status,
}

/// One of the captures of a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CaptureItem {
    /// The variable's.
    pub name: String,
    pub from: CaptureFromItem,
    /// The path or the name; empty for the body and the status, which have none.
    pub at: String,
    /// The regular expression; empty when it has none.
    pub matches: String,
    pub secret: bool,
    pub description: Option<String>,
}

impl From<&NamedCapture> for CaptureItem {
    fn from(NamedCapture { name, says }: &NamedCapture) -> Self {
        let (from, at) = match &says.from {
            CaptureFrom::Json { at } => (CaptureFromItem::Json, at.clone()),
            CaptureFrom::Xml { at } => (CaptureFromItem::Xml, at.clone()),
            CaptureFrom::Header { at } => (CaptureFromItem::Header, at.clone()),
            CaptureFrom::Cookie { at } => (CaptureFromItem::Cookie, at.clone()),
            CaptureFrom::Body => (CaptureFromItem::Body, String::new()),
            CaptureFrom::Status => (CaptureFromItem::Status, String::new()),
        };
        Self {
            name: name.clone(),
            from,
            at,
            matches: says.matches.clone().unwrap_or_default(),
            secret: says.secret,
            description: says.description.clone(),
        }
    }
}

impl From<CaptureItem> for NamedCapture {
    fn from(item: CaptureItem) -> Self {
        let at = item.at;
        let from = match item.from {
            CaptureFromItem::Json => CaptureFrom::Json { at },
            CaptureFromItem::Xml => CaptureFrom::Xml { at },
            CaptureFromItem::Header => CaptureFrom::Header { at },
            CaptureFromItem::Cookie => CaptureFrom::Cookie { at },
            CaptureFromItem::Body => CaptureFrom::Body,
            CaptureFromItem::Status => CaptureFrom::Status,
        };
        Self {
            name: item.name,
            says: Capture {
                matches: Some(item.matches).filter(|text| !text.is_empty()),
                secret: item.secret,
                description: item.description,
                ..Capture::new(from)
            },
        }
    }
}

/// Why an answer gave no value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NotTakenItem {
    NotThere,
    Null,
    NoMatch,
    NotJson,
    NotXml,
    NoPrefix { name: String },
    ValueTooLong,
    BodyTooLong,
    BodyTooDeep,
    TooMuch,
    NotFollowed,
    Stopped,
    NotRead,
}

impl From<NotTaken> for NotTakenItem {
    fn from(why: NotTaken) -> Self {
        match why {
            NotTaken::NotThere => Self::NotThere,
            NotTaken::Null => Self::Null,
            NotTaken::NoMatch => Self::NoMatch,
            NotTaken::NotJson => Self::NotJson,
            NotTaken::NotXml => Self::NotXml,
            NotTaken::NoPrefix { name } => Self::NoPrefix { name },
            NotTaken::ValueTooLong => Self::ValueTooLong,
            NotTaken::BodyTooLong => Self::BodyTooLong,
            NotTaken::BodyTooDeep => Self::BodyTooDeep,
            NotTaken::TooMuch => Self::TooMuch,
            NotTaken::NotFollowed => Self::NotFollowed,
            NotTaken::Stopped => Self::Stopped,
            NotTaken::NotRead => Self::NotRead,
        }
    }
}

/// What a variable got of an answer.
#[derive(Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TookItem {
    Taken {
        text: String,
        /// How many there were: this is the first.
        #[specta(type = Number)]
        found: usize,
    },
    /// It is a secret, or it may be one.
    Hidden {
        #[specta(type = Number)]
        found: usize,
    },
    NotTaken {
        why: NotTakenItem,
    },
}

/// What became of one of the captures of a request.
#[derive(Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CaptureResultItem {
    /// The variable's.
    pub name: String,
    pub took: TookItem,
}

/// What it took is of an answer: `Debug` says its name.
impl std::fmt::Debug for CaptureResultItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

impl From<&CaptureResult> for CaptureResultItem {
    fn from(result: &CaptureResult) -> Self {
        Self {
            name: result.name.clone(),
            took: match &result.took {
                Ok(value) => match value.text.clone() {
                    Some(text) => TookItem::Taken {
                        text,
                        found: value.found,
                    },
                    None => TookItem::Hidden { found: value.found },
                },
                Err(why) => TookItem::NotTaken {
                    why: why.clone().into(),
                },
            },
        }
    }
}

/// Forgets what the variable `id` got of an answer in an environment; with `null`, in none.
#[command]
pub async fn forget_captured(
    environment: Option<String>,
    id: u32,
    sends: State<'_, Sends>,
) -> CmdResult<()> {
    let environment = key(environment.as_deref())?;
    sends.client().captures().forget(&environment, id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use spelaionapi_core::captures::ShownValue;

    /// What a tab is given and gives back is what the file said, for each place of an answer.
    #[test]
    fn a_capture_comes_back_from_the_page_as_it_went() {
        let at = || "a".to_owned();
        for from in [
            CaptureFrom::Json { at: at() },
            CaptureFrom::Xml { at: at() },
            CaptureFrom::Header { at: at() },
            CaptureFrom::Cookie { at: at() },
            CaptureFrom::Body,
            CaptureFrom::Status,
        ] {
            let plain = Capture::new(from);
            let whole = Capture {
                matches: Some("b".into()),
                secret: true,
                description: Some("c".into()),
                ..plain.clone()
            };
            for says in [plain, whole] {
                let name = "x".to_owned();
                let capture = NamedCapture { name, says };
                let item = CaptureItem::from(&capture);
                assert_eq!(NamedCapture::from(item), capture);
            }
        }
    }

    #[test]
    fn a_value_that_cannot_be_shown_does_not_reach_the_page() {
        let took = |text: Option<&str>| CaptureResult {
            name: "x".into(),
            took: Ok(ShownValue {
                text: text.map(str::to_owned),
                found: 2,
            }),
        };
        let item = |text| CaptureResultItem::from(&took(text)).took;
        assert!(item(None) == TookItem::Hidden { found: 2 });
        let text = "4021".to_owned();
        assert!(item(Some("4021")) == TookItem::Taken { text, found: 2 });
    }
}
