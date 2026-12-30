//! What went and came by the network in a send, as the page shows and copies it. Its secrets are
//! not here, only where each one was: the page asks for one at a time, when the person does.

use serde::Serialize;
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::conversation::{
    Certificate, CertificateSays, Conversation, Exchange, Head, Opened, Piece, SentBody, Text, Tls,
};
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::proxy::WayItem;
use crate::sends::Sends;

/// A piece of a text that has no secret in sight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ConversationPieceItem {
    Said {
        text: String,
    },
    /// Something that may be secret, for `read_hidden`. `name` is empty when nothing says it.
    Hidden {
        id: u32,
        name: String,
    },
    /// What a file has, which is not here.
    File {
        #[specta(type = Number)]
        bytes: u64,
    },
}

fn text(text: &Text) -> Vec<ConversationPieceItem> {
    text.iter()
        .map(|piece| match piece {
            Piece::Said(text) => ConversationPieceItem::Said { text: text.clone() },
            Piece::Hidden { id, name } => ConversationPieceItem::Hidden {
                id: *id,
                name: name.clone(),
            },
            Piece::File { bytes } => ConversationPieceItem::File { bytes: *bytes },
        })
        .collect()
}

fn texts(all: &[Text]) -> Vec<Vec<ConversationPieceItem>> {
    all.iter().map(text).collect()
}

/// What went and came in a send, as far as it got.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ConversationItem {
    /// The request that was asked for, and each one that followed an answer.
    pub exchanges: Vec<ExchangeItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExchangeItem {
    pub to: Vec<ConversationPieceItem>,
    pub opened: ConnectionItem,
    pub sent: HeadItem,
    pub body: Option<SentBodyItem>,
    pub came: HeadItem,
}

/// How a connection was opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionItem {
    pub was_open: bool,
    /// `null`: it went directly.
    pub way: Option<WayItem>,
    /// The name that was looked up, and what it gave.
    pub name: Option<Vec<ConversationPieceItem>>,
    pub addresses: Vec<Vec<ConversationPieceItem>>,
    /// The address that answered.
    pub connected: Option<Vec<ConversationPieceItem>>,
    pub tls: Option<AgreedItem>,
    /// The server's own first.
    pub certificates: Vec<CertificateItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AgreedItem {
    pub version: String,
    pub cipher: String,
    pub protocol: Option<String>,
    pub is_verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CertificateItem {
    /// `null`: it could not be read.
    pub says: Option<CertificateSaysItem>,
    /// Its SHA-256.
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CertificateSaysItem {
    pub subject: Vec<ConversationPieceItem>,
    pub issuer: Vec<ConversationPieceItem>,
    pub names: Vec<Vec<ConversationPieceItem>>,
    /// In milliseconds since 1970.
    #[specta(type = Number)]
    pub from: i64,
    #[specta(type = Number)]
    pub until: i64,
}

/// The first line and the headers of one side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HeadItem {
    pub lines: Vec<Vec<ConversationPieceItem>>,
    /// Whether there was more.
    pub is_cut: bool,
}

/// The body of a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SentBodyItem {
    /// `null`: it is not text.
    pub text: Option<Vec<ConversationPieceItem>>,
    /// Whether `text` is only its start.
    pub is_cut: bool,
    #[specta(type = Number)]
    pub length: u64,
    /// Whether all of it went.
    pub is_whole: bool,
}

impl From<&Conversation> for ConversationItem {
    fn from(conversation: &Conversation) -> Self {
        Self {
            exchanges: conversation.exchanges.iter().map(Into::into).collect(),
        }
    }
}

impl From<&Exchange> for ExchangeItem {
    fn from(exchange: &Exchange) -> Self {
        let Exchange {
            to,
            opened,
            sent,
            body,
            came,
        } = exchange;
        Self {
            to: text(to),
            opened: opened.into(),
            sent: sent.into(),
            body: body.as_ref().map(Into::into),
            came: came.into(),
        }
    }
}

impl From<&Opened> for ConnectionItem {
    fn from(opened: &Opened) -> Self {
        let Opened {
            was_open,
            way,
            name,
            addresses,
            connected,
            tls,
            certificates,
        } = opened;
        Self {
            was_open: *was_open,
            way: way.as_ref().map(WayItem::from),
            name: name.as_ref().map(text),
            addresses: texts(addresses),
            connected: connected.as_ref().map(text),
            tls: tls.as_ref().map(Into::into),
            certificates: certificates.iter().map(Into::into).collect(),
        }
    }
}

impl From<&Tls> for AgreedItem {
    fn from(tls: &Tls) -> Self {
        let Tls {
            version,
            cipher,
            protocol,
            is_verified,
        } = tls;
        Self {
            version: version.clone(),
            cipher: cipher.clone(),
            protocol: protocol.clone(),
            is_verified: *is_verified,
        }
    }
}

impl From<&Certificate> for CertificateItem {
    fn from(certificate: &Certificate) -> Self {
        let says = |says: &CertificateSays| CertificateSaysItem {
            subject: text(&says.subject),
            issuer: text(&says.issuer),
            names: texts(&says.names),
            from: says.from.saturating_mul(1000),
            until: says.until.saturating_mul(1000),
        };
        Self {
            says: certificate.says.as_ref().map(says),
            fingerprint: certificate.fingerprint.clone(),
        }
    }
}

impl From<&Head> for HeadItem {
    fn from(Head { lines, is_cut }: &Head) -> Self {
        Self {
            lines: texts(lines),
            is_cut: *is_cut,
        }
    }
}

impl From<&SentBody> for SentBodyItem {
    fn from(body: &SentBody) -> Self {
        Self {
            text: body.text.as_ref().map(text),
            is_cut: body.is_cut,
            length: body.len,
            is_whole: body.is_whole,
        }
    }
}

/// What went and came by the network in a send that has ended, whether it has an answer or not.
#[command]
pub async fn read_conversation(send: u32, sends: State<'_, Sends>) -> CmdResult<ConversationItem> {
    let telling = sends.telling(send)?;
    blocking(move || Ok((&*telling.conversation()).into())).await
}

/// A secret, for the person who asked to see that one: `Debug` does not say it.
#[derive(Clone, PartialEq, Eq, Serialize, Type)]
pub struct HiddenItem(String);

impl std::fmt::Debug for HiddenItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HiddenItem")
    }
}

/// One of the things that `read_conversation` says that are hidden, by its number.
#[command]
pub async fn read_hidden(send: u32, id: u32, sends: State<'_, Sends>) -> CmdResult<HiddenItem> {
    let telling = sends.telling(send)?;
    blocking(move || {
        let conversation = telling.conversation();
        let secret = conversation.secret(id).ok_or(CommandError::NoAnswer)?;
        Ok(HiddenItem(secret.to_owned()))
    })
    .await
}
