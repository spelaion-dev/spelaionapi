//! The answers that a team keeps beside a request, as examples of it (ADR-012):
//! `_examples/<request>/<example>.toml`, in the folder of the request. A name that starts with `_`
//! is no request's, so nothing else finds them: they are not sent, and are not part of what is
//! trusted. Nor is anything here read or written through a link, which a pull can bring.

use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::editing::{as_file_name, copy_into, given, io_error, written_name};
use super::guard::{is_folder, is_link};
use super::model::{Row, one_of};
use super::reading::{RequestProblem, check_new_example, misplaced, parse_example};
use super::saving::{SaveError, save, written};
use super::tree::{CollectionsFolder, EXTENSION, file_of, is_read};
use crate::problem::FileProblem;

/// Where the examples of the requests of a folder are.
const FOLDER: &str = "_examples";

/// The `schema_version` of an example: what this version writes, and the newest it reads.
pub const EXAMPLE_SCHEMA_VERSION: u32 = 1;

/// The most that one takes, in bytes, with the file of its body: what a person can read.
pub const MOST_EXAMPLE: u64 = 256 * 1024;

/// An answer that is kept: `.spelaion/apis/<collection>/…/_examples/<request>/<example>.toml`. It
/// has no variables: a `{{` is what the server said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Example {
    /// Format version of this file.
    #[schemars(extend("const" = EXAMPLE_SCHEMA_VERSION))]
    pub schema_version: u32,
    /// The name people see. By default, the file's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Of the answer: `200`.
    #[schemars(range(min = 100, max = 999))]
    pub status: u16,
    /// Of the answer, in order. One that may be secret does not go here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Row>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<ExampleBody>,
}

/// The body of an example. What was hidden in it is `•••`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
#[schemars(extend("unevaluatedProperties" = false))]
pub enum ExampleBody {
    Json(ExampleContent),
    Xml(ExampleContent),
    Text(ExampleContent),
    /// A file's bytes, as they are.
    File {
        /// The name of a file beside this one.
        file: String,
    },
}

/// A body written here, or in a file beside the example.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[schemars(transform = one_of)]
pub enum ExampleContent {
    Text {
        text: String,
    },
    File {
        /// The name of a file beside this one.
        file: String,
    },
}

impl Example {
    pub fn new(status: u16) -> Self {
        Self {
            schema_version: EXAMPLE_SCHEMA_VERSION,
            name: None,
            description: None,
            status,
            headers: Vec::new(),
            body: None,
        }
    }

    /// The file that its body is in, when it is in one.
    pub(super) fn body_file(&self) -> Option<&str> {
        match self.body.as_ref()? {
            ExampleBody::Json(ExampleContent::File { file })
            | ExampleBody::Xml(ExampleContent::File { file })
            | ExampleBody::Text(ExampleContent::File { file })
            | ExampleBody::File { file } => Some(file),
            ExampleBody::Json(ExampleContent::Text { .. })
            | ExampleBody::Xml(ExampleContent::Text { .. })
            | ExampleBody::Text(ExampleContent::Text { .. }) => None,
        }
    }

    /// How many bytes its file would have.
    pub(crate) fn bytes(&self) -> Result<u64, String> {
        Ok(written(self)?.len() as u64)
    }
}

/// An example of a request, as its file was when it was read.
#[derive(Debug, Clone)]
pub struct ExampleEntry {
    /// The name of its file, with no extension.
    pub own: String,
    pub file: PathBuf,
    /// A file that does not load is still here, with why.
    pub content: Result<Example, FileProblem>,
}

impl ExampleEntry {
    /// What people see: its `name`, or its file's.
    pub fn name(&self) -> &str {
        let name = self.content.as_ref().ok().and_then(|e| e.name.as_deref());
        name.unwrap_or(&self.own)
    }
}

/// The examples of a request, in alphabetical order.
#[derive(Debug, Clone, Default)]
pub struct Examples {
    pub examples: Vec<ExampleEntry>,
    /// What is of no example: a folder that could not be read, a link.
    pub problems: Vec<FileProblem>,
}

/// What a folder has in its `_examples`, for `check`.
#[derive(Debug, Default)]
pub(crate) struct FolderExamples {
    /// Each request's, by the name of its file with no extension, and where they are.
    pub of_requests: Vec<(String, PathBuf, Examples)>,
    /// The ones that are of none for where they are.
    pub of_none: Vec<PathBuf>,
    pub problems: Vec<FileProblem>,
}

impl CollectionsFolder {
    /// The examples of the request `request`. With no folder there are none.
    pub fn examples(&self, request: &str) -> Result<Examples, SaveError> {
        match self.examples_folder(request) {
            Ok(folder) => Ok(examples_in(&folder)),
            Err(SaveError::Link { file }) => Ok(Examples {
                examples: Vec::new(),
                problems: vec![misplaced(&file, RequestProblem::LinkedFolder)],
            }),
            Err(error) => Err(error),
        }
    }

    /// The example `own` of the request `request`, with its body; `None` when it is not there.
    pub fn read_example(
        &self,
        request: &str,
        own: &str,
    ) -> Result<Option<(Example, Vec<u8>)>, SaveError> {
        let file = self.example_file(request, own)?;
        if std::fs::symlink_metadata(&file).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
            return Ok(None);
        }
        let example = read_example(&file).map_err(SaveError::DoesNotLoad)?;
        let body = body_of(&file, &example).map_err(SaveError::DoesNotLoad)?;
        Ok(Some((example, body)))
    }

    /// Keeps `example` as one of the request `request`, called `name`, and gives the name of its
    /// file. The request has to be there: one of none would be nobody's.
    pub(crate) fn create_example(
        &self,
        request: &str,
        name: &str,
        example: &Example,
    ) -> Result<String, SaveError> {
        let name = given(name)?;
        let of = self.request_file(request)?;
        if !of.is_file() {
            return Err(SaveError::Changed { file: of });
        }
        let folder = self.examples_folder(request)?;
        let own = self.free_name_in(&folder, &as_file_name(name), None)?;
        let example = Example {
            name: written_name(name, &own),
            ..example.clone()
        };
        let file = folder.join(file_of(&own));
        check_new_example(&file, &example).map_err(SaveError::Invalid)?;
        let bytes = example.bytes().map_err(|detail| {
            let file = file.clone();
            SaveError::WouldNotReadBack { file, detail }
        })?;
        if bytes > MOST_EXAMPLE {
            let problem = misplaced(&file, RequestProblem::LargeExample);
            return Err(SaveError::Invalid(problem));
        }
        save(&file, None, &example, self.new_file(), |text| {
            parse_example(&file, text)
        })?;
        Ok(own)
    }

    /// Deletes an example. A file that it names is not deleted: another may name it too.
    pub fn delete_example(&self, request: &str, own: &str) -> Result<(), SaveError> {
        let file = self.example_file(request, own)?;
        match std::fs::remove_file(&file) {
            // Somebody else already did.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            result => result.map_err(io_error(&file))?,
        }
        file.parent().into_iter().for_each(remove_if_empty);
        Ok(())
    }

    /// All that the folder `id` has as examples.
    pub(crate) fn examples_of_folder(&self, id: &str) -> FolderExamples {
        let mut all = FolderExamples::default();
        let Ok(folder) = self.folder_to_save_in(Some(id)) else {
            // What is wrong with the folder is said where it is read.
            return all;
        };
        let folder = folder.join(FOLDER);
        if is_link(&folder) {
            all.problems
                .push(misplaced(&folder, RequestProblem::LinkedFolder));
            return all;
        }
        let entries = match paths_in(&folder) {
            Ok(entries) => entries,
            Err(problem) => {
                all.problems.push(problem);
                return all;
            }
        };
        for (name, path) in entries {
            if is_link(&path) {
                let problem = misplaced(&path, RequestProblem::LinkedFolder);
                all.problems.push(problem);
            } else if is_folder(&path) {
                let examples = examples_in(&path);
                all.of_requests.push((name, path, examples));
            } else if name.ends_with(EXTENSION) {
                all.of_none.push(path);
            }
        }
        all
    }

    /// Where the examples of the request `id` are, or would be.
    fn examples_folder(&self, id: &str) -> Result<PathBuf, SaveError> {
        let (folder, own) = id.rsplit_once('/').ok_or(SaveError::NotInCollection)?;
        let all = self.folder_to_save_in(Some(folder))?.join(FOLDER);
        if !is_read(own) {
            return Err(SaveError::BadName {
                name: own.to_owned(),
            });
        }
        let folder = all.join(own);
        // From the top down: whether the second is one would be asked through the first.
        for path in [&all, &folder] {
            if is_link(path) {
                return Err(SaveError::Link { file: path.clone() });
            }
        }
        Ok(folder)
    }

    fn example_file(&self, request: &str, own: &str) -> Result<PathBuf, SaveError> {
        if !is_read(own) {
            return Err(SaveError::BadName {
                name: own.to_owned(),
            });
        }
        Ok(self.examples_folder(request)?.join(file_of(own)))
    }

    /// Where the examples of the request `id` are, when there are any. What is a link is left where
    /// it is: what is behind it is not of the request.
    fn examples_there(&self, id: &str) -> Option<PathBuf> {
        let folder = self.examples_folder(id).ok()?;
        folder.is_dir().then_some(folder)
    }

    /// The examples of the request `from` are of `to` now, where there are none.
    pub(super) fn move_examples(&self, from: &str, to: &str) -> Result<(), SaveError> {
        let Some(old) = self.examples_there(from) else {
            return Ok(());
        };
        let new = self.new_examples_folder(to)?;
        std::fs::rename(&old, &new)
            .map_err(io_error(&old))
            .inspect_err(|_| new.parent().into_iter().for_each(remove_if_empty))?;
        old.parent().into_iter().for_each(remove_if_empty);
        Ok(())
    }

    /// `to` has a copy of the examples of the request `from`.
    pub(super) fn copy_examples(&self, from: &str, to: &str) -> Result<(), SaveError> {
        let Some(old) = self.examples_there(from) else {
            return Ok(());
        };
        let new = self.new_examples_folder(to)?;
        // Outside what is undone: one that somebody else made meanwhile is not ours.
        std::fs::create_dir(&new).map_err(io_error(&new))?;
        copy_into(&old, &new)
            .map_err(io_error(&old))
            .inspect_err(|_| drop(std::fs::remove_dir_all(&new)))
    }

    pub(super) fn delete_examples(&self, id: &str) -> Result<(), SaveError> {
        let Some(folder) = self.examples_there(id) else {
            return Ok(());
        };
        std::fs::remove_dir_all(&folder).map_err(io_error(&folder))?;
        folder.parent().into_iter().for_each(remove_if_empty);
        Ok(())
    }

    /// Where the examples of the request `id` can go: nothing is there.
    fn new_examples_folder(&self, id: &str) -> Result<PathBuf, SaveError> {
        let folder = self.examples_folder(id)?;
        if std::fs::symlink_metadata(&folder).is_ok() {
            return Err(SaveError::Exists { file: folder });
        }
        if let Some(all) = folder.parent() {
            std::fs::create_dir_all(all).map_err(io_error(all))?;
        }
        Ok(folder)
    }

    /// The names of the requests of `folder` that have examples, also of the ones that are not
    /// there any more: a new one with that name would take them for its own.
    pub(super) fn names_with_examples(folder: &Path) -> io::Result<Vec<String>> {
        let folder = folder.join(FOLDER);
        if is_link(&folder) {
            return Ok(Vec::new());
        }
        let entries = match std::fs::read_dir(folder) {
            Err(error) if is_nothing(&error) => return Ok(Vec::new()),
            entries => entries?,
        };
        entries
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    }
}

/// Whether no folder is there: a file with its name has no examples.
fn is_nothing(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

/// Git keeps no folder that has nothing. One that has something is not deleted by this.
fn remove_if_empty(folder: &Path) {
    drop(std::fs::remove_dir(folder));
}

/// What there is in `folder`, by name. What has a name that is not text is another program's.
fn paths_in(folder: &Path) -> Result<Vec<(String, PathBuf)>, FileProblem> {
    let unreadable = |error: io::Error| FileProblem::unreadable(folder, &error);
    let entries = match std::fs::read_dir(folder) {
        Err(error) if is_nothing(&error) => return Ok(Vec::new()),
        entries => entries.map_err(unreadable)?,
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(unreadable)?;
        if let Ok(name) = entry.file_name().into_string() {
            found.push((name, entry.path()));
        }
    }
    found.sort();
    Ok(found)
}

fn examples_in(folder: &Path) -> Examples {
    let mut all = Examples::default();
    let entries = match paths_in(folder) {
        Ok(entries) => entries,
        Err(problem) => {
            all.problems.push(problem);
            return all;
        }
    };
    for (name, file) in entries {
        let Some(own) = name.strip_suffix(EXTENSION).filter(|own| is_read(own)) else {
            continue;
        };
        all.examples.push(ExampleEntry {
            own: own.to_owned(),
            content: read_example(&file),
            file,
        });
    }
    all.examples
        .sort_by_cached_key(|one| (one.name().to_lowercase(), one.own.clone()));
    all
}

fn read_example(file: &Path) -> Result<Example, FileProblem> {
    let bytes = read_up_to(file, file, MOST_EXAMPLE)?;
    let text = String::from_utf8(bytes).map_err(|error| {
        let error = io::Error::new(io::ErrorKind::InvalidData, error.utf8_error());
        FileProblem::unreadable(file, &error)
    })?;
    parse_example(file, &text)
}

/// What the body of `example`, which is in `file`, has.
pub(crate) fn body_of(file: &Path, example: &Example) -> Result<Vec<u8>, FileProblem> {
    if let Some(body) = example.body_file() {
        let own = std::fs::metadata(file).map_err(|e| FileProblem::unreadable(file, &e))?;
        let left = MOST_EXAMPLE.saturating_sub(own.len());
        // Its name has no folder: it is beside the example.
        return read_up_to(&file.with_file_name(body), file, left);
    }
    Ok(match &example.body {
        Some(
            ExampleBody::Json(ExampleContent::Text { text })
            | ExampleBody::Xml(ExampleContent::Text { text })
            | ExampleBody::Text(ExampleContent::Text { text }),
        ) => text.clone().into_bytes(),
        Some(
            ExampleBody::Json(ExampleContent::File { .. })
            | ExampleBody::Xml(ExampleContent::File { .. })
            | ExampleBody::Text(ExampleContent::File { .. })
            | ExampleBody::File { .. },
        )
        | None => Vec::new(),
    })
}

/// All that `file` has, when it is a file and no link, and has no more than `most`: the example
/// that is in `of` would be too large.
fn read_up_to(file: &Path, of: &Path, most: u64) -> Result<Vec<u8>, FileProblem> {
    let unreadable = |error: io::Error| FileProblem::unreadable(file, &error);
    let meta = std::fs::symlink_metadata(file).map_err(unreadable)?;
    if meta.is_symlink() {
        return Err(misplaced(file, RequestProblem::LinkedFolder));
    }
    // A pipe would wait for somebody to write in it.
    if !meta.is_file() {
        return Err(unreadable(io::ErrorKind::IsADirectory.into()));
    }
    let mut bytes = Vec::new();
    let opened = File::open(file).map_err(unreadable)?;
    let read = opened.take(most + 1).read_to_end(&mut bytes);
    read.map_err(unreadable)?;
    if bytes.len() as u64 > most {
        return Err(misplaced(of, RequestProblem::LargeExample));
    }
    Ok(bytes)
}
