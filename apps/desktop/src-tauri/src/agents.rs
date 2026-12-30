//! What agents asked for, as the core wrote it, and the programs that run them: whether each one
//! starts `spelaionapi mcp`, and making it do so. The core reads and writes their files.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::agents::{ACCESS_FILE, AuditError, Call, CallEnd, calls};
use spelaionapi_core::mcp_clients::{
    ClientFileError, ClientFolders, McpClient, Program, Setup, System, find_program, set_up,
    setup_of,
};
use spelaionapi_core::personal_folder;
use spelaionapi_desktop_macros::command;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::history::HistoryProblemItem;

/// How many the page has at a time.
const PAGE: u32 = 100;

/// What a call is known by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(transparent)]
pub struct CallId(#[specta(type = Number)] i64);

/// How a call ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CallEndItem {
    Listed,
    Answered {
        status: u16,
    },
    /// It was sent, or tried, and no answer came.
    Failed {
        detail: String,
    },
    /// Nothing was sent.
    Refused {
        detail: String,
    },
    /// It was cut, or it has not ended.
    NotSaid,
}

impl From<Option<CallEnd>> for CallEndItem {
    fn from(end: Option<CallEnd>) -> Self {
        match end {
            Some(CallEnd::Listed) => Self::Listed,
            Some(CallEnd::Answered { status }) => Self::Answered { status },
            Some(CallEnd::Failed { detail }) => Self::Failed { detail },
            Some(CallEnd::Refused { detail }) => Self::Refused { detail },
            None => Self::NotSaid,
        }
    }
}

/// A call of an agent. All its texts are what the agent said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CallItem {
    pub id: CallId,
    /// In milliseconds since 1970.
    #[specta(type = Number)]
    pub at: i64,
    /// The program that it says it is.
    pub client: String,
    pub tool: String,
    pub request: Option<String>,
    pub environment: Option<String>,
    pub end: CallEndItem,
}

impl From<Call> for CallItem {
    fn from(call: Call) -> Self {
        Self {
            id: CallId(call.id),
            at: call.at,
            client: call.asked.client,
            tool: call.asked.tool,
            request: call.asked.request,
            environment: call.asked.environment,
            end: call.end.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CallsPageItem {
    /// The last one first.
    pub calls: Vec<CallItem>,
    /// Whether there are older ones.
    pub more: bool,
}

impl From<AuditError> for CommandError {
    fn from(error: AuditError) -> Self {
        let problem = match error {
            AuditError::Newer => HistoryProblemItem::Newer,
            AuditError::Unreadable => HistoryProblemItem::Unreadable,
            AuditError::Database(error) => HistoryProblemItem::System {
                detail: error.to_string(),
            },
            AuditError::Io(error) => HistoryProblemItem::System {
                detail: error.to_string(),
            },
        };
        Self::Audit { problem }
    }
}

/// The last calls of every agent, or the ones before `before`.
#[command]
pub async fn list_calls(before: Option<CallId>) -> CmdResult<CallsPageItem> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    blocking(move || {
        let mut found = calls(&personal, before.map(|id| id.0), PAGE + 1)?;
        let more = found.len() > PAGE as usize;
        found.truncate(PAGE as usize);
        let calls = found.into_iter().map(CallItem::from).collect();
        Ok(CallsPageItem { calls, more })
    })
    .await
}

/// A program that runs an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum McpClientItem {
    ClaudeCode,
    ClaudeDesktop,
    Codex,
    Cursor,
    Windsurf,
    Antigravity,
}

impl From<McpClient> for McpClientItem {
    fn from(client: McpClient) -> Self {
        match client {
            McpClient::ClaudeCode => Self::ClaudeCode,
            McpClient::ClaudeDesktop => Self::ClaudeDesktop,
            McpClient::Codex => Self::Codex,
            McpClient::Cursor => Self::Cursor,
            McpClient::Windsurf => Self::Windsurf,
            McpClient::Antigravity => Self::Antigravity,
        }
    }
}

impl From<McpClientItem> for McpClient {
    fn from(client: McpClientItem) -> Self {
        match client {
            McpClientItem::ClaudeCode => Self::ClaudeCode,
            McpClientItem::ClaudeDesktop => Self::ClaudeDesktop,
            McpClientItem::Codex => Self::Codex,
            McpClientItem::Cursor => Self::Cursor,
            McpClientItem::Windsurf => Self::Windsurf,
            McpClientItem::Antigravity => Self::Antigravity,
        }
    }
}

/// Why the file of a client is as it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ClientFileProblemItem {
    Unreadable { detail: String },
    NotValid { line: u32 },
    Unexpected,
    NoProgram,
    NoFolder,
    Changed,
    NotWritten { detail: String },
}

impl From<ClientFileError> for ClientFileProblemItem {
    fn from(error: ClientFileError) -> Self {
        match error {
            ClientFileError::Unreadable(detail) => Self::Unreadable { detail },
            ClientFileError::NotValid { line } => Self::NotValid {
                line: u32::try_from(line).unwrap_or(u32::MAX),
            },
            ClientFileError::Unexpected => Self::Unexpected,
            ClientFileError::NoProgram => Self::NoProgram,
            ClientFileError::NoFolder => Self::NoFolder,
            ClientFileError::Changed => Self::Changed,
            ClientFileError::NotWritten(detail) => Self::NotWritten { detail },
        }
    }
}

/// Whether a client starts our server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SetupItem {
    NotThere,
    Ready,
    /// The person turned it off in the client.
    TurnedOff,
    /// It is not installed, or it was never opened.
    NoClient,
    /// It has our entry, and starts something else.
    Different,
    /// Its file is left alone.
    Unusable {
        problem: ClientFileProblemItem,
    },
}

impl From<Setup> for SetupItem {
    fn from(setup: Setup) -> Self {
        match setup {
            Setup::NotThere => Self::NotThere,
            Setup::Ready => Self::Ready,
            Setup::TurnedOff => Self::TurnedOff,
            Setup::NoClient => Self::NoClient,
            Setup::Different => Self::Different,
            Setup::Unusable(error) => Self::Unusable {
                problem: error.into(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClientSetupItem {
    pub client: McpClientItem,
    /// Where it reads its servers.
    pub file: String,
    pub setup: SetupItem,
    /// What that file has to say, to write it by hand.
    pub by_hand: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct McpSetupItem {
    /// Whether there is a `spelaionapi` for them to start.
    pub has_program: bool,
    pub clients: Vec<ClientSetupItem>,
    /// Where the person writes what agents may use.
    pub access_file: String,
}

fn program() -> Program {
    let app = std::env::current_exe().ok();
    // The start of an AppImage says where it is mounted.
    let mounted = std::env::var_os("APPDIR").map(PathBuf::from);
    find_program(
        app.as_deref(),
        mounted.as_deref(),
        std::env::var_os("PATH").as_deref(),
        System::this(),
    )
}

fn folders() -> CmdResult<ClientFolders> {
    ClientFolders::of_the_person().ok_or(CommandError::NoPersonalFolder)
}

fn shown(file: PathBuf) -> String {
    file.display().to_string()
}

/// The clients, and whether each one starts our server.
#[command]
pub async fn mcp_setup() -> CmdResult<McpSetupItem> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    blocking(move || {
        let (program, folders) = (program(), folders()?);
        let clients = McpClient::ALL.map(|client| {
            let file = folders.file_of(client);
            ClientSetupItem {
                client: client.into(),
                setup: setup_of(client, &file, &program).into(),
                file: shown(file),
                by_hand: client.by_hand(&program),
            }
        });
        Ok(McpSetupItem {
            has_program: program.is_found,
            clients: clients.into(),
            access_file: shown(personal.join(ACCESS_FILE).components().collect()),
        })
    })
    .await
}

/// Makes `client` start our server, because the person asked for it.
#[command]
pub async fn set_up_client(client: McpClientItem) -> CmdResult<()> {
    blocking(move || {
        let client = client.into();
        let file = folders()?.file_of(client);
        set_up(client, &file, &program()).map_err(|error| CommandError::ClientFile {
            problem: error.into(),
        })
    })
    .await
}
