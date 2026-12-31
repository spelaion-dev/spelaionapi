//! What agents may use, in Settings: what the core says that there is and that they have, and each
//! change that the person makes. The core looks at each one again and writes the file; that an
//! environment is guarded is known here only by its no.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_core::agents::{
    AgentsIn, CollectionForAgents, EnvironmentForAgents, ForAgents, NotGiven, PlaceForAgents,
    WrittenAccess, for_agents, forget_access, give_access, take_access,
};
use spelaionapi_core::folders::TeamFolder;
use spelaionapi_core::personal_folder;
use spelaionapi_desktop_macros::command;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::problems::FileProblemItem;

/// What agents can do in an environment, once they are let.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AgentsInItem {
    Read,
    NoHosts,
    AsksFirst,
    DoesNotLoad,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentForAgentsItem {
    /// Among all.
    pub id: String,
    pub name: String,
    /// It is the person's own.
    pub is_persons: bool,
    pub agents: AgentsInItem,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CollectionForAgentsItem {
    /// Among all.
    pub id: String,
    pub name: String,
    /// The ids of the environments that agents may use it in.
    pub given: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaceForAgentsItem {
    /// The team's folder. `null`: the person's own.
    pub id: Option<String>,
    pub team: Option<String>,
    pub collections: Vec<CollectionForAgentsItem>,
    pub environments: Vec<EnvironmentForAgentsItem>,
}

/// Access as it is written in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WrittenAccessItem {
    pub folder: Option<String>,
    pub collection: String,
    pub environment: String,
    pub own_environment: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ForAgentsItem {
    pub places: Vec<PlaceForAgentsItem>,
    /// What is of nothing that is there now.
    pub of_nothing: Vec<WrittenAccessItem>,
}

impl From<EnvironmentForAgents> for EnvironmentForAgentsItem {
    fn from(environment: EnvironmentForAgents) -> Self {
        Self {
            id: environment.id,
            name: environment.name,
            is_persons: environment.is_persons,
            agents: match environment.agents {
                AgentsIn::Read => AgentsInItem::Read,
                AgentsIn::NoHosts => AgentsInItem::NoHosts,
                AgentsIn::AsksFirst => AgentsInItem::AsksFirst,
                AgentsIn::DoesNotLoad => AgentsInItem::DoesNotLoad,
            },
        }
    }
}

impl From<CollectionForAgents> for CollectionForAgentsItem {
    fn from(collection: CollectionForAgents) -> Self {
        Self {
            id: collection.id,
            name: collection.name,
            given: collection.given,
        }
    }
}

impl From<PlaceForAgents> for PlaceForAgentsItem {
    fn from(place: PlaceForAgents) -> Self {
        Self {
            id: place.team.as_ref().map(TeamFolder::id),
            team: place.team.as_ref().map(TeamFolder::name),
            collections: place.collections.into_iter().map(Into::into).collect(),
            environments: place.environments.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<WrittenAccess> for WrittenAccessItem {
    fn from(written: WrittenAccess) -> Self {
        Self {
            // It was text, in the file.
            folder: written
                .folder
                .map(|folder| folder.to_string_lossy().into_owned()),
            collection: written.collection,
            environment: written.environment,
            own_environment: written.own_environment,
        }
    }
}

impl From<WrittenAccessItem> for WrittenAccess {
    fn from(written: WrittenAccessItem) -> Self {
        Self {
            folder: written.folder.map(PathBuf::from),
            collection: written.collection,
            environment: written.environment,
            own_environment: written.own_environment,
        }
    }
}

impl From<ForAgents> for ForAgentsItem {
    fn from(all: ForAgents) -> Self {
        Self {
            places: all.places.into_iter().map(Into::into).collect(),
            of_nothing: all.of_nothing.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<NotGiven> for CommandError {
    fn from(error: NotGiven) -> Self {
        match error {
            NotGiven::NotThere => Self::NotThereForAgents,
            NotGiven::Guarded => Self::GuardedFromAgents,
            NotGiven::DoesNotLoad(problem) => Self::AccessDoesNotLoad {
                problem: (&problem).into(),
            },
            NotGiven::Io { .. } | NotGiven::WouldNotReadBack { .. } => Self::NotSaved {
                detail: error.to_string(),
            },
        }
    }
}

fn personal() -> CmdResult<PathBuf> {
    personal_folder().ok_or(CommandError::NoPersonalFolder)
}

/// What agents may use now, and what they may be let use.
#[command]
pub async fn agents_access() -> CmdResult<ForAgentsItem> {
    let personal = personal()?;
    blocking(move || {
        let all = for_agents(&personal).map_err(|problem| CommandError::AccessDoesNotLoad {
            problem: FileProblemItem::from(&problem),
        })?;
        Ok(all.into())
    })
    .await
}

/// Lets agents use a collection in an environment. `was_asked`: the person said yes to that, once it
/// was refused because the environment is guarded.
#[command]
pub async fn give_agents_access(
    collection: String,
    environment: String,
    was_asked: bool,
) -> CmdResult<()> {
    let personal = personal()?;
    blocking(move || {
        Ok(give_access(
            &personal,
            &collection,
            &environment,
            was_asked,
        )?)
    })
    .await
}

/// Takes it back. It counts at once.
#[command]
pub async fn take_agents_access(collection: String, environment: String) -> CmdResult<()> {
    let personal = personal()?;
    blocking(move || Ok(take_access(&personal, &collection, &environment)?)).await
}

/// Takes out what is written and is of nothing that is there.
#[command]
pub async fn forget_agents_access(written: WrittenAccessItem) -> CmdResult<()> {
    let personal = personal()?;
    blocking(move || Ok(forget_access(&personal, &written.into())?)).await
}
