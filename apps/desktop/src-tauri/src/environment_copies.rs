//! The environments beside each other, and a copy of one. The core says what each one has, never
//! what a secret is worth, and makes the copy: its secrets go with it only when the person says so.

use std::collections::BTreeMap;

use serde::Serialize;
use specta::Type;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::environments::{Cell, Column, SecretsInCopy, SecretsToCopy};
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::blocking;
use crate::environments::WorthItem;
use crate::error::CmdResult;
use crate::folders::folders;
use crate::sends::Sends;

/// What an environment has for a variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EnvironmentCellItem {
    /// A text, as it can be shown.
    Worth {
        worth: WorthItem,
    },
    /// Its secret is where the file says.
    Kept,
    /// Nothing is there.
    Missing,
    /// The person types it before each send.
    Asked,
    /// A program gives it, and is not started to look.
    Elsewhere {
        reference: String,
    },
    NotKnown {
        detail: String,
    },
}

impl From<Cell> for EnvironmentCellItem {
    fn from(cell: Cell) -> Self {
        match cell {
            Cell::Worth(shown) => Self::Worth {
                worth: shown.into(),
            },
            Cell::Kept => Self::Kept,
            Cell::Missing => Self::Missing,
            Cell::Asked => Self::Asked,
            Cell::Elsewhere { reference } => Self::Elsewhere { reference },
            Cell::NotKnown(detail) => Self::NotKnown { detail },
        }
    }
}

/// An environment beside others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentColumnItem {
    /// The environment's.
    pub id: String,
    /// By the variable's name. One that is not here is not in its file.
    pub cells: BTreeMap<String, EnvironmentCellItem>,
}

impl From<Column> for EnvironmentColumnItem {
    fn from(column: Column) -> Self {
        let cells = column.cells.into_iter();
        Self {
            id: column.id,
            cells: cells.map(|(name, cell)| (name, cell.into())).collect(),
        }
    }
}

/// What each of the environments `ids` has, in that order. One that is not there any more, or
/// does not load, is left out. It says whether a secret is there, and never the secret.
#[command]
pub async fn environments_side_by_side(ids: Vec<String>) -> CmdResult<Vec<EnvironmentColumnItem>> {
    blocking(move || {
        let columns = folders()?.environments_side_by_side(&ids, &SecretSources::system());
        Ok(columns.into_iter().map(Into::into).collect())
    })
    .await
}

/// The variables of an environment that have a secret which a copy could take with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SecretsToCopyItem {
    /// In the keychain, for them alone.
    pub kept: Vec<String>,
    /// Written in its file: the copy's would have them in clear too.
    pub written: Vec<String>,
}

impl From<SecretsToCopy> for SecretsToCopyItem {
    fn from(SecretsToCopy { kept, written }: SecretsToCopy) -> Self {
        Self { kept, written }
    }
}

/// What the person is asked about before the environment `id` is copied: names, and no secret.
#[command]
pub async fn secrets_to_copy(id: String) -> CmdResult<SecretsToCopyItem> {
    blocking(move || {
        let keychain = SecretSources::system().keychain;
        Ok(folders()?.secrets_to_copy(&id, keychain.as_ref())?.into())
    })
    .await
}

/// Makes a copy of the environment `id` in its own folder, called `name`, and answers with its id.
/// Its secrets go too only with `with_secrets`: the person was asked.
#[command]
pub async fn duplicate_environment(
    id: String,
    name: String,
    with_secrets: bool,
    sends: State<'_, Sends>,
) -> CmdResult<String> {
    let client = sends.client().clone();
    let secrets = if with_secrets {
        SecretsInCopy::Copied
    } else {
        SecretsInCopy::Left
    };
    blocking(move || {
        let keychain = SecretSources::system().keychain;
        let keychain = keychain.as_ref();
        Ok(folders()?.duplicate_environment(&id, &name, secrets, keychain, &client)?)
    })
    .await
}
