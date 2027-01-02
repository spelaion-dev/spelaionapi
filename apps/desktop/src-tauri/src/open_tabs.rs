//! The open tabs, which the core keeps so that they come back when the app starts again: what the
//! page gives of each one, and what it is given back. Bringing them back sends nothing.

use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionapi_core::collections::{Body, Times};
use spelaionapi_core::folders::Folders;
use spelaionapi_core::open_tabs::{
    ClosedTabs, OpenTab, OpenTabs, Place, RestoredPlace, RestoredTab, Written, only_in_tab,
};
use spelaionapi_core::personal_folder;
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::folders::folders;
use crate::requests::{BodyItem, EditedItem, Known, OpenedItem, Requests, ShownItem};

/// The file they are in, from the time that they are restored until the app ends.
#[derive(Clone, Default)]
pub struct Keeping {
    tabs: Arc<Mutex<Option<OpenTabs>>>,
}

impl Keeping {
    /// Lets the file go, as it was last kept: the app starts again, and the one that starts is to
    /// find it free.
    pub fn let_go(&self) {
        self.tabs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }
}

/// The tabs that were closed since the app started, which the core has without their secrets.
#[derive(Clone, Default)]
pub struct Closed {
    tabs: Arc<Mutex<ClosedTabs>>,
}

/// What is written in a tab. It may hold a secret: it has no `Debug`.
#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WrittenItem {
    pub edited: EditedItem,
    /// What is written for the types of body that it does not have now.
    pub others: Vec<BodyItem>,
}

/// A tab to be kept.
#[derive(Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenTabItem {
    pub place: OpenPlaceItem,
    /// The one in front.
    pub active: bool,
    pub pinned: bool,
    /// `null` when it only shows what its file says.
    pub written: Option<WrittenItem>,
    /// What was not kept another time and the tab still tells of, by its name.
    pub missing: Vec<String>,
}

#[derive(Clone, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OpenPlaceItem {
    New { number: u32, folder: Option<String> },
    Saved { shown: ShownItem },
}

/// A tab that comes back.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RestoredItem {
    pub place: RestoredPlaceItem,
    pub active: bool,
    pub pinned: bool,
    pub written: Option<WrittenItem>,
    /// What it had and may be secret, by its name: it was not kept.
    pub missing: Vec<String>,
}

#[derive(Clone, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RestoredPlaceItem {
    New {
        number: u32,
        folder: Option<String>,
    },
    /// Its file as it is now. When it is not what the tab had read, its version is of nothing
    /// that a tab was given: it is not saved without asking.
    Saved {
        opened: Box<OpenedItem>,
    },
    /// Its file is not there, or does not load.
    Lost {
        request: String,
    },
}

impl WrittenItem {
    fn with(written: Written, times: Times, description: Option<String>) -> Self {
        Self {
            others: written.others.iter().map(BodyItem::from).collect(),
            edited: EditedItem::with(written.edited, times, description),
        }
    }

    fn apart(self) -> (Written, Times, Option<String>) {
        let (edited, times, description) = self.edited.apart();
        let others = self.others.into_iter().filter_map(Option::<Body>::from);
        let others = others.collect();
        (Written { edited, others }, times, description)
    }
}

pub(crate) fn to_keep(tab: OpenTabItem, known: &Known) -> OpenTab {
    let (written, times, description) = match tab.written.map(WrittenItem::apart) {
        Some((written, times, description)) => (Some(written), times, description),
        None => (None, Times::default(), None),
    };
    OpenTab {
        place: match tab.place {
            OpenPlaceItem::New { number, folder } => Place::New { number, folder },
            OpenPlaceItem::Saved {
                shown: ShownItem { id, version },
            } => Place::Saved {
                was: known.shown(&id, version).cloned().map(Box::new),
                request: id,
            },
        },
        active: tab.active,
        pinned: tab.pinned,
        written,
        times,
        description,
        missing: tab.missing,
    }
}

fn to_show(tab: RestoredTab, known: &mut Known) -> RestoredItem {
    RestoredItem {
        place: match tab.place {
            RestoredPlace::New { number, folder } => RestoredPlaceItem::New { number, folder },
            RestoredPlace::Saved {
                request, now: None, ..
            } => RestoredPlaceItem::Lost { request },
            RestoredPlace::Saved {
                request,
                now: Some(now),
                is_same,
            } => {
                let opened = known.opened_as(request, *now, is_same);
                RestoredPlaceItem::Saved {
                    opened: Box::new(opened),
                }
            }
        },
        active: tab.active,
        pinned: tab.pinned,
        written: tab
            .written
            .map(|written| WrittenItem::with(written, tab.times, tab.description)),
        missing: tab.missing,
    }
}

fn restore(
    tabs: &OpenTabs,
    files: &Folders,
    known: &mut Known,
) -> std::io::Result<Vec<RestoredItem>> {
    let tabs = tabs.restore(&|id| files.read_request(id).ok().flatten())?;
    Ok(tabs.into_iter().map(|tab| to_show(tab, known)).collect())
}

/// The tabs that were open when the app ended. From here on they can be kept; `null` when
/// another SpelaionAPI that is running keeps its own.
#[command]
pub async fn restore_tabs(
    keeping: State<'_, Keeping>,
    requests: State<'_, Requests>,
) -> CmdResult<Option<Vec<RestoredItem>>> {
    let (keeping, requests) = (keeping.tabs.clone(), requests.inner().clone());
    blocking(move || {
        let not_read = |error: std::io::Error| CommandError::TabsNotRead {
            detail: error.to_string(),
        };
        let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
        let mut keeping = keeping.lock().unwrap_or_else(PoisonError::into_inner);
        let tabs = match keeping.take() {
            Some(tabs) => tabs,
            None => match OpenTabs::claim(&personal).map_err(not_read)? {
                Some(tabs) => tabs,
                None => return Ok(None),
            },
        };
        let restored = restore(&tabs, &folders()?, &mut requests.known()).map_err(not_read)?;
        // Only now: what could not be read is not to be written over.
        *keeping = Some(tabs);
        Ok(Some(restored))
    })
    .await
}

/// Keeps the open tabs as they are. Answers, for each one, with the names of what it has and is
/// not kept because it may be secret.
#[command]
pub async fn keep_tabs(
    tabs: Vec<OpenTabItem>,
    keeping: State<'_, Keeping>,
    requests: State<'_, Requests>,
) -> CmdResult<Vec<Vec<String>>> {
    let (keeping, requests) = (keeping.tabs.clone(), requests.inner().clone());
    blocking(move || {
        let not_saved = |detail: String| CommandError::NotSaved { detail };
        let files = folders()?;
        let keeping = keeping.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(keeping) = keeping.as_ref() else {
            return Err(not_saved("the open tabs were not restored".into()));
        };
        let tabs: Vec<OpenTab> = {
            let known = requests.known();
            tabs.into_iter().map(|tab| to_keep(tab, &known)).collect()
        };
        keeping
            .keep(&tabs, &|id| files.read_request(id).ok().flatten())
            .map_err(|error| not_saved(error.to_string()))
    })
    .await
}

/// The page could not show the tabs that came back: they are put in another file, so that the app
/// can start again without them.
#[command]
pub async fn set_tabs_aside(keeping: State<'_, Keeping>) -> CmdResult<()> {
    let keeping = keeping.tabs.clone();
    blocking(move || {
        let keeping = keeping.lock().unwrap_or_else(PoisonError::into_inner);
        let result = keeping.as_ref().map_or(Ok(()), OpenTabs::set_aside);
        result.map_err(|error| CommandError::NotSaved {
            detail: error.to_string(),
        })
    })
    .await
}

/// A tab that is closed.
#[derive(Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClosedItem {
    pub tab: OpenTabItem,
    /// Its place among the others.
    pub at: u32,
}

/// A tab that is opened again.
#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReopenedItem {
    pub tab: RestoredItem,
    pub at: u32,
    /// Whether there are more to be opened again.
    pub more: bool,
}

/// The names of what is only in each of `tabs` and may be secret: it does not come back when the
/// tab is closed and opened again.
#[command]
pub async fn only_in_tabs(
    tabs: Vec<OpenTabItem>,
    requests: State<'_, Requests>,
) -> CmdResult<Vec<Vec<String>>> {
    let requests = requests.inner().clone();
    blocking(move || {
        let files = folders()?;
        let known = requests.known();
        let read = |id: &str| files.read_request(id).ok().flatten();
        let tabs = tabs.into_iter().map(|tab| to_keep(tab, &known));
        Ok(tabs.map(|tab| only_in_tab(&tab, &read)).collect())
    })
    .await
}

/// Remembers `tabs`, which were closed, to be opened again.
#[command]
pub async fn close_tabs(
    tabs: Vec<ClosedItem>,
    closed: State<'_, Closed>,
    requests: State<'_, Requests>,
) -> CmdResult<()> {
    let (closed, requests) = (closed.tabs.clone(), requests.inner().clone());
    blocking(move || {
        let files = folders()?;
        let known = requests.known();
        let mut closed = closed.lock().unwrap_or_else(PoisonError::into_inner);
        for ClosedItem { tab, at } in tabs {
            closed.add(&to_keep(tab, &known), at as usize, &|id| {
                files.read_request(id).ok().flatten()
            });
        }
        Ok(())
    })
    .await
}

/// The last tab that was closed, as it comes back; `null` when there is none.
#[command]
pub async fn reopen_tab(
    closed: State<'_, Closed>,
    requests: State<'_, Requests>,
) -> CmdResult<Option<ReopenedItem>> {
    let (closed, requests) = (closed.tabs.clone(), requests.inner().clone());
    blocking(move || {
        let files = folders()?;
        let mut known = requests.known();
        let mut closed = closed.lock().unwrap_or_else(PoisonError::into_inner);
        let back = closed.reopen(&|id| files.read_request(id).ok().flatten());
        Ok(back.map(|back| ReopenedItem {
            tab: to_show(back.tab, &mut known),
            at: u32::try_from(back.at).unwrap_or(u32::MAX),
            more: !closed.is_empty(),
        }))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::requests::TimesItem;

    const SAYS: &str =
        "schema_version = 1\nmethod = \"GET\"\nurl = \"http://a\"\n[options]\ntimeout = 5\n";

    const TIMES: TimesItem = TimesItem {
        connect: Some(2),
        whole: None,
    };

    /// What a tab of `opened` with another method, and other times, is after the app started again.
    fn again(dir: &std::path::Path, opened: &OpenedItem, known: &Known) -> (RestoredItem, Known) {
        let edited = EditedItem {
            method: "PUT".into(),
            times: TIMES,
            description: Some("# Mine".into()),
            ..opened.edited.clone()
        };
        let tab = OpenTabItem {
            place: OpenPlaceItem::Saved {
                shown: ShownItem {
                    id: opened.id.clone(),
                    version: opened.version,
                },
            },
            active: true,
            pinned: false,
            written: Some(WrittenItem {
                edited,
                others: vec![BodyItem::File { file: "a".into() }],
            }),
            missing: Vec::new(),
        };
        let tabs = OpenTabs::claim(dir).unwrap().unwrap();
        let files = Folders::new(dir);
        let read = |id: &str| files.read_request(id).ok().flatten();
        tabs.keep(&[to_keep(tab, known)], &read).unwrap();
        let mut known = Known::default();
        let mut back = restore(&tabs, &files, &mut known).unwrap();
        (back.remove(0), known)
    }

    #[test]
    fn a_tab_that_comes_back_saves_only_over_what_it_had_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("apis/c/r.toml");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, SAYS).unwrap();
        let files = Folders::new(dir.path());
        let mut known = Known::default();
        let says = files.read_request("c/r").unwrap().unwrap();
        let opened = known.opened("c/r".into(), says);

        let (back, after) = again(dir.path(), &opened, &known);
        let written = back.written.unwrap();
        assert_eq!(written.edited.method, "PUT");
        assert_eq!(written.edited.times, TIMES);
        assert_eq!(written.edited.description.as_deref(), Some("# Mine"));
        assert!(matches!(&written.others[..], [BodyItem::File { file }] if file == "a"));
        let RestoredPlaceItem::Saved { opened: same } = back.place else {
            panic!("it is another place");
        };
        assert_eq!(same.edited.method, "GET");
        assert_eq!(same.edited.times.whole, Some(5));
        assert!(after.shown("c/r", same.version).is_some());

        // Somebody changes the file while the app is not running.
        std::fs::write(&file, SAYS.replace("GET", "POST")).unwrap();
        let (back, after) = again(dir.path(), &opened, &known);
        let RestoredPlaceItem::Saved { opened: other } = back.place else {
            panic!("it is another place");
        };
        assert_eq!(other.edited.method, "POST");
        assert!(after.shown("c/r", other.version).is_none());

        std::fs::remove_file(&file).unwrap();
        let (back, _) = again(dir.path(), &opened, &known);
        assert!(matches!(back.place, RestoredPlaceItem::Lost { request } if request == "c/r"));
        assert!(back.written.is_some());
    }
}
