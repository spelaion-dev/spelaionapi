//! What a command answers when it fails, generated to TypeScript like everything else that
//! crosses to the page. What the page must tell apart is a variant, never a message to search
//! in; its text comes from the page's translations. A `detail` is what the system said.

use serde::Serialize;

use crate::agents::ClientFileProblemItem;
use crate::answers::{NotFormattedItem, NotShownItem, SearchProblemItem};
use crate::cookies::{CookieProblemItem, KeptProblemItem};
use crate::curl::NotCurlItem;
use crate::environments::{NotInEnvironmentItem, SecretProblemItem};
use crate::folders::FolderProblemItem;
use crate::history::HistoryProblemItem;
use crate::paths::PathProblemItem;
use crate::postman::NotPostmanItem;
use crate::problems::{FileProblemItem, SettingProblemItem};
use crate::profiles::UsedByItem;
use crate::requests::SaveProblemItem;
use crate::sends::DraftProblemItem;
use crate::tables::NoTableItem;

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
    /// The tabs that were open could not be read: what the system said. Their file is as it was.
    #[error("the open tabs were not read: {detail}")]
    TabsNotRead { detail: String },
    /// The system gave no file of its own, but something else: what was said of it.
    #[error("no file was chosen: {detail}")]
    NotChosen { detail: String },
    /// A request that cannot be sent as it is written. Nothing was sent.
    #[error("the request cannot be sent as it is written")]
    NotSent { problem: DraftProblemItem },
    /// A request that is not copied for HTTPie, which would take its method for the address.
    #[error("HTTPie would read the method {method} as the address")]
    MethodAsAddress { method: String },
    /// A request or a folder that was not saved, renamed, moved…: why. Its file is as it was.
    #[error("not saved: {problem:?}")]
    Request { problem: Box<SaveProblemItem> },
    /// A folder above the request does not load: what it gives is not known. Nothing was sent.
    #[error("a folder does not load: {}", problem.file)]
    FolderDoesNotLoad { problem: FileProblemItem },
    /// The folder that the request is in is not there. Nothing was sent.
    #[error("there is no folder {id}")]
    NoFolder { id: String },
    /// A request that cannot be sent in its environment. Nothing was sent.
    #[error("the request cannot be sent in its environment: {problem:?}")]
    NotInEnvironment { problem: Box<NotInEnvironmentItem> },
    /// Something of a team that it uses is not as the person trusted it. Nothing was sent.
    #[error("something of the team's folder {folder} has to be reviewed first")]
    NotTrusted {
        /// Where it is.
        folder: String,
        /// The number of its review, for `read_review`.
        review: u32,
    },
    /// What the person trusts could not be read or kept.
    #[error("what is trusted: {detail}")]
    Trust { detail: String },
    /// Of a team, opened or closed.
    #[error("the team's folder: {problem:?}")]
    Folder { problem: FolderProblemItem },
    /// The environment is not there. Nothing was sent.
    #[error("there is no environment {id}")]
    NoEnvironment { id: String },
    /// The environment does not load, or the types that say what it asks. Nothing was sent.
    #[error("the environment does not load: {}", problem.file)]
    EnvironmentDoesNotLoad { problem: FileProblemItem },
    /// The environment is not saved: its file and the keychain are as they were.
    #[error("the environment's secrets were not kept: {problem:?}")]
    SecretsNotKept { problem: SecretProblemItem },
    /// Nor is it deleted.
    #[error("the environment's secrets were not deleted: {problem:?}")]
    SecretsNotForgotten { problem: SecretProblemItem },
    /// A network profile that was not changed: its file is as it was, and its passwords in the
    /// keychain may not be.
    #[error("{error}; and its passwords were not put back: {problem:?}")]
    PasswordsNotPutBack {
        /// Why it was not changed.
        error: Box<CommandError>,
        problem: SecretProblemItem,
    },
    /// The network profile is not deleted: these environments go through it.
    #[error("environments go through the network profile {name}")]
    ProfileInUse { name: String, by: Vec<UsedByItem> },
    /// Nor is it copied.
    #[error("the environment was not copied: {problem:?}")]
    KeychainDidNotAnswer { problem: SecretProblemItem },
    /// What agents may use is not known, so they may use nothing, or it was not changed: a file
    /// does not load.
    #[error("what agents may use does not load: {}", problem.file)]
    AccessDoesNotLoad { problem: FileProblemItem },
    /// Agents were let use nothing: the collection or the environment is not there any more.
    #[error("the collection or the environment is not there any more")]
    NotThereForAgents,
    /// Nor here, until the person is asked: the environment asks before a send.
    #[error("the environment asks before a send")]
    GuardedFromAgents,
    /// Nothing waits for that answer: it was given, or its tab let it go. Nothing was sent.
    #[error("nothing was asked")]
    NotAsked,
    /// The history could not be read or written.
    #[error("the history: {problem:?}")]
    History { problem: HistoryProblemItem },
    /// What agents asked for could not be read.
    #[error("the audit: {problem:?}")]
    Audit { problem: HistoryProblemItem },
    /// The file of a program that runs an agent is as it was.
    #[error("the client is not set up: {problem:?}")]
    ClientFile { problem: ClientFileProblemItem },
    /// A cookie that the person wrote is not kept. The others are as they were.
    #[error("the cookie is not kept: {problem:?}")]
    Cookie { problem: CookieProblemItem },
    /// The cookies of an environment are not kept after closing the app.
    #[error("the kept cookies: {problem:?}")]
    CookiesNotKept { problem: KeptProblemItem },
    /// What was kept of them could not be deleted, nor was their environment, if that was asked.
    #[error("the cookies are still kept: {problem:?}")]
    CookiesStillKept { problem: KeptProblemItem },
    /// What was pasted is no cURL command that a request can be made of.
    #[error("it is no cURL command: {problem:?}")]
    NotCurl { problem: NotCurlItem },
    /// A file is not one that can be imported. Nothing was written.
    #[error("{file}: {problem:?}")]
    NotPostman {
        file: String,
        problem: NotPostmanItem,
    },
    /// What the page showed is no longer here: another was read, or it was written.
    #[error("nothing was read to be imported")]
    NothingRead,
    /// The send has no whole answer: it has not ended, it failed, or it was let go.
    #[error("there is no answer")]
    NoAnswer,
    #[error("the search cannot be made")]
    NotSearched { problem: SearchProblemItem },
    /// A path finds nothing that can be shown in the answer: why.
    #[error("the path was not followed: {problem:?}")]
    NoPath { problem: PathProblemItem },
    /// The answer, or what a path finds in it, is not shown as a table: why.
    #[error("there is no table: {problem:?}")]
    NoTable { problem: NoTableItem },
    /// The answer cannot be laid out to be read. It is still there as it came.
    #[error("the answer is not laid out: {problem:?}")]
    NotFormatted { problem: NotFormattedItem },
    /// The answer's picture cannot be drawn. It can still be saved.
    #[error("the picture is not shown: {problem:?}")]
    NotShown { problem: NotShownItem },
    /// The body could not be read from where it is kept: what the system said.
    #[error("the answer could not be read: {detail}")]
    NotRead { detail: String },
    /// The system refused something of the window: what it said.
    #[error("the window did not change: {detail}")]
    Window { detail: String },
    /// Looking for an update failed (no connection, GitHub did not answer): why.
    #[error("could not look for an update: {detail}")]
    UpdateCheckFailed { detail: String },
    /// The update to install is not the one the last check offered. Nothing was installed.
    #[error("that update is no longer the one offered")]
    UpdateGone,
    /// Another copy of the app runs, and installing the update would close it without asking.
    /// Nothing was installed.
    #[error("another SpelaionAPI is open")]
    UpdateNotAlone,
    /// The update arrived and is not what SpelaionAPI's key signed for that version: it may have
    /// been tampered with. Nothing was installed.
    #[error("the update to {version} was refused: {detail}")]
    UpdateRefused { version: String, detail: String },
    /// The update could not be downloaded or installed: why.
    #[error("the update was not installed: {detail}")]
    UpdateFailed { detail: String },
}
