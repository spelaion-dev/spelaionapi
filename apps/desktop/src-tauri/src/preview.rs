//! What a tab would send, to be seen before it is. The core makes it as it makes a send: nothing
//! goes out, no secret is read but the key of the cookies that are kept, and what may be one is not
//! in it.

use std::path::Path;

use serde::Serialize;
use specta::Type;
use specta_typescript::Number;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::environments::{AsksFirst, BodyPiece, HeaderShown, Piece, Preview};
use spelaionapi_core::send::HeaderFrom;
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::blocking;
use crate::environments::unsent;
use crate::error::CmdResult;
use crate::requests::Requests;
use crate::sends::{DraftItem, Sends, WhyAskItem};

/// A piece of what is sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PieceItem {
    Text {
        text: String,
    },
    /// A secret, or what may be one, by the name of its variable.
    Variable {
        name: String,
    },
    Hidden,
    WhenSent,
    /// What a file has.
    File {
        path: String,
        /// In bytes. `null`: it is in another machine, which is asked only when it is sent.
        #[specta(type = Option<Number>)]
        length: Option<u64>,
    },
}

impl From<Piece> for PieceItem {
    fn from(piece: Piece) -> Self {
        match piece {
            Piece::Text(text) => Self::Text { text },
            Piece::Variable(name) => Self::Variable { name },
            Piece::Hidden => Self::Hidden,
            Piece::WhenSent => Self::WhenSent,
        }
    }
}

impl From<BodyPiece> for PieceItem {
    fn from(piece: BodyPiece) -> Self {
        match piece {
            BodyPiece::Of(piece) => piece.into(),
            BodyPiece::File { path, len } => Self::File {
                path: path.display().to_string(),
                length: len,
            },
        }
    }
}

/// Who gives a header. A folder is told by its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HeaderFromItem {
    Request,
    Folder {
        folder: String,
    },
    /// `folder` is the one that says who sends it; `null`, the request does.
    Auth {
        folder: Option<String>,
    },
    Body,
    Cookies,
    App,
}

/// The name of the folder whose `_folder.toml` is `file`.
fn folder_of(file: &Path) -> String {
    let folder = file.parent().and_then(Path::file_name);
    folder.unwrap_or(file.as_os_str()).display().to_string()
}

impl From<HeaderFrom> for HeaderFromItem {
    fn from(from: HeaderFrom) -> Self {
        match from {
            HeaderFrom::Request => Self::Request,
            HeaderFrom::Folder(file) => Self::Folder {
                folder: folder_of(&file),
            },
            HeaderFrom::Auth(file) => Self::Auth {
                folder: file.as_deref().map(folder_of),
            },
            HeaderFrom::Body => Self::Body,
            HeaderFrom::Cookies => Self::Cookies,
            HeaderFrom::App => Self::App,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HeaderShownItem {
    pub name: String,
    pub value: Vec<PieceItem>,
    pub from: HeaderFromItem,
}

impl From<HeaderShown> for HeaderShownItem {
    fn from(HeaderShown { name, value, from }: HeaderShown) -> Self {
        Self {
            name,
            value: value.into_iter().map(Into::into).collect(),
            from: from.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewItem {
    pub method: String,
    pub address: Vec<PieceItem>,
    pub headers: Vec<HeaderShownItem>,
    pub body: Vec<PieceItem>,
    pub asks: Option<AsksFirstItem>,
}

/// What a guarded environment asks before it goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AsksFirstItem {
    /// As the question says it.
    Always { why: WhyAskItem, to: String },
    /// Only if the file of its GraphQL document has a mutation.
    IfMutation,
}

impl From<AsksFirst> for AsksFirstItem {
    fn from(asks: AsksFirst) -> Self {
        match asks {
            AsksFirst::Always { why, to } => Self::Always {
                why: why.into(),
                to,
            },
            AsksFirst::IfMutation => Self::IfMutation,
        }
    }
}

impl From<Preview> for PreviewItem {
    fn from(preview: Preview) -> Self {
        let Preview {
            method,
            address,
            headers,
            body,
            asks,
        } = preview;
        Self {
            method,
            address: address.into_iter().map(Into::into).collect(),
            headers: headers.into_iter().map(Into::into).collect(),
            body: body.into_iter().map(Into::into).collect(),
            asks: asks.map(Into::into),
        }
    }
}

/// What a tab's request would be sent as, with what its folders give and the cookies that would
/// go with it, by their names. Sends nothing, and reads no secret but the key of the cookies.
#[command]
pub async fn preview_request(
    draft: DraftItem,
    requests: State<'_, Requests>,
    sends: State<'_, Sends>,
) -> CmdResult<PreviewItem> {
    let unsent = unsent(draft, &requests).await?;
    let client = sends.client().clone();
    blocking(move || Ok(unsent.preview(&client, &SecretSources::system())?.into())).await
}
