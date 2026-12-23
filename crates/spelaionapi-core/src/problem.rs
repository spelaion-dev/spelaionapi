//! A file that does not load: which one, where in it, and why, typed so that the window words it
//! in its own language. After SpelaionSSH's `spelaionssh-config` (`a854f14`).

use std::ops::Range;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use toml_edit::Document;

use crate::collections::InvalidRequest;
use crate::environments::InvalidEnvironment;
use crate::settings::InvalidSetting;

/// Why a file did not load. What the system said stays in its words (`detail`); the rest is a
/// variant with its values. What the TOML reader said is never kept: it quotes the file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProblemReason {
    #[error("it could not be read: {detail}")]
    CouldNotRead { detail: String },
    #[error("`{field}` is not a field of this file")]
    UnknownField { field: String },
    #[error("the field `{field}` is missing")]
    MissingField { field: String },
    #[error("it is not written as TOML there")]
    Syntax,
    /// A text where a number goes, for one, or a number out of what the field can hold.
    #[error("the value is not of the kind this field takes")]
    WrongType,
    #[error("the value is not one of: {}", expected.join(", "))]
    UnknownValue { expected: Vec<String> },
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
    /// In a request or in a `_folder.toml`.
    #[error("{0}")]
    Request(InvalidRequest),
    #[error("{0}")]
    Environment(InvalidEnvironment),
    /// What the shared crate says of one of the shared files, in its words. They repeat no value.
    #[error("{detail}")]
    Shared { detail: String },
}

/// A problem in one file. It never holds a line of the file nor a text written as a value: what
/// is written in one may be a secret in the wrong place.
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
        let reason = toml_reason(error.message().trim_end());
        Self::at(file, text, error.span(), reason)
    }

    /// A problem at `span` of the file's text.
    pub(crate) fn at(
        file: &Path,
        text: &str,
        span: Option<Range<usize>>,
        reason: ProblemReason,
    ) -> Self {
        let mut problem = Self::new(file, reason);
        if let Some(Range { start, .. }) = span {
            let before = text.get(..start.min(text.len())).unwrap_or(text);
            problem.line = Some(before.matches('\n').count() + 1);
            problem.column = Some(before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1);
        }
        problem
    }
}

/// Of a file that the products share.
impl From<spelaion_files::FileProblem> for FileProblem {
    fn from(problem: spelaion_files::FileProblem) -> Self {
        use spelaion_files::ProblemReason as Theirs;
        let in_its_words = || ProblemReason::Shared {
            detail: problem.message.clone(),
        };
        let reason = match problem.reason.as_ref().clone() {
            Theirs::CouldNotRead { detail } | Theirs::FolderCouldNotRead { detail } => {
                ProblemReason::CouldNotRead { detail }
            }
            Theirs::UnknownField { field } => ProblemReason::UnknownField { field },
            Theirs::MissingField { field } => ProblemReason::MissingField { field },
            Theirs::MissingSchemaVersion { expected } => {
                ProblemReason::MissingSchemaVersion { expected }
            }
            Theirs::NewerVersion { found, reads } => ProblemReason::NewerVersion { found, reads },
            Theirs::WrongSchemaVersion {
                expected,
                found: Some(found),
            } => ProblemReason::WrongSchemaVersion { expected, found },
            Theirs::WrongSchemaVersion { found: None, .. }
            | Theirs::NameNotText
            | Theirs::Toml { .. }
            | Theirs::Other { .. } => in_its_words(),
        };
        Self {
            file: problem.file.clone(),
            line: problem.line,
            column: problem.column,
            reason: Box::new(reason),
        }
    }
}

/// Whether the file is of the version `reads`. It is asked before anything else: a newer file is
/// said to be newer, not to have unknown fields.
pub(crate) fn check_version(file: &Path, text: &str, reads: u32) -> Result<(), FileProblem> {
    #[derive(Deserialize)]
    struct Version {
        schema_version: Option<i64>,
    }
    let version: Version =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    let reason = match version.schema_version {
        Some(found) if found == i64::from(reads) => return Ok(()),
        Some(found) if found > i64::from(reads) => ProblemReason::NewerVersion { found, reads },
        Some(found) => ProblemReason::WrongSchemaVersion {
            expected: reads,
            found,
        },
        None => {
            let reason = ProblemReason::MissingSchemaVersion { expected: reads };
            return Err(FileProblem::new(file, reason));
        }
    };
    let document = Document::parse(text).ok();
    let at = document.and_then(|document| document.get("schema_version")?.span());
    Err(FileProblem::at(file, text, at, reason))
}

/// What a TOML error says, typed by how serde starts it: "unknown field `x`, expected …",
/// "missing field `x`", "unknown variant `x`, expected one of `a`, `b`", "invalid type: string
/// "x", expected u16". Any other is the TOML reader's own, about how the file is written. The
/// value in the message never leaves here.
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
    } else if message.starts_with("unknown variant ") {
        // After the last "expected": the value comes before it and may say anything.
        let (_, expected) = message.rsplit_once(", expected ").unwrap_or_default();
        ProblemReason::UnknownValue {
            expected: expected
                .split('`')
                .skip(1)
                .step_by(2)
                .map(str::to_owned)
                .collect(),
        }
    } else if ["invalid type: ", "invalid value: ", "invalid length "]
        .iter()
        .any(|start| message.starts_with(start))
    {
        ProblemReason::WrongType
    } else {
        ProblemReason::Syntax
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
