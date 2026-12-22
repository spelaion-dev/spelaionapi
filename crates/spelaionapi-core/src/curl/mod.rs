//! Requests as cURL commands: one that is pasted, and a tab copied as one. A command is read as
//! text: it is never run, and no file that it names is opened.
//!
//! - `words`: a command's words, as each shell reads them, and how each one is told a word.
//! - `options`: the options cURL has.
//! - `reading`: what the options ask for, and what there is no place for here.
//! - `writing`: a request as a command.
//!
//! What is hidden from a copy is `crate::secrets`'s.

mod options;
mod reading;
mod words;
mod writing;

pub use reading::{LeftOut, NotCurl, Pasted, Why, read_curl};
pub use writing::{Copied, Secrets, copy_as_curl};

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
