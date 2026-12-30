//! The teams' folders that are open, and the reviews of what of them is not as the person trusted
//! it. The core says what has to be reviewed; here each review that is shown has a number, and a
//! yes is to that one: the page never says what is trusted.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::environments::NotSent;
use spelaionapi_core::folders::{Folders, FoldersError};
use spelaionapi_core::personal_folder;
use spelaionapi_core::trust::{Change, Review, Said, TrustError, TrustedFolders, visible};
use spelaionapi_desktop_macros::command;
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::answers::blocking;
use crate::error::{CmdResult, CommandError};
use crate::problems::FileProblemItem;

/// The person's own folder, and the teams' that are open.
pub(crate) fn folders() -> CmdResult<Folders> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    Ok(Folders::new(&personal))
}

/// What the person trusts.
pub(crate) fn trusted() -> CmdResult<TrustedFolders> {
    let personal = personal_folder().ok_or(CommandError::NoPersonalFolder)?;
    Ok(TrustedFolders::new(&personal))
}

/// Where a team's folder is, as a person writes it: with nothing that is not drawn, and without
/// the start that Windows gives to a path once it is resolved.
pub(crate) fn place(folder: &Path) -> String {
    let place = visible(&folder.display().to_string(), false);
    match place.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => rest.to_owned(),
        },
        None => place,
    }
}

/// Why a team's folder is not opened or closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FolderProblemItem {
    /// It has no `.spelaion` in it.
    NoTeamFolder {
        folder: String,
    },
    Link {
        folder: String,
    },
    /// The file that says which ones are open.
    DoesNotLoad {
        problem: FileProblemItem,
    },
    System {
        file: String,
        detail: String,
    },
    /// It was closed.
    NotOpen,
    /// The review that was said yes to was let go.
    NoReview,
}

impl From<FoldersError> for CommandError {
    fn from(error: FoldersError) -> Self {
        let shown = |path: &Path| path.display().to_string();
        let problem = match error {
            FoldersError::NoTeamFolder { folder } => FolderProblemItem::NoTeamFolder {
                folder: shown(&folder),
            },
            FoldersError::Link { folder } => FolderProblemItem::Link {
                folder: shown(&folder),
            },
            FoldersError::DoesNotLoad(problem) => FolderProblemItem::DoesNotLoad {
                problem: (&problem).into(),
            },
            FoldersError::Io { file, source } => FolderProblemItem::System {
                file: shown(&file),
                detail: source.to_string(),
            },
        };
        Self::Folder { problem }
    }
}

impl From<TrustError> for CommandError {
    fn from(error: TrustError) -> Self {
        Self::Trust {
            detail: error.to_string(),
        }
    }
}

/// How many reviews are kept: one that is asked for and never shown is let go in the end.
const MOST: usize = 32;

/// The reviews that the page was given, by their number.
#[derive(Clone, Default)]
pub struct Reviews {
    given: Arc<Mutex<Given>>,
}

#[derive(Default)]
struct Given {
    reviews: BTreeMap<u32, Review>,
    last: u32,
}

impl Reviews {
    fn given(&self) -> MutexGuard<'_, Given> {
        self.given.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn give(&self, review: Review) -> u32 {
        let mut given = self.given();
        given.last += 1;
        let number = given.last;
        given.reviews.insert(number, review);
        while given.reviews.len() > MOST {
            given.reviews.pop_first();
        }
        number
    }

    /// Why a send was refused, as the page is told: with the number of its review when something
    /// has to be reviewed first.
    pub fn refused(&self, error: NotSent) -> CommandError {
        match error {
            NotSent::NotTrusted(review) => CommandError::NotTrusted {
                folder: place(review.root()),
                review: self.give(*review),
            },
            error => error.into(),
        }
    }
}

/// What a field said. Its text has nothing that is not drawn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SaidItem {
    Text {
        text: String,
    },
    /// With marks in place of what may be secret: two that read the same can differ.
    WithSecrets {
        text: String,
    },
    /// What a file has, by its size.
    Bytes {
        #[specta(type = Number)]
        bytes: u64,
    },
    /// It is there, and says nothing.
    Nothing,
}

/// Of what `Change::seen` gives.
impl From<Said> for SaidItem {
    fn from(said: Said) -> Self {
        match said {
            Said::Text(text) => Self::Text { text },
            Said::WithSecrets(text) => Self::WithSecrets { text },
            Said::Bytes(bytes) => Self::Bytes { bytes },
            Said::Nothing => Self::Nothing,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChangeItem {
    /// `headers.1.value`. Empty: the whole of it.
    pub field: String,
    /// `null`: it was not there.
    pub before: Option<SaidItem>,
    /// `null`: it is not there now.
    pub after: Option<SaidItem>,
}

impl From<&Change> for ChangeItem {
    fn from(change: &Change) -> Self {
        let [before, after] = change.seen().map(|said| said.map(SaidItem::from));
        Self {
            field: visible(&change.field, false),
            before,
            after,
        }
    }
}

/// One thing that is not as it was trusted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReviewedItem {
    /// `apis/shop/_folder.toml`.
    pub item: String,
    pub changes: Vec<ChangeItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReviewItem {
    /// What a yes says that it is to.
    pub number: u32,
    /// Where the team's folder is.
    pub folder: String,
    /// Nothing of the folder was ever trusted.
    pub is_new: bool,
    /// All that was looked at is as it was trusted.
    pub is_as_trusted: bool,
    pub items: Vec<ReviewedItem>,
}

impl ReviewItem {
    fn of(number: u32, review: &Review) -> Self {
        let items = review.items().iter().map(|one| ReviewedItem {
            item: visible(one.item(), false),
            changes: one.changes().iter().map(ChangeItem::from).collect(),
        });
        Self {
            number,
            folder: place(review.root()),
            is_new: review.is_new(),
            is_as_trusted: review.is_as_trusted(),
            items: items.collect(),
        }
    }
}

/// Asks the person for the folder of a repository, in the system's own dialog. `null` when they
/// closed it. Nothing of it is read.
#[command]
pub async fn choose_folder(window: WebviewWindow) -> CmdResult<Option<String>> {
    let dialog = window.dialog().file().set_parent(&window);
    blocking(move || {
        let Some(chosen) = dialog.blocking_pick_folder() else {
            return Ok(None);
        };
        let path = chosen.into_path();
        let path = path.map(|path| Some(path.display().to_string()));
        path.map_err(|error| CommandError::NotChosen {
            detail: error.to_string(),
        })
    })
    .await
}

/// Opens the team's folder of the repository in `path`, and answers with its id. Nothing of it is
/// trusted for that.
#[command]
pub async fn open_folder(path: String) -> CmdResult<String> {
    blocking(move || {
        let path = Path::new(path.trim());
        // From where the app was started, which nobody knows.
        if !path.is_absolute() {
            return Err(FoldersError::NoTeamFolder {
                folder: path.to_path_buf(),
            }
            .into());
        }
        Ok(folders()?.open(path)?.id())
    })
    .await
}

/// Closes a team's folder. Its files and what is trusted of it stay as they are.
#[command]
pub async fn close_folder(id: String) -> CmdResult<()> {
    blocking(move || Ok(folders()?.close(&id)?)).await
}

fn team_path(id: &str) -> CmdResult<std::path::PathBuf> {
    let team = folders()?.team(id);
    let team = team.ok_or(CommandError::Folder {
        problem: FolderProblemItem::NotOpen,
    })?;
    Ok(team.path().to_path_buf())
}

/// All that is not as the person trusted it in the team's folder `id`.
#[command]
pub async fn review_folder(id: String, reviews: State<'_, Reviews>) -> CmdResult<ReviewItem> {
    let reviews = reviews.inner().clone();
    blocking(move || {
        let review = trusted()?.review(&team_path(&id)?)?;
        let number = reviews.give(review.clone());
        Ok(ReviewItem::of(number, &review))
    })
    .await
}

/// The review of a send that was refused; `null` when it was let go.
#[command]
pub async fn read_review(
    number: u32,
    reviews: State<'_, Reviews>,
) -> CmdResult<Option<ReviewItem>> {
    let given = reviews.given();
    let review = given.reviews.get(&number);
    Ok(review.map(|review| ReviewItem::of(number, review)))
}

/// The person said yes to all that the review `number` shows, and to nothing else.
#[command]
pub async fn trust_review(number: u32, reviews: State<'_, Reviews>) -> CmdResult<()> {
    let review = reviews.given().reviews.get(&number).cloned();
    let review = review.ok_or(CommandError::Folder {
        problem: FolderProblemItem::NoReview,
    })?;
    blocking(move || Ok(trusted()?.trust(&review)?)).await?;
    reviews.given().reviews.remove(&number);
    Ok(())
}

/// Trusts nothing of the team's folder `id` from now on.
#[command]
pub async fn stop_trusting(id: String) -> CmdResult<()> {
    blocking(move || Ok(trusted()?.forget(&team_path(&id)?)?)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review(url: &str) -> (tempfile::TempDir, Review) {
        let dir = tempfile::tempdir().unwrap();
        let team = dir.path().join(".spelaion");
        std::fs::create_dir_all(team.join("apis/c")).unwrap();
        let says = format!("schema_version = 1\nmethod = \"GET\"\nurl = \"{url}\"\n");
        std::fs::write(team.join("apis/c/r.toml"), says).unwrap();
        let team = Folders::new(dir.path()).open(&team).unwrap();
        let trusted = TrustedFolders::new(dir.path());
        let review = trusted.review(team.path()).unwrap();
        (dir, review)
    }

    #[test]
    fn what_the_page_is_given_has_nothing_that_is_not_drawn() {
        let (_dir, review) = review("https://a.test/\u{202e}moc.live\u{200b}");
        let item = ReviewItem::of(1, &review);
        let url = item.items[0].changes.iter().find(|one| one.field == "url");
        assert_eq!(
            url.unwrap().after,
            Some(SaidItem::Text {
                text: "\"https://a.test/\\u{202e}moc.live\\u{200b}\"".into()
            })
        );
    }

    #[test]
    fn a_place_is_told_as_a_person_writes_it() {
        for (path, told) in [
            (r"\\?\C:\work\.spelaion", r"C:\work\.spelaion"),
            (r"\\?\UNC\server\work", r"\\server\work"),
            ("/work/.spelaion", "/work/.spelaion"),
            ("/a\u{202e}b", r"/a\u{202e}b"),
        ] {
            assert_eq!(place(Path::new(path)), told);
        }
    }

    #[test]
    fn a_refused_send_has_its_own_review_and_old_ones_are_let_go() {
        let (_dir, review) = review("https://a.test");
        let reviews = Reviews::default();
        let numbers: Vec<u32> = (0..MOST + 2)
            .map(|_| {
                let refused = NotSent::NotTrusted(Box::new(review.clone()));
                let CommandError::NotTrusted { review, .. } = reviews.refused(refused) else {
                    panic!("it is something else");
                };
                review
            })
            .collect();
        let given = reviews.given();
        assert_eq!(given.reviews.len(), MOST);
        assert!(!given.reviews.contains_key(&numbers[1]));
        assert_eq!(given.reviews.get(&numbers[2]), Some(&review));
    }
}
