//! A cURL command that is pasted, as a tab has a request; and a tab as a cURL command. The core
//! reads and writes them: a command is never run, and what may be secret is hidden there.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_core::collections::Inherited;
use spelaionapi_core::curl::{
    LeftOut, NotCurl, Pasted, Secrets, Shell, Why, copy_as_curl as copy, read_curl as read,
};
use spelaionapi_core::send::{Draft, DraftProblem};
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::requests::{BodyItem, Requests, RowItem};
use crate::sends::DraftItem;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ShellItem {
    Bash,
    PowerShell,
    Cmd,
}

impl From<Shell> for ShellItem {
    fn from(shell: Shell) -> Self {
        match shell {
            Shell::Bash => Self::Bash,
            Shell::PowerShell => Self::PowerShell,
            Shell::Cmd => Self::Cmd,
        }
    }
}

impl From<ShellItem> for Shell {
    fn from(shell: ShellItem) -> Self {
        match shell {
            ShellItem::Bash => Self::Bash,
            ShellItem::PowerShell => Self::PowerShell,
            ShellItem::Cmd => Self::Cmd,
        }
    }
}

/// What a command asks for. It may hold a secret: it has no `Debug`.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PastedItem {
    /// Who it was written for.
    pub shell: ShellItem,
    pub method: String,
    /// With its query.
    pub address: String,
    pub headers: Vec<RowItem>,
    pub body: BodyItem,
    pub left_out: Vec<LeftOutItem>,
    /// The shell's variables: they are `{{name}}` in the request.
    pub variables: Vec<String>,
}

/// Something of the command that the request does not have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LeftOutItem {
    pub what: String,
    pub why: WhyItem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WhyItem {
    Unknown,
    NotHere,
    Unsafe,
    NotRun,
    Another,
    Terminal,
    LineEnds,
}

impl From<LeftOut> for LeftOutItem {
    fn from(LeftOut { what, why }: LeftOut) -> Self {
        let why = match why {
            Why::Unknown => WhyItem::Unknown,
            Why::NotHere => WhyItem::NotHere,
            Why::Unsafe => WhyItem::Unsafe,
            Why::NotRun => WhyItem::NotRun,
            Why::Another => WhyItem::Another,
            Why::Terminal => WhyItem::Terminal,
            Why::LineEnds => WhyItem::LineEnds,
        };
        Self { what, why }
    }
}

impl From<Pasted> for PastedItem {
    fn from(pasted: Pasted) -> Self {
        Self {
            shell: pasted.shell.into(),
            method: pasted.method,
            address: pasted.address,
            headers: pasted.headers.iter().map(RowItem::from).collect(),
            body: pasted.body.as_ref().map_or(BodyItem::None, BodyItem::from),
            left_out: pasted.left_out.into_iter().map(LeftOutItem::from).collect(),
            variables: pasted.variables,
        }
    }
}

/// Why a text is no command to paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum NotCurlItem {
    AnotherCommand,
    NoAddress,
    NotUnderstood,
}

impl From<NotCurl> for NotCurlItem {
    fn from(problem: NotCurl) -> Self {
        match problem {
            NotCurl::AnotherCommand => Self::AnotherCommand,
            NotCurl::NoAddress => Self::NoAddress,
            NotCurl::NotUnderstood => Self::NotUnderstood,
        }
    }
}

/// A tab as a command. It has its secrets if they were asked for: it has no `Debug`.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CopiedItem {
    pub text: String,
    /// What was hidden, by its name.
    pub hidden: Vec<String>,
}

/// Reads a cURL command. With no `shell`, its quotes say whose it is.
#[command]
pub async fn read_curl(text: String, shell: Option<ShellItem>) -> CmdResult<PastedItem> {
    match read(&text, shell.map(Shell::from)) {
        Ok(pasted) => Ok(pasted.into()),
        Err(problem) => Err(CommandError::NotCurl {
            problem: problem.into(),
        }),
    }
}

/// What a tab has, to be copied, and what its folders give.
pub(crate) async fn with_its_folders(
    draft: DraftItem,
    requests: &State<'_, Requests>,
) -> CmdResult<(Draft, Option<Inherited>)> {
    let Some(folder) = draft.folder.clone() else {
        return Ok((draft.into(), None));
    };
    let shown = draft.saved.clone();
    let (_, given) = Requests::to_send(requests, folder, shown).await?;
    Ok((draft.into(), Some(given)))
}

/// Whether a copy has its secrets: only when the person `asked` for them.
pub(crate) fn asked_for(asked: bool) -> Secrets {
    if asked {
        Secrets::Shown
    } else {
        Secrets::Hidden
    }
}

pub(crate) fn not_copied(problem: DraftProblem) -> CommandError {
    CommandError::NotSent {
        problem: problem.into(),
    }
}

/// What a tab has as a cURL command, with what its folders give. What may be secret is only in
/// it with `secrets`: the person asked for it.
#[command]
pub async fn copy_as_curl(
    draft: DraftItem,
    shell: ShellItem,
    secrets: bool,
    requests: State<'_, Requests>,
) -> CmdResult<CopiedItem> {
    let (draft, given) = with_its_folders(draft, &requests).await?;
    blocking(move || {
        let copied = copy(&draft, given, shell.into(), asked_for(secrets)).map_err(not_copied)?;
        Ok(CopiedItem {
            text: copied.text,
            hidden: copied.hidden,
        })
    })
    .await
}
