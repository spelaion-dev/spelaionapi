//! The documentation of a request or a folder, for the page to draw: the core reads it, and gives its
//! parts and no HTML (ADR-015). It says too which of its pictures are shown, and what is opened.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use specta::Type;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::body::{NotShown, Picture};
use spelaionapi_core::documentation::{
    Address, Block, Documentation, Inline, NoPicture, Side, of_a_server, of_the_repository, read,
};
use spelaionapi_core::send::SendError;
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::blocking;
use crate::browser;
use crate::error::{CmdResult, CommandError};
use crate::folders::folders;
use crate::proxy::persons;
use crate::requests::{Requests, on_files};
use crate::sends::{BodyFileProblemItem, SendProblemItem};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DocumentationItem {
    pub blocks: Vec<DocBlockItem>,
    /// Whether it says more than what is in them.
    pub is_cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DocBlockItem {
    Heading {
        /// From 1 to 6.
        level: u8,
        inside: Vec<DocInlineItem>,
    },
    Paragraph {
        inside: Vec<DocInlineItem>,
    },
    Quote {
        blocks: Vec<DocBlockItem>,
    },
    List {
        /// The number of the first one; `null` when they have no numbers.
        start: Option<u32>,
        items: Vec<Vec<DocBlockItem>>,
    },
    Code {
        text: String,
    },
    Table {
        sides: Vec<DocSideItem>,
        head: Vec<Vec<DocInlineItem>>,
        rows: Vec<Vec<Vec<DocInlineItem>>>,
    },
    Rule,
}

/// Where the text of a column goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum DocSideItem {
    Usual,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DocInlineItem {
    Text {
        text: String,
    },
    Code {
        text: String,
    },
    Emphasis {
        inside: Vec<DocInlineItem>,
    },
    Strong {
        inside: Vec<DocInlineItem>,
    },
    Link {
        address: DocAddressItem,
        inside: Vec<DocInlineItem>,
    },
    Picture {
        address: DocAddressItem,
        /// What it says instead of it.
        text: String,
    },
    LineEnd,
}

/// What a link or a picture names, with the text that is shown of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DocAddressItem {
    /// Of a server, whole.
    Web { text: String },
    /// Maybe a file of the repository, for `read_documentation_picture`.
    File { text: String, file: String },
    /// Anything else: it is only shown.
    Other { text: String },
}

impl From<String> for DocAddressItem {
    fn from(written: String) -> Self {
        match Address::of(&written) {
            Address::Web(text) => Self::Web { text },
            Address::File { file, shown } => Self::File { text: shown, file },
            Address::Other { shown } => Self::Other { text: shown },
        }
    }
}

/// Why a picture of a documentation is not shown.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NoPictureItem {
    File {
        problem: BodyFileProblemItem,
    },
    NotPicture,
    TooLarge,
    Broken,
    NotRead {
        detail: String,
    },
    NotWeb,
    /// The server answered something else.
    Status {
        status: u16,
    },
    NotSent {
        problem: Box<SendProblemItem>,
    },
    TooLong,
}

impl From<NoPicture> for CommandError {
    fn from(problem: NoPicture) -> Self {
        let sent = |error: &SendError| NoPictureItem::NotSent {
            problem: Box::new((&error.problem).into()),
        };
        let problem = match problem {
            NoPicture::File(problem) => NoPictureItem::File {
                problem: problem.into(),
            },
            NoPicture::NotShown(problem) => match problem {
                NotShown::NotPicture | NotShown::Locked => NoPictureItem::NotPicture,
                NotShown::TooLarge => NoPictureItem::TooLarge,
                NotShown::Broken => NoPictureItem::Broken,
                NotShown::NotRead { detail } => NoPictureItem::NotRead { detail },
                NotShown::TooLong => NoPictureItem::TooLong,
            },
            NoPicture::NotWeb => NoPictureItem::NotWeb,
            NoPicture::Status { status } => NoPictureItem::Status { status },
            NoPicture::NotSent(error) => sent(&error),
            NoPicture::TooLong => NoPictureItem::TooLong,
        };
        Self::NoPicture { problem }
    }
}

fn all<T, Item: From<T>>(all: Vec<T>) -> Vec<Item> {
    all.into_iter().map(Item::from).collect()
}

impl From<Documentation> for DocumentationItem {
    fn from(says: Documentation) -> Self {
        Self {
            blocks: all(says.blocks),
            is_cut: says.is_cut,
        }
    }
}

impl From<Block> for DocBlockItem {
    fn from(block: Block) -> Self {
        match block {
            Block::Heading { level, inside } => Self::Heading {
                level,
                inside: all(inside),
            },
            Block::Paragraph(inside) => Self::Paragraph {
                inside: all(inside),
            },
            Block::Quote(blocks) => Self::Quote {
                blocks: all(blocks),
            },
            Block::List { start, items } => Self::List {
                // Markdown has no number of more than nine digits.
                start: start.and_then(|start| u32::try_from(start).ok()),
                items: items.into_iter().map(all).collect(),
            },
            Block::Code(text) => Self::Code { text },
            Block::Table { sides, head, rows } => Self::Table {
                sides: all(sides),
                head: head.into_iter().map(all).collect(),
                rows: rows
                    .into_iter()
                    .map(|cells| cells.into_iter().map(all).collect())
                    .collect(),
            },
            Block::Rule => Self::Rule,
        }
    }
}

impl From<Side> for DocSideItem {
    fn from(side: Side) -> Self {
        match side {
            Side::Usual => Self::Usual,
            Side::Left => Self::Left,
            Side::Center => Self::Center,
            Side::Right => Self::Right,
        }
    }
}

impl From<Inline> for DocInlineItem {
    fn from(inline: Inline) -> Self {
        match inline {
            Inline::Text(text) => Self::Text { text },
            Inline::Code(text) => Self::Code { text },
            Inline::Emphasis(inside) => Self::Emphasis {
                inside: all(inside),
            },
            Inline::Strong(inside) => Self::Strong {
                inside: all(inside),
            },
            Inline::Link { address, inside } => Self::Link {
                address: address.into(),
                inside: all(inside),
            },
            Inline::Picture { address, text } => Self::Picture {
                address: address.into(),
                text,
            },
            Inline::LineEnd => Self::LineEnd,
        }
    }
}

/// What the Markdown `text` says. Nothing that it names is asked for.
#[command]
pub async fn read_documentation(text: String) -> CmdResult<DocumentationItem> {
    blocking(move || Ok(read(&text).into())).await
}

/// As a `data:` address, the only kind of picture that the page's policy lets it draw.
fn drawn((picture, bytes): (Picture, Vec<u8>)) -> String {
    let mut address = format!("data:{};base64,", picture.media_type());
    STANDARD.encode_string(&bytes, &mut address);
    address
}

/// The picture that the documentation of `folder`, or of a request in it, names `file`.
#[command]
pub async fn read_documentation_picture(folder: String, file: String) -> CmdResult<String> {
    blocking(move || Ok(drawn(of_the_repository(&folders()?, &folder, &file)?))).await
}

/// Asks a server for a picture, once: the person pressed its button.
#[command]
pub async fn ask_for_documentation_picture(address: String) -> CmdResult<String> {
    let proxy = blocking(persons).await?;
    let picture = of_a_server(&address, proxy, &SecretSources::system()).await?;
    Ok(drawn(picture))
}

/// Opens the page of a link in the person's browser: they pressed it.
#[command]
pub async fn open_documentation_link(address: String) -> CmdResult<()> {
    blocking(move || {
        browser::open(&address).map_err(|error| CommandError::PageNotOpened {
            detail: error.to_string(),
        })
    })
    .await
}

/// The documentation of a folder, as it is written. Empty: it has none.
#[command]
pub async fn read_folder_documentation(
    folder: String,
    requests: State<'_, Requests>,
) -> CmdResult<String> {
    on_files(&requests, move |files, _| {
        Ok(files.read_folder_description(&folder)?.unwrap_or_default())
    })
    .await
}

/// Writes it, if the file still says `was`, the one that was read.
#[command]
pub async fn save_folder_documentation(
    folder: String,
    was: String,
    now: String,
    requests: State<'_, Requests>,
) -> CmdResult<()> {
    on_files(&requests, move |files, _| {
        Ok(files.save_folder_description(&folder, Some(&was), Some(&now))?)
    })
    .await
}
