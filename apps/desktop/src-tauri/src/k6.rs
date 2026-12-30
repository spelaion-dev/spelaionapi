//! A collection as a script for k6, to be copied. The core writes it, with no secret in it: it is
//! never run here.

use serde::Serialize;
use specta::Type;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::code::{NotInScript, NotWritten, Runs, copy_as_k6 as copy, requests_in};
use spelaionapi_core::environments::NotSent;
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::blocking;
use crate::environments::opened;
use crate::error::{CmdResult, CommandError};
use crate::folders::{Reviews, folders, trusted};
use crate::problems::FileProblemItem;

/// Why a request is not in the script.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NotWrittenItem {
    DoesNotLoad {
        problem: FileProblemItem,
    },
    NotSent {
        error: CommandError,
    },
    Secret {
        names: Vec<String>,
    },
    /// With its `$`.
    MadeUp {
        name: String,
    },
    SignedForAws,
    GraphQl,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LeftOutOfScriptItem {
    /// Where it is, from the folder that is copied: `Orders / Search`.
    pub name: String,
    pub why: NotWrittenItem,
}

/// Something of the environment that k6 does not send with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum NotInScriptItem {
    Tunnel,
    Tls,
}

impl From<NotInScript> for NotInScriptItem {
    fn from(what: NotInScript) -> Self {
        match what {
            NotInScript::Tunnel => Self::Tunnel,
            NotInScript::Tls => Self::Tls,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ScriptItem {
    /// Empty when no request can be in it.
    pub text: String,
    /// How many requests each time sends.
    pub requests: u32,
    /// Who they go to: `https://api.test`.
    pub servers: Vec<String>,
    /// What k6 reads from its environment, by its name there.
    pub asked: Vec<String>,
    pub left_out: Vec<LeftOutOfScriptItem>,
    pub not_in_it: Vec<NotInScriptItem>,
}

/// The requests of the folder `folder`, and of all that is in it, as a script that sends them
/// `times` times, for `seconds` at most, to where `environment` says.
#[command]
pub async fn copy_as_k6(
    folder: String,
    times: u32,
    seconds: u32,
    environment: Option<String>,
    reviews: State<'_, Reviews>,
) -> CmdResult<ScriptItem> {
    let reviews = reviews.inner().clone();
    blocking(move || {
        let environment = opened(environment.as_deref())?;
        let requests = requests_in(&folders()?, &folder, environment.as_ref(), &trusted()?)
            .ok_or(CommandError::NoFolder { id: folder })?;
        let script = copy(requests, Runs { times, seconds }, &SecretSources::system());
        let mut left_out = Vec::new();
        for (name, why) in script.left_out {
            let why = match why {
                NotWritten::DoesNotLoad(problem) => NotWrittenItem::DoesNotLoad {
                    problem: (&problem).into(),
                },
                // It is of the folder, and not of one request: it is reviewed first.
                NotWritten::NotSent(error @ NotSent::NotTrusted(_)) => {
                    return Err(reviews.refused(error));
                }
                NotWritten::NotSent(error) => NotWrittenItem::NotSent {
                    error: error.into(),
                },
                NotWritten::Secret { names } => NotWrittenItem::Secret { names },
                NotWritten::MadeUp { name } => NotWrittenItem::MadeUp { name },
                NotWritten::SignedForAws => NotWrittenItem::SignedForAws,
                NotWritten::GraphQl => NotWrittenItem::GraphQl,
            };
            left_out.push(LeftOutOfScriptItem { name, why });
        }
        Ok(ScriptItem {
            text: script.text,
            requests: script.requests.try_into().unwrap_or(u32::MAX),
            servers: script.servers,
            asked: script.asked,
            left_out,
            not_in_it: script.not_in_it.into_iter().map(Into::into).collect(),
        })
    })
    .await
}
