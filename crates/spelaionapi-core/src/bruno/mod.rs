//! Bruno's collections as ours (API-114): a folder of files `.bru`, one of files YAML, or all of
//! it in a YAML. They are read into what `importing` has for every program, and what is a
//! secret is decided where Postman's are. A script is never run, a file that a request names is
//! not looked for, and neither is `.env`.
//!
//! - `walk`: the folder, with a limit to what is read of it.
//! - `bru`: what a file `.bru` says, and `from_bru`, as ours.
//! - `from_yaml`: what a YAML says, as ours.
//! - `items`: what both say with the same names.
//! - `environments`: one with what it has of others.
//! - `templates`: what is between braces.

mod bru;
mod environments;
mod from_bru;
mod from_yaml;
mod items;
mod templates;
#[cfg(test)]
mod tests;
mod walk;

pub(crate) use from_yaml::{is_one, read_whole};
pub(crate) use walk::{folder_of, is_a_part, read_folder};

use crate::importing::{Headers, Language, Sequence, Wins};

pub(crate) const LANGUAGE: Language = Language {
    pieces: templates::pieces,
    // Of the system, or of the file `.env`, which are not read.
    is_asked: |name| name.starts_with("process.env."),
    headers: Headers::Last,
    wins: Wins::Auth,
    path_as_it_is: true,
    sequence: Sequence::FoldersFirst,
};
