//! The SSH servers whose keys the person has accepted, in Settings. The core reads the files and
//! takes a line out of the app's own: no path comes from the page, so nothing it sends names the
//! person's own `known_hosts` nor a team's.

use serde::Serialize;
use specta::Type;
use spelaionapi_core::known_hosts::{
    KnownServer, KnownServers, LineKind, LineProblem, NotForgotten, ServersFile, forget_server,
    known_servers as known,
};
use spelaionapi_core::personal_folder;
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::sends::Sends;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LineKindItem {
    /// The server's key.
    Key,
    /// A key that is never taken for its servers.
    Revoked,
    /// The key of who signs the certificates of its servers.
    CertAuthority,
    /// It is not known what it says.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LineProblemItem {
    UnknownMarker,
    NoKey,
    NotKey,
    NotHashed,
    NotText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct KnownServerItem {
    /// From 1.
    pub line: u32,
    /// As it is written: with it, the core takes out that line and no other.
    pub text: String,
    pub kind: LineKindItem,
    /// `null`: they are written so that nobody can read which ones they are.
    pub hosts: Option<String>,
    pub algorithm: Option<String>,
    pub fingerprint: Option<String>,
    pub problem: Option<LineProblemItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ServersFileItem {
    pub file: String,
    pub lines: Vec<KnownServerItem>,
    /// Why it could not be read: what the system said.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct KnownServersItem {
    /// The only one that is changed here.
    pub app: ServersFileItem,
    /// The person's `~/.ssh/known_hosts`.
    pub persons: Option<ServersFileItem>,
}

impl From<KnownServer> for KnownServerItem {
    fn from(server: KnownServer) -> Self {
        Self {
            line: u32::try_from(server.line).unwrap_or(u32::MAX),
            text: server.text,
            kind: match server.kind {
                LineKind::Key => LineKindItem::Key,
                LineKind::Revoked => LineKindItem::Revoked,
                LineKind::CertAuthority => LineKindItem::CertAuthority,
                LineKind::Unknown => LineKindItem::Unknown,
            },
            hosts: server.hosts,
            algorithm: server.algorithm,
            fingerprint: server.fingerprint,
            problem: server.problem.map(|problem| match problem {
                LineProblem::UnknownMarker => LineProblemItem::UnknownMarker,
                LineProblem::NoKey => LineProblemItem::NoKey,
                LineProblem::NotKey => LineProblemItem::NotKey,
                LineProblem::NotHashed => LineProblemItem::NotHashed,
                LineProblem::NotText => LineProblemItem::NotText,
            }),
        }
    }
}

impl From<ServersFile> for ServersFileItem {
    fn from(file: ServersFile) -> Self {
        Self {
            file: file.file.display().to_string(),
            lines: file.lines.into_iter().map(Into::into).collect(),
            problem: file.problem,
        }
    }
}

impl From<KnownServers> for KnownServersItem {
    fn from(servers: KnownServers) -> Self {
        Self {
            app: servers.app.into(),
            persons: servers.persons.map(Into::into),
        }
    }
}

impl From<NotForgotten> for CommandError {
    fn from(error: NotForgotten) -> Self {
        match error {
            NotForgotten::Changed => Self::KnownServerChanged,
            NotForgotten::Persons { file } => Self::PersonsKnownHosts {
                file: file.display().to_string(),
            },
            NotForgotten::NotWritten { detail } => Self::NotSaved { detail },
        }
    }
}

/// The SSH servers that are known, read now.
#[command]
pub async fn known_servers() -> CmdResult<KnownServersItem> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    blocking(move || Ok(known(&personal).into())).await
}

/// Takes a line out of the app's own file, if it still says `text`. The next send through that
/// server asks whether it is the one that is meant.
#[command]
pub async fn forget_known_server(
    line: u32,
    text: String,
    sends: State<'_, Sends>,
) -> CmdResult<()> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    let client = sends.client().clone();
    let line = usize::try_from(line).unwrap_or(usize::MAX);
    blocking(move || Ok(forget_server(&personal, line, &text, &client)?)).await
}
