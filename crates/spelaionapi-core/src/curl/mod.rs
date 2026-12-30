//! Requests as cURL commands: one that is pasted, and a tab copied as one. A command is read as
//! text: it is never run, and no file that it names is opened.
//!
//! - `words`: a command's words, as each shell reads them, and how each one is told a word.
//! - `many`: the commands of a text that has several.
//! - `options`: the options cURL has.
//! - `reading`: what the options ask for, and what there is no place for here.
//! - `writing`: a request as a command.
//!
//! What a copy has, and what is hidden from it, is `crate::copied`'s.

mod many;
mod options;
mod reading;
mod words;
mod writing;

pub(crate) use many::{InAText, commands_in};
pub(crate) use reading::sent;
pub use reading::{LeftOut, NotCurl, Pasted, Why, read_curl};
pub(crate) use words::write as write_command;
pub use writing::copy_as_curl;

pub use crate::copied::{Copied, Secrets};

/// Who reads a command: each one has quotes of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// And any other of its kind: `sh`, `zsh`.
    Bash,
    PowerShell,
    /// Windows' `cmd.exe`.
    Cmd,
}

impl Shell {
    pub const ALL: [Self; 3] = [Self::Bash, Self::PowerShell, Self::Cmd];
}
