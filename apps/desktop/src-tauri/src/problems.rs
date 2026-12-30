//! A file that does not load and a setting it cannot have, as the page words them: typed
//! reasons with their values, never a sentence in English. What the system said
//! comes as its words (`detail`), shown as given.

use serde::Serialize;
use specta::Type;
use spelaionapi_core::collections::RequestProblem;
use spelaionapi_core::environments::EnvironmentProblem;
use spelaionapi_core::{FileProblem, ProblemReason, SettingProblem};

use crate::environments::ReferenceProblemItem;

/// Why a setting cannot have its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SettingProblemItem {
    InterfaceSize {
        found: u16,
    },
    FontSize {
        found: u16,
        min: u16,
        max: u16,
    },
    ResponseSize {
        found: u16,
        min: u16,
        max: u16,
    },
    NotProxyHost,
    NotProxyPort,
    NotProxyUser,
    /// The one at `number`, from 1.
    NotProxySkip {
        number: u32,
    },
    NotCommandId {
        command: String,
    },
    NotShortcut {
        command: String,
    },
}

impl From<&SettingProblem> for SettingProblemItem {
    fn from(problem: &SettingProblem) -> Self {
        match problem {
            SettingProblem::InterfaceSize { found } => Self::InterfaceSize { found: *found },
            SettingProblem::FontSize { found, min, max } => Self::FontSize {
                found: *found,
                min: *min,
                max: *max,
            },
            SettingProblem::ResponseSize { found, min, max } => Self::ResponseSize {
                found: *found,
                min: *min,
                max: *max,
            },
            SettingProblem::NotProxyHost => Self::NotProxyHost,
            SettingProblem::NotProxyPort => Self::NotProxyPort,
            SettingProblem::NotProxyUser => Self::NotProxyUser,
            SettingProblem::NotProxySkip { number } => Self::NotProxySkip {
                number: u32::try_from(*number).unwrap_or(u32::MAX),
            },
            SettingProblem::NotCommandId { command } => Self::NotCommandId {
                command: command.clone(),
            },
            SettingProblem::NotShortcut { command } => Self::NotShortcut {
                command: command.clone(),
            },
        }
    }
}

/// What a request's file or a folder's says that it cannot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RequestProblemItem {
    NotMethod,
    NotHeaderName,
    EmptyName,
    VariableInName,
    NoValue,
    Both { first: String, second: String },
    Neither { first: String, second: String },
    NotAddress,
    QueryInUrl,
    CredentialsInUrl,
    Braces,
    MadeUpInServer,
    NoPathValue { name: String },
    UnusedPathValue { name: String },
    LiteralSecret,
    NoTime,
    NotVariableName,
    VariableInCapture,
    NotPath,
    NoSuchFunction,
    NotCookieName,
    NotPattern,
    FileOutside,
    ReservedFile,
    NotInCollection,
    LinkedFolder,
    NameNotText,
    NotStatus,
    NotBesideExample,
    LargeExample,
}

impl From<&RequestProblem> for RequestProblemItem {
    fn from(problem: &RequestProblem) -> Self {
        match problem {
            RequestProblem::NotMethod => Self::NotMethod,
            RequestProblem::NotHeaderName => Self::NotHeaderName,
            RequestProblem::EmptyName => Self::EmptyName,
            RequestProblem::VariableInName => Self::VariableInName,
            RequestProblem::NoValue => Self::NoValue,
            RequestProblem::Both { first, second } => Self::Both {
                first: (*first).to_owned(),
                second: (*second).to_owned(),
            },
            RequestProblem::Neither { first, second } => Self::Neither {
                first: (*first).to_owned(),
                second: (*second).to_owned(),
            },
            RequestProblem::NotAddress => Self::NotAddress,
            RequestProblem::QueryInUrl => Self::QueryInUrl,
            RequestProblem::CredentialsInUrl => Self::CredentialsInUrl,
            RequestProblem::Braces => Self::Braces,
            RequestProblem::MadeUpInServer => Self::MadeUpInServer,
            RequestProblem::NoPathValue { name } => Self::NoPathValue { name: name.clone() },
            RequestProblem::UnusedPathValue { name } => {
                Self::UnusedPathValue { name: name.clone() }
            }
            RequestProblem::LiteralSecret => Self::LiteralSecret,
            RequestProblem::NoTime => Self::NoTime,
            RequestProblem::NotVariableName => Self::NotVariableName,
            RequestProblem::VariableInCapture => Self::VariableInCapture,
            RequestProblem::NotPath => Self::NotPath,
            RequestProblem::NoSuchFunction => Self::NoSuchFunction,
            RequestProblem::NotCookieName => Self::NotCookieName,
            RequestProblem::NotPattern => Self::NotPattern,
            RequestProblem::FileOutside => Self::FileOutside,
            RequestProblem::ReservedFile => Self::ReservedFile,
            RequestProblem::NotInCollection => Self::NotInCollection,
            RequestProblem::LinkedFolder => Self::LinkedFolder,
            RequestProblem::NameNotText => Self::NameNotText,
            RequestProblem::NotStatus => Self::NotStatus,
            RequestProblem::NotBesideExample => Self::NotBesideExample,
            RequestProblem::LargeExample => Self::LargeExample,
        }
    }
}

/// What an environment's file says that it cannot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EnvironmentProblemItem {
    NotVariableName,
    SameButCase,
    NotValue,
    Reference { problem: ReferenceProblemItem },
    NotReplaced,
    NotHost,
    NoFile,
    FileNotBeside,
    NotEachPersons,
    HalfIdentity,
    Unverified,
    ReservedFile,
    NameNotText,
    Link,
    Blank,
    NotPort,
    RunsAProgram,
}

impl From<&EnvironmentProblem> for EnvironmentProblemItem {
    fn from(problem: &EnvironmentProblem) -> Self {
        match problem {
            EnvironmentProblem::NotVariableName => Self::NotVariableName,
            EnvironmentProblem::SameButCase => Self::SameButCase,
            EnvironmentProblem::NotValue => Self::NotValue,
            EnvironmentProblem::Reference(problem) => Self::Reference {
                problem: (*problem).into(),
            },
            EnvironmentProblem::NotReplaced => Self::NotReplaced,
            EnvironmentProblem::NotHost => Self::NotHost,
            EnvironmentProblem::NoFile => Self::NoFile,
            EnvironmentProblem::FileOutside => Self::FileNotBeside,
            EnvironmentProblem::NotEachPersons => Self::NotEachPersons,
            EnvironmentProblem::HalfIdentity => Self::HalfIdentity,
            EnvironmentProblem::Unverified => Self::Unverified,
            EnvironmentProblem::ReservedFile => Self::ReservedFile,
            EnvironmentProblem::NameNotText => Self::NameNotText,
            EnvironmentProblem::Link => Self::Link,
            EnvironmentProblem::Blank => Self::Blank,
            EnvironmentProblem::NotPort => Self::NotPort,
            EnvironmentProblem::RunsAProgram => Self::RunsAProgram,
        }
    }
}

/// Why a file did not load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProblemReasonItem {
    CouldNotRead {
        detail: String,
    },
    UnknownField {
        field: String,
    },
    MissingField {
        field: String,
    },
    Syntax,
    WrongType,
    UnknownValue {
        expected: Vec<String>,
    },
    MissingSchemaVersion {
        expected: u32,
    },
    /// A version number as text: it is shown, never computed with, and an i64 does not cross
    /// to TypeScript as a number.
    NewerVersion {
        found: String,
        reads: u32,
    },
    WrongSchemaVersion {
        expected: u32,
        found: String,
    },
    Setting {
        field: String,
        problem: SettingProblemItem,
    },
    /// `field` is `null` when it is about the file itself.
    Request {
        field: Option<String>,
        problem: RequestProblemItem,
    },
    /// `field` is `null` when it is about the file itself.
    Environment {
        field: Option<String>,
        problem: EnvironmentProblemItem,
    },
    /// Of a file that the products share, in the words of the crate that reads it.
    Shared {
        detail: String,
    },
}

/// A file that does not load: the file, its line and column when known (from 1), and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct FileProblemItem {
    pub file: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub reason: ProblemReasonItem,
}

fn small(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

impl From<&FileProblem> for FileProblemItem {
    fn from(problem: &FileProblem) -> Self {
        let reason = match problem.reason.as_ref() {
            ProblemReason::CouldNotRead { detail } => ProblemReasonItem::CouldNotRead {
                detail: detail.clone(),
            },
            ProblemReason::UnknownField { field } => ProblemReasonItem::UnknownField {
                field: field.clone(),
            },
            ProblemReason::MissingField { field } => ProblemReasonItem::MissingField {
                field: field.clone(),
            },
            ProblemReason::Syntax => ProblemReasonItem::Syntax,
            ProblemReason::WrongType => ProblemReasonItem::WrongType,
            ProblemReason::UnknownValue { expected } => ProblemReasonItem::UnknownValue {
                expected: expected.clone(),
            },
            ProblemReason::MissingSchemaVersion { expected } => {
                ProblemReasonItem::MissingSchemaVersion {
                    expected: *expected,
                }
            }
            ProblemReason::NewerVersion { found, reads } => ProblemReasonItem::NewerVersion {
                found: found.to_string(),
                reads: *reads,
            },
            ProblemReason::WrongSchemaVersion { expected, found } => {
                ProblemReasonItem::WrongSchemaVersion {
                    expected: *expected,
                    found: found.to_string(),
                }
            }
            ProblemReason::Setting(invalid) => ProblemReasonItem::Setting {
                field: invalid.field.to_owned(),
                problem: (&invalid.problem).into(),
            },
            ProblemReason::Request(invalid) => ProblemReasonItem::Request {
                field: Some(invalid.field.clone()).filter(|field| !field.is_empty()),
                problem: (&invalid.problem).into(),
            },
            ProblemReason::Environment(invalid) => ProblemReasonItem::Environment {
                field: Some(invalid.field.clone()).filter(|field| !field.is_empty()),
                problem: (&invalid.problem).into(),
            },
            ProblemReason::Shared { detail } => ProblemReasonItem::Shared {
                detail: detail.clone(),
            },
        };
        Self {
            file: problem.file.display().to_string(),
            line: problem.line.map(small),
            column: problem.column.map(small),
            reason,
        }
    }
}
