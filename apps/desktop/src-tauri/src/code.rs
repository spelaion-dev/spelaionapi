//! A tab as code that sends it, to be copied. The core writes it: it is never run, and what may be
//! secret is hidden there.

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_core::code::{CodeLanguage, LeftOut, NotCode, copy_as_code as copy};
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::blocking;
use crate::curl::{ShellItem, asked_for, not_copied, with_its_folders};
use crate::error::{CmdResult, CommandError};
use crate::requests::Requests;
use crate::sends::DraftItem;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CodeLanguageItem {
    Python,
    JavaScript,
    Go,
    Java,
    CSharp,
    Php,
    Ruby,
    Kotlin,
    PowerShell,
    Swift,
    C,
    Rust,
    Dart,
    R,
    Wget,
    Httpie,
    Http,
    Agent,
}

impl CodeLanguageItem {
    /// `shell` is the one that reads a command.
    fn read_by(self, shell: ShellItem) -> CodeLanguage {
        match self {
            CodeLanguageItem::Python => CodeLanguage::Python,
            CodeLanguageItem::JavaScript => CodeLanguage::JavaScript,
            CodeLanguageItem::Go => CodeLanguage::Go,
            CodeLanguageItem::Java => CodeLanguage::Java,
            CodeLanguageItem::CSharp => CodeLanguage::CSharp,
            CodeLanguageItem::Php => CodeLanguage::Php,
            CodeLanguageItem::Ruby => CodeLanguage::Ruby,
            CodeLanguageItem::Kotlin => CodeLanguage::Kotlin,
            CodeLanguageItem::PowerShell => CodeLanguage::PowerShell,
            CodeLanguageItem::Swift => CodeLanguage::Swift,
            CodeLanguageItem::C => CodeLanguage::C,
            CodeLanguageItem::Rust => CodeLanguage::Rust,
            CodeLanguageItem::Dart => CodeLanguage::Dart,
            CodeLanguageItem::R => CodeLanguage::R,
            CodeLanguageItem::Http => CodeLanguage::Http,
            CodeLanguageItem::Agent => CodeLanguage::Agent,
            CodeLanguageItem::Httpie => CodeLanguage::Httpie(shell.into()),
            CodeLanguageItem::Wget => CodeLanguage::Wget(shell.into()),
        }
    }
}

/// Something of the request that its code does not have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NotInCodeItem {
    Header { name: String },
    Body,
    File { path: String },
    NoType,
}

impl From<LeftOut> for NotInCodeItem {
    fn from(left_out: LeftOut) -> Self {
        match left_out {
            LeftOut::Header { name } => Self::Header { name },
            LeftOut::Body => Self::Body,
            LeftOut::File { path } => Self::File { path },
            LeftOut::NoType => Self::NoType,
        }
    }
}

/// A tab as code. It has its secrets if they were asked for: it has no `Debug`.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CodeItem {
    pub text: String,
    /// What was hidden, by its name.
    pub hidden: Vec<String>,
    pub left_out: Vec<NotInCodeItem>,
}

fn not_code(problem: NotCode) -> CommandError {
    match problem {
        NotCode::Draft(problem) => not_copied(problem),
        NotCode::MethodAsAddress { method } => CommandError::MethodAsAddress { method },
    }
}

/// What a tab has as code that sends it, with what its folders give. What may be secret is only
/// in it with `secrets`: the person asked for it.
#[command]
pub async fn copy_as_code(
    draft: DraftItem,
    language: CodeLanguageItem,
    shell: ShellItem,
    secrets: bool,
    requests: State<'_, Requests>,
) -> CmdResult<CodeItem> {
    let (draft, given) = with_its_folders(draft, &requests).await?;
    blocking(move || {
        let language = language.read_by(shell);
        let code = copy(&draft, given, language, asked_for(secrets)).map_err(not_code)?;
        Ok(CodeItem {
            text: code.text,
            hidden: code.hidden,
            left_out: code.left_out.into_iter().map(Into::into).collect(),
        })
    })
    .await
}
