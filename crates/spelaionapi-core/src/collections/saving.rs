//! Saving a request, a `_folder.toml` or an environment: what changed is merged into the file as it is, so its
//! comments, its order and every other line stay; read back before it is written; and replaced
//! atomically. A file that does not load, a newer version's too, is never rewritten.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::Serialize;
use spelaion_files::atomic::{self, NewFileMode};
use spelaion_files::edit::{inline_below, merge_tables};
use toml_edit::{Array, DocumentMut, Item, Key, Table, TableLike, Value};

use super::guard::BodyFileProblem;
use super::reading::with_lf;
use super::rows::{lay_out, merge_row, merge_rows};
use crate::problem::FileProblem;

/// Why a request, a folder or an environment was not saved. The file, if there was one, is as it was.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// It has a value it cannot have.
    #[error("{0}")]
    Invalid(FileProblem),

    /// The file on disk does not load: it is never rewritten.
    #[error("not saved, the file as it is does not load: {0}")]
    DoesNotLoad(FileProblem),

    /// Not the one that was read: a pull or an editor changed it, or deleted it.
    #[error("{}: not saved, it changed after it was read", file.display())]
    Changed { file: PathBuf },

    #[error("{}: not saved, there is one already", file.display())]
    Exists { file: PathBuf },

    /// `name` is a part of the id.
    #[error("{name:?} cannot be the name of a file or a folder on Windows, macOS and Linux")]
    BadName { name: String },

    #[error("it has no name")]
    NoName,

    #[error("a request goes in a collection: `<collection>/<request>`")]
    NotInCollection,

    #[error("a folder cannot go inside itself")]
    IntoItself,

    /// From the person's own to a team's, or from one team's to another.
    #[error("it cannot go to another of the open folders")]
    AnotherFolder,

    #[error("the team's folder that it is in is not open")]
    NotOpen,

    /// A file of the team's that its body names is copied beside it, and this one cannot be read.
    #[error("the file {file:?} of its body cannot be copied: {problem}")]
    BodyFile {
        file: String,
        problem: BodyFileProblem,
    },

    /// The same, of one that is not as the person trusted it.
    #[error("the file {file:?} of its body is not as it was trusted in the team's folder")]
    BodyFileNotTrusted { file: String },

    /// What is behind it may be outside the team's folder.
    #[error("{}: not saved, it is a link", file.display())]
    Link { file: PathBuf },

    /// It is `id` now, and what was to be written after that was not all written.
    #[error("it was moved, but not all could be saved: {problem}")]
    MovedOnly { id: String, problem: Box<Self> },

    /// It was not put in its place, and these files could not be put back as they were.
    #[error("{problem}; {} keep the order that was being written", listed(files))]
    OrderLeft {
        files: Vec<PathBuf>,
        problem: Box<Self>,
    },

    /// A folder that lost some of its files, and is still there.
    #[error("{}: deleted only in part: {source}", folder.display())]
    DeletedInPart { folder: PathBuf, source: io::Error },

    #[error("{}: {source}", file.display())]
    Io { file: PathBuf, source: io::Error },

    /// What would be written does not read back as what was given: a fault of this program,
    /// refused rather than written.
    #[error("{}: not saved, the new file would not read back as saved: {detail}", file.display())]
    WouldNotReadBack { file: PathBuf, detail: String },
}

fn listed(files: &[PathBuf]) -> String {
    let files = files.iter().map(|file| file.display().to_string());
    files.collect::<Vec<_>>().join(", ")
}

/// Held while a file is saved: two at once would each write it without the other's change.
static SAVING: Mutex<()> = Mutex::new(());

/// The tables a file writes under a header of their own (`[auth]`).
const TABLES: [&str; 6] = ["path", "auth", "body", "capture", "options", "variables"];

const ORDER: &str = "order";

/// Where rows are.
const ROWS: [&[&str]; 4] = [
    &["query"],
    &["headers"],
    &["body", "fields"],
    &["body", "parts"],
];

/// What can have several lines, each of them one of the file.
const TEXTS: [&[&str]; 4] = [
    &["description"],
    &["body", "text"],
    &["body", "query"],
    &["body", "query_variables"],
];

/// What a body has of them, where variables are replaced unless it says otherwise.
const TEXTS_OF_A_BODY: [&str; 3] = ["text", "query", "query_variables"];

/// Makes the new `file` say `now`, with the comments and the order of `like`, the text of the one
/// that it is a copy of.
pub(crate) fn save_copy<T: Serialize + PartialEq>(
    file: &Path,
    like: Option<&str>,
    now: &T,
    new_file: NewFileMode,
    parse: impl Fn(&str) -> Result<T, FileProblem>,
) -> Result<(), SaveError> {
    let _one_at_a_time = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
    let text = as_text(file, like, now, parse)?;
    // Somebody else may have made it since its name was found free.
    if std::fs::symlink_metadata(file).is_ok() {
        return Err(SaveError::Exists {
            file: file.to_path_buf(),
        });
    }
    atomic::replace(file, text.as_bytes(), new_file).map_err(|source| SaveError::Io {
        file: file.to_path_buf(),
        source,
    })
}

/// What was written in a file, to put it back.
#[derive(Debug)]
pub(super) struct Written {
    file: PathBuf,
    /// The whole text; `None` when there was no file.
    was: Option<String>,
    now: String,
    new_file: NewFileMode,
}

impl Written {
    /// Puts the file back, to the last byte, when nobody else wrote in it after. Which one, when it
    /// could not be.
    pub fn put_back(self) -> Result<(), PathBuf> {
        let _one_at_a_time = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
        let file = &self.file;
        let is_ours = std::fs::read_to_string(file).is_ok_and(|text| text == self.now);
        let done = is_ours
            && match &self.was {
                Some(was) => atomic::replace(file, was.as_bytes(), self.new_file).is_ok(),
                None => std::fs::remove_file(file).is_ok(),
            };
        if done { Ok(()) } else { Err(self.file) }
    }
}

/// Makes `file` say `now`, if it still says `was` (`None`: there is no file).
pub(crate) fn save<T: Serialize + PartialEq>(
    file: &Path,
    was: Option<&T>,
    now: &T,
    new_file: NewFileMode,
    parse: impl Fn(&str) -> Result<T, FileProblem>,
) -> Result<(), SaveError> {
    write(file, was, now, new_file, parse).map(drop)
}

/// The same, and what puts it back; `None` when nothing had to be written.
pub(super) fn write<T: Serialize + PartialEq>(
    file: &Path,
    was: Option<&T>,
    now: &T,
    new_file: NewFileMode,
    parse: impl Fn(&str) -> Result<T, FileProblem>,
) -> Result<Option<Written>, SaveError> {
    let _one_at_a_time = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
    let io_error = |source| SaveError::Io {
        file: file.to_path_buf(),
        source,
    };
    let existing = match std::fs::read_to_string(file) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(io_error(error)),
    };
    let file_changed = || SaveError::Changed {
        file: file.to_path_buf(),
    };
    match (&existing, was) {
        (None, None) => {}
        (None, Some(_)) => return Err(file_changed()),
        (Some(_), None) => {
            return Err(SaveError::Exists {
                file: file.to_path_buf(),
            });
        }
        (Some(text), Some(was)) => {
            if parse(text).map_err(SaveError::DoesNotLoad)? != *was {
                return Err(file_changed());
            }
        }
    }
    let text = as_text(file, existing.as_deref(), now, parse)?;
    if existing.as_deref() == Some(text.as_str()) {
        return Ok(None);
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    atomic::replace(file, text.as_bytes(), new_file).map_err(io_error)?;
    Ok(Some(Written {
        file: file.to_path_buf(),
        was: existing,
        now: text,
        new_file,
    }))
}

/// The text `old` of `file`, or a new one, saying what `now` says.
pub(crate) fn as_text<T: Serialize + PartialEq>(
    file: &Path,
    old: Option<&str>,
    now: &T,
    parse: impl Fn(&str) -> Result<T, FileProblem>,
) -> Result<String, SaveError> {
    let would_not_read_back = |detail: String| SaveError::WouldNotReadBack {
        file: file.to_path_buf(),
        detail,
    };
    let fresh = fresh_document(now).map_err(would_not_read_back)?;
    let text = match old {
        Some(old) => merged(old, fresh).map_err(would_not_read_back)?,
        None => fresh.to_string(),
    };
    match parse(&text) {
        Ok(read_back) if read_back == *now => Ok(text),
        Ok(_) => Err(would_not_read_back("a value differs".into())),
        Err(problem) => Err(would_not_read_back(problem.reason.to_string())),
    }
}

/// The document of `text`. Not the reader's message when it is none: it may quote the file.
fn document(text: &str) -> Result<DocumentMut, String> {
    text.parse()
        .map_err(|_| "it is not a TOML document".to_owned())
}

/// `value` as a new file: a row per line, and a text of several lines as it is.
fn fresh_document(value: &impl Serialize) -> Result<DocumentMut, String> {
    let text = toml::to_string(value).map_err(|_| "it cannot be written as TOML".to_owned())?;
    let mut fresh = document(&text)?;
    inline_below(fresh.as_table_mut(), &TABLES);
    for path in ROWS {
        if let Some(rows) = find_mut(&mut fresh, path).and_then(Item::as_array_mut) {
            lay_out(rows);
        }
    }
    for path in TEXTS {
        if let Some(text) = find_mut(&mut fresh, path)
            && let Some(block) = text.as_str().and_then(as_block)
        {
            *text = Item::Value(block);
        }
    }
    Ok(fresh)
}

/// A text of several lines between `'''`, each line as it is; `None` when it cannot be.
fn as_block(text: &str) -> Option<Value> {
    if !text.contains('\n') {
        return None;
    }
    let written = document(&format!("text = '''\n{text}'''")).ok()?;
    let value = written.get("text")?.as_value()?.clone();
    (value.as_str() == Some(text)).then(|| value.decorated(" ", ""))
}

/// The text `old`, saying what `fresh` says.
fn merged(old: &str, mut fresh: DocumentMut) -> Result<String, String> {
    // Git may have written CRLF: the file goes back as it came.
    let crlf = old.find('\n').is_some_and(|end| old[..end].ends_with('\r'));
    let old_lf = with_lf(old);
    let mut document = document(&old_lf)?;
    keep_what_need_not_be_written(&document, &mut fresh);
    keep_first_comment(&mut document, &fresh);
    for path in ROWS {
        let new = find(&fresh, path).and_then(Item::as_array).cloned();
        if let (Some(rows), Some(new)) = (find_mut(&mut document, path), new) {
            merge_rows(rows, &new);
            // Already merged: the rest sees no difference.
            let rows = rows.clone();
            if let Some(fresh_rows) = find_mut(&mut fresh, path) {
                *fresh_rows = rows;
            }
        }
    }
    merge_captures(&mut document, &mut fresh);
    let had_order = document.contains_key(ORDER);
    merge_tables(document.as_table_mut(), fresh.as_table(), false);
    if !had_order {
        order_at_the_top(document.as_table_mut());
    }
    let text = document.to_string();
    Ok(if text == old_lf {
        old.to_owned()
    } else if crlf {
        text.replace('\n', "\r\n")
    } else {
        text
    })
}

/// An order that was just added goes under the version, which nobody changes: at the end, git would
/// not join it with a change of the last field.
fn order_at_the_top(table: &mut Table) {
    // Sorting goes into a table that is written with dots, whose keys may be called the same.
    let has_dots = |item: &Item| item.as_table_like().is_some_and(TableLike::is_dotted);
    if !table.contains_key(ORDER) || table.iter().any(|(_, item)| has_dots(item)) {
        return;
    }
    let mut keys: Vec<String> = table.iter().map(|(key, _)| key.to_owned()).collect();
    keys.retain(|key| key != ORDER);
    let Some(version) = keys.iter().position(|key| key == "schema_version") else {
        return;
    };
    keys.insert(version + 1, ORDER.to_owned());
    let place = |key: &Key| keys.iter().position(|one| one == key.get());
    table.sort_values_by(|a, _, b, _| place(a).cmp(&place(b)));
}

/// Each capture is a row of its own, by its name.
fn merge_captures(document: &mut DocumentMut, fresh: &mut DocumentMut) {
    let captures = fresh.get_mut("capture").and_then(Item::as_table_like_mut);
    for (name, new) in captures.into_iter().flat_map(TableLike::iter_mut) {
        let was = find_mut(document, &["capture", name.get()]).and_then(Item::as_value_mut);
        if let (Some(was), Some(new)) = (was, new.as_value_mut()) {
            merge_row(was, new);
            *new = was.clone();
        }
    }
}

fn find<'a>(document: &'a DocumentMut, path: &[&str]) -> Option<&'a Item> {
    path.iter()
        .try_fold(document.as_item(), |item, key| item.get(key))
}

fn find_mut<'a>(document: &'a mut DocumentMut, path: &[&str]) -> Option<&'a mut Item> {
    // Not `Item::get_mut`, which writes the key it does not find.
    path.iter().try_fold(document.as_item_mut(), |item, key| {
        item.as_table_like_mut()?.get_mut(key)
    })
}

/// What the file writes though it is what its absence means (`headers = []`,
/// `variables = true`) stays: nobody changed it.
fn keep_what_need_not_be_written(old: &DocumentMut, fresh: &mut DocumentMut) {
    for key in [
        "query",
        "headers",
        "path",
        "capture",
        "options",
        "variables",
    ] {
        let empty = |item: &Item| {
            item.as_array().is_some_and(Array::is_empty)
                || item.as_table_like().is_some_and(TableLike::is_empty)
        };
        if let Some(item) = old.get(key).filter(|item| empty(item))
            && !fresh.contains_key(key)
        {
            fresh.insert(key, item.clone());
        }
    }
    let explicit = find(old, &["body", "variables"]).and_then(Item::as_bool) == Some(true);
    if explicit
        && let Some(body) = fresh.get_mut("body").and_then(Item::as_table_like_mut)
        && TEXTS_OF_A_BODY.iter().any(|field| body.contains_key(field))
        && !body.contains_key("variables")
    {
        body.insert("variables", toml_edit::value(true));
    }
    let captures = old.get("capture").and_then(Item::as_table_like);
    for (name, was) in captures.into_iter().flat_map(TableLike::iter) {
        if was.get("secret").and_then(Item::as_bool) == Some(false)
            && let Some(now) = find_mut(fresh, &["capture", name]).and_then(Item::as_table_like_mut)
            && !now.contains_key("secret")
        {
            now.insert("secret", toml_edit::value(false));
        }
    }
}

/// What is written above the first field is of the file (`#:schema …`), not of the field: it
/// stays when the field goes.
fn keep_first_comment(old: &mut DocumentMut, fresh: &DocumentMut) {
    let keys: Vec<String> = old.iter().map(|(key, _)| key.to_owned()).collect();
    let Some(first) = keys.first().filter(|key| !fresh.contains_key(key)) else {
        return;
    };
    // There is one: `schema_version` never goes.
    let stays = |key: &&String| fresh.contains_key(key) && old.get(key).is_some_and(Item::is_value);
    let Some(next) = keys.iter().find(stays) else {
        return;
    };
    let prefix = |document: &DocumentMut, key: &str| {
        let key = document.as_table().key(key)?;
        Some(key.leaf_decor().prefix()?.as_str()?.to_owned())
    };
    let Some(comment) = prefix(old, first).filter(|text| text.contains('#')) else {
        return;
    };
    let own = prefix(old, next).unwrap_or_default();
    if let Some(mut key) = old.as_table_mut().key_mut(next) {
        key.leaf_decor_mut().set_prefix(format!("{comment}{own}"));
    }
}
