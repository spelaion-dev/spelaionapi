//! Goes to a request, a folder or an environment by writing part of it. The core looks for it, in
//! what the tree of the side panel was last read with: nothing is read from the disk while
//! somebody types but which ones they used last.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_core::collections::Collections;
use spelaionapi_core::finder::{Finder, Found, LastUsed, Part, Place, Seen, Target};
use spelaionapi_core::folders::All;
use spelaionapi_core::personal_folder;
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::folders::folders;

/// `None` until the requests are read for the first time.
#[derive(Clone, Default)]
pub struct Finding {
    finder: Arc<Mutex<Option<Finder>>>,
}

impl Finding {
    fn finder(&self) -> MutexGuard<'_, Option<Finder>> {
        self.finder.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Goes on with the requests that the tree has now.
    pub(crate) fn heard(&self, requests: All<Collections>) {
        let Some(personal) = personal_folder() else {
            return;
        };
        match &mut *self.finder() {
            Some(finder) => finder.set_requests(requests),
            none @ None => *none = Some(Finder::new(&personal, requests)),
        }
    }
}

/// What can be gone to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum TargetItem {
    Request(String),
    Folder(String),
    Environment(String),
}

impl From<TargetItem> for Target {
    fn from(target: TargetItem) -> Self {
        match target {
            TargetItem::Request(id) => Self::Request(id),
            TargetItem::Folder(id) => Self::Folder(id),
            TargetItem::Environment(id) => Self::Environment(id),
        }
    }
}

impl From<Target> for TargetItem {
    fn from(target: Target) -> Self {
        match target {
            Target::Request(id) => Self::Request(id),
            Target::Folder(id) => Self::Folder(id),
            Target::Environment(id) => Self::Environment(id),
        }
    }
}

/// Where something is looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum FindInItem {
    /// In the name, the method, the address and the folders above.
    Names,
    /// In what requests and folders have written.
    Inside,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HitItem {
    pub target: TargetItem,
    pub name: String,
    /// The names of the folders that it is in, the outermost first.
    pub above: Vec<String>,
    /// Of a request that loads.
    pub method: Option<String>,
    pub address: Option<String>,
    /// Where it has what is looked for inside.
    pub place: Option<HitPlaceItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HitPlaceItem {
    pub part: HitPartItem,
    pub line: String,
    /// How many places more of the same request have it.
    pub others: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum HitPartItem {
    Address,
    Parameter,
    Header,
    Auth,
    Body,
    BodyFile,
    Description,
}

/// The best that were found, the first ones first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HitsItem {
    pub first: Vec<HitItem>,
    /// With those that are not in `first`.
    pub total: u32,
}

impl From<Part> for HitPartItem {
    fn from(part: Part) -> Self {
        match part {
            Part::Address => Self::Address,
            Part::Parameter => Self::Parameter,
            Part::Header => Self::Header,
            Part::Auth => Self::Auth,
            Part::Body => Self::Body,
            Part::BodyFile => Self::BodyFile,
            Part::Description => Self::Description,
        }
    }
}

fn count(many: usize) -> u32 {
    u32::try_from(many).unwrap_or(u32::MAX)
}

fn item(seen: Seen, place: Option<Place>) -> HitItem {
    let (method, address) = seen
        .sends
        .map(|sends| (sends.method, sends.address))
        .unzip();
    HitItem {
        target: seen.target.into(),
        name: seen.name,
        above: seen.above,
        method,
        address,
        place: place.map(|place| HitPlaceItem {
            part: place.part.into(),
            line: place.line,
            others: count(place.others),
        }),
    }
}

fn items<T>(found: Found<T>, item: impl Fn(T) -> HitItem) -> HitsItem {
    HitsItem {
        total: count(found.total),
        first: found.first.into_iter().map(item).collect(),
    }
}

fn last_used() -> CmdResult<LastUsed> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    Ok(LastUsed::new(&personal))
}

/// Gets ready to find: reads the environments, and the requests if nobody did.
#[command]
pub async fn open_finder(finding: State<'_, Finding>) -> CmdResult<()> {
    let finding = finding.inner().clone();
    blocking(move || {
        let folders = folders()?;
        let environments = folders.load_environments();
        if finding.finder().is_none() {
            finding.heard(folders.load_requests());
        }
        if let Some(finder) = &mut *finding.finder() {
            finder.set_environments(&environments);
        }
        Ok(())
    })
    .await
}

/// What has `text`, the last ones that the person used first.
#[command]
pub async fn find(
    text: String,
    look_in: FindInItem,
    finding: State<'_, Finding>,
) -> CmdResult<HitsItem> {
    let finding = finding.inner().clone();
    blocking(move || {
        let used = last_used()?.read();
        let finder = finding.finder();
        let Some(finder) = &*finder else {
            return Ok(HitsItem {
                first: Vec::new(),
                total: 0,
            });
        };
        Ok(match look_in {
            FindInItem::Names => items(finder.by_name(&text, &used), |seen| item(seen, None)),
            FindInItem::Inside => items(finder.inside(&text, &used), |(seen, place)| {
                item(seen, Some(place))
            }),
        })
    })
    .await
}

/// The person uses it now: it goes before the others the next time.
#[command]
pub async fn mark_used(target: TargetItem) -> CmdResult<()> {
    blocking(move || {
        let added = last_used()?.add(target.into());
        added.map_err(|error| CommandError::NotSaved {
            detail: error.to_string(),
        })
    })
    .await
}
