//! The trust of team folders (ADR-002): nothing of one is sent until the person has reviewed it,
//! nor after it changed. What they trusted is kept as it was, item by item, in their own folder;
//! what a send uses is compared with it, and what differs is a [`Review`], field by field.
//!
//! - `snapshots`: what an item says, as it is compared and kept, without its secrets.
//! - `kept`: the file of what is trusted.
//! - `comparing`: what a send uses, or a whole folder has, against it.
//! - `saving`: what the person changes from the app goes on being trusted.
//!
//! What is compared is what is sent, and not what the files say a moment later: a request and its
//! folders are compared as they were read, and a file by the bytes of the one that is open.

mod comparing;
mod kept;
mod saving;
mod snapshots;

use std::path::{Path, PathBuf};

use spelaion_files::is_hidden_char;
use spelaion_files::trust::Snapshot;

pub use comparing::FileNow;
pub(crate) use comparing::{Used, Vetted, body_item, file_item};
pub use kept::{TrustError, TrustedFolders};
pub(crate) use snapshots::Contents;

/// What of a team's folder is not as the person trusted it, for them to say yes to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    root: PathBuf,
    is_new: bool,
    items: Vec<Reviewed>,
}

impl Review {
    /// The team's `.spelaion/`, where it really is.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether nothing of the folder was ever trusted.
    pub fn is_new(&self) -> bool {
        self.is_new
    }

    /// Whether there is nothing to say yes to: all that was looked at is as it was trusted.
    pub fn is_as_trusted(&self) -> bool {
        !self.is_new && self.items.is_empty()
    }

    pub fn items(&self) -> &[Reviewed] {
        &self.items
    }
}

/// One thing that is not as it was trusted: a request, what a folder gives, an environment, one
/// of its types or a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reviewed {
    item: String,
    changes: Vec<Change>,
    now: Now,
}

impl Reviewed {
    /// Its file from the team's folder, with `/`: `apis/shop/_folder.toml`. A type of environment
    /// has its name too: `connection-types.toml: live`.
    pub fn item(&self) -> &str {
        &self.item
    }

    /// Never none.
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }
}

/// What is trusted with a yes: what was shown, whatever the files say by then.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Now {
    Says(Snapshot),
    Has(Contents),
    /// It is not there any more, and what it said does not hold.
    Gone,
}

/// A field that is not as it was trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// `headers.1.value`, each row by its place from 1. Empty: the whole item.
    pub field: String,
    /// `None`: it was not there.
    pub before: Option<Said>,
    /// `None`: it is not there now.
    pub after: Option<Said>,
}

/// `text`, which somebody else wrote, for a person to see all that it has: what is not drawn, or
/// changes the order of what is, by its number, and what is not ASCII in a server. With `lines`, its line breaks and tabs are.
pub fn visible(text: &str, lines: bool) -> String {
    let is_drawn = |c: char| match c {
        '\n' | '\t' => lines,
        // What the shared crate does not count among the hidden ones, and is not drawn either.
        '\u{ad}'
        | '\u{34f}'
        | '\u{61c}'
        | '\u{115f}'
        | '\u{1160}'
        | '\u{17b4}'
        | '\u{17b5}'
        | '\u{180b}'..='\u{180f}'
        | '\u{2028}'
        | '\u{2029}'
        | '\u{2060}'..='\u{206f}'
        | '\u{2800}'
        | '\u{3164}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{ffa0}'
        | '\u{fff0}'..='\u{fffb}'
        | '\u{e0000}'..='\u{e0fff}' => false,
        c => !is_hidden_char(c),
    };
    let mut seen = String::with_capacity(text.len());
    // In the server of an address, a letter of another alphabet can look the same as another.
    let mut in_server = false;
    let mut before = ['\0'; 2];
    for c in text.chars() {
        if c == '/' && before == [':', '/'] {
            in_server = true;
        } else if matches!(c, '/' | '?' | '#' | '"' | '\\') || c.is_whitespace() {
            in_server = false;
        }
        before = [before[1], c];
        if is_drawn(c) && (c.is_ascii() || !in_server) {
            seen.push(c);
        } else {
            seen.extend(c.escape_unicode());
        }
    }
    seen
}

/// What a field said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// As TOML writes it.
    Text(String),
    /// The same, with marks in place of what may be secret: two that read the same can differ.
    WithSecrets(String),
    /// What a file has, by its size.
    Bytes(u64),
    /// It is there, and says nothing.
    Nothing,
}
