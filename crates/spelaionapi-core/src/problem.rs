//! A file that does not load: which one, where in it, and why, typed so that the window words it
//! in its own language. After SpelaionSSH's `spelaionssh-config` (`a854f14`).

use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::settings::InvalidSetting;

/// Why a file did not load. What the system or the TOML reader said stays in their words
/// (`detail`); the rest is a variant with its values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProblemReason {
    #[error("it could not be read: {detail}")]
    CouldNotRead { detail: String },
    #[error("`{field}` is not a field of this file")]
    UnknownField { field: String },
    #[error("the field `{field}` is missing")]
    MissingField { field: String },
    /// A syntax error, or a value of the wrong type.
    #[error("{detail}")]
    Toml { detail: String },
    #[error("`schema_version` is missing: write `schema_version = {expected}`")]
    MissingSchemaVersion { expected: u32 },
    /// It is refused, and never rewritten.
    #[error(
        "a newer version of SpelaionAPI wrote it (schema_version {found}); this one reads {reads}"
    )]
    NewerVersion { found: i64, reads: u32 },
    #[error("`schema_version` is {expected}, not {found}")]
    WrongSchemaVersion { expected: u32, found: i64 },
    #[error("{0}")]
    Setting(InvalidSetting),
}

/// A problem in one file. It never holds a line of the file: what is written in one may be a
/// secret in the wrong place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileProblem {
    pub file: PathBuf,
    /// 1-based, when known.
    pub line: Option<usize>,
    /// 1-based, in characters, when known.
    pub column: Option<usize>,
    /// Boxed so that a `Result` that carries a problem stays small.
    pub reason: Box<ProblemReason>,
}

impl FileProblem {
    pub(crate) fn new(file: &Path, reason: ProblemReason) -> Self {
        Self {
            file: file.to_path_buf(),
            line: None,
            column: None,
            reason: Box::new(reason),
        }
    }

    pub(crate) fn unreadable(file: &Path, error: &std::io::Error) -> Self {
        Self::new(
            file,
            ProblemReason::CouldNotRead {
                detail: error.to_string(),
            },
        )
    }

    /// A TOML error, from its message and its position only: never the error's own display,
    /// which quotes the file's line.
    pub(crate) fn from_toml(file: &Path, text: &str, error: &toml::de::Error) -> Self {
        let mut problem = Self::new(file, toml_reason(error.message().trim_end()));
        if let Some(Range { start, .. }) = error.span() {
            let before = text.get(..start.min(text.len())).unwrap_or(text);
            problem.line = Some(before.matches('\n').count() + 1);
            problem.column = Some(before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1);
        }
        problem
    }
}

/// What a TOML error says, typed where serde words it the same every time: "unknown field
/// `x`, expected …" and "missing field `x`".
fn toml_reason(message: &str) -> ProblemReason {
    let field = |prefix: &str| {
        let rest = message.strip_prefix(prefix)?.strip_prefix('`')?;
        let (name, _) = rest.split_once('`')?;
        Some(name.to_owned())
    };
    if let Some(field) = field("unknown field ") {
        ProblemReason::UnknownField { field }
    } else if let Some(field) = field("missing field ") {
        ProblemReason::MissingField { field }
    } else {
        ProblemReason::Toml {
            detail: message.to_owned(),
        }
    }
}

impl std::fmt::Display for FileProblem {
    /// `<file>:<line>:<column>: <reason>`, as compilers write it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.file.display())?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
            if let Some(column) = self.column {
                write!(f, ":{column}")?;
            }
        }
        write!(f, ": {}", self.reason)
    }
}

impl std::error::Error for FileProblem {}
