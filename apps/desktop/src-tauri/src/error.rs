//! What a command answers when it fails, generated to TypeScript like everything else that
//! crosses to the page. What the page must tell apart is a variant, never a message to search
//! in; its text comes from the page's translations. A `detail` is what the system said.

use serde::Serialize;

use crate::problems::{FileProblemItem, SettingProblemItem};

/// What every command returns.
pub type CmdResult<T> = Result<T, CommandError>;

/// Why a command failed. `kind` tells the variants apart on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type, thiserror::Error)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CommandError {
    /// The command panicked: a bug. The page shows it as an internal error, and the app goes on
    /// answering every command, this one included.
    #[error("internal error in the command {command}")]
    Internal {
        /// The command's name, as the page invoked it (`get_settings`).
        command: String,
    },
    /// There is no personal folder: neither `SPELAION_USER_DIR` nor the system says where it
    /// is (no `APPDATA` on Windows, no home folder elsewhere).
    #[error("the personal folder could not be found")]
    NoPersonalFolder,
    /// The settings' file does not load, so it is not rewritten: where, and why, typed.
    #[error("its file does not load: {}", problem.file)]
    DoesNotLoad { problem: FileProblemItem },
    /// A setting the core does not take: which one (`editor.font_size`) and why, typed. The
    /// file is as it was.
    #[error("`{field}`: {reason:?}")]
    InvalidSetting {
        field: String,
        reason: SettingProblemItem,
    },
    /// It was not saved: what the system said. The file is as it was.
    #[error("not saved: {detail}")]
    NotSaved { detail: String },
    /// The system refused something of the window: what it said.
    #[error("the window did not change: {detail}")]
    Window { detail: String },
}
