//! The body that a person is writing: laid out when they ask, and where its JSON is wrong. The
//! core reads it, with its variables.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_core::body::{Format, WrongJson, lay_out_written, wrong_json as wrong};
use spelaionapi_desktop_macros::command;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum FormatItem {
    Json,
    Xml,
}

impl From<FormatItem> for Format {
    fn from(format: FormatItem) -> Self {
        match format {
            FormatItem::Json => Self::Json,
            FormatItem::Xml => Self::Xml,
        }
    }
}

/// What is wrong in a JSON text, by what should be there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WrongJsonItem {
    Value,
    Name,
    Colon,
    CommaOrEnd,
    Word,
    Text,
    LastComma,
    Comment,
    NotEnded,
}

impl From<WrongJson> for WrongJsonItem {
    fn from(what: WrongJson) -> Self {
        match what {
            WrongJson::Value => Self::Value,
            WrongJson::Name => Self::Name,
            WrongJson::Colon => Self::Colon,
            WrongJson::CommaOrEnd => Self::CommaOrEnd,
            WrongJson::Word => Self::Word,
            WrongJson::Text => Self::Text,
            WrongJson::LastComma => Self::LastComma,
            WrongJson::Comment => Self::Comment,
            WrongJson::NotEnded => Self::NotEnded,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WrongPlaceItem {
    /// As the page counts: in UTF-16 code units, from the start.
    pub at: u32,
    pub what: WrongJsonItem,
}

/// `text` laid out. `variables`: whether a `{{name}}` in it is one.
#[command]
pub async fn lay_out_body(text: String, format: FormatItem, variables: bool) -> CmdResult<String> {
    blocking(move || {
        lay_out_written(&text, format.into(), variables).map_err(|problem| {
            CommandError::NotFormatted {
                problem: problem.into(),
            }
        })
    })
    .await
}

/// Where `text` stops being JSON; nothing when it is, or when it is empty.
#[command]
pub async fn wrong_json(text: String, variables: bool) -> CmdResult<Option<WrongPlaceItem>> {
    blocking(move || {
        let place = wrong(&text, variables);
        Ok(place.map(|place| WrongPlaceItem {
            at: u32::try_from(place.at).unwrap_or(u32::MAX),
            what: place.what.into(),
        }))
    })
    .await
}
