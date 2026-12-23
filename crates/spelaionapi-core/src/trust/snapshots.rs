//! What an item says, as it is compared and kept. No secret is kept: a text that may have one is
//! two fields, what can be shown of it and a digest that tells it from any other.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read, Seek};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spelaion_files::trust::{Snapshot, SnapshotStyle, changes, snapshot_of};
use toml::{Table, Value};

use super::{Change, Said};
use crate::secrets::Hiding;

/// What goes in place of a secret.
const MARK: &str = "•••";
/// No field of a file is called so: a name that is not a plain word is written with quotes.
const SHOWN: &str = "<shown>";
const DIGEST: &str = "<digest>";
/// They are for people, and decide nothing (ADR-002).
const FOR_PEOPLE: [&str; 2] = ["name", "description"];

/// What the bytes of a file are told by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Contents {
    pub sha256: String,
    pub bytes: u64,
}

impl Contents {
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            sha256: hex(&Sha256::digest(bytes)),
            bytes: bytes.len() as u64,
        }
    }

    /// Of all that `file` has, which is left at its start.
    pub fn of_file(file: &mut File) -> io::Result<Self> {
        let mut digest = Sha256::new();
        let mut bytes = 0;
        let mut some = vec![0; 64 * 1024];
        file.rewind()?;
        loop {
            match file.read(&mut some) {
                Ok(0) => break,
                Ok(read) => {
                    digest.update(&some[..read]);
                    bytes += read as u64;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        file.rewind()?;
        Ok(Self {
            sha256: hex(&digest.finalize()),
            bytes,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What `says` says, which is the item `place`. `None`: it cannot be written, and so it cannot be
/// trusted.
pub(super) fn snapshot(says: &impl Serialize, place: &str) -> Option<Snapshot> {
    let mut table = Table::try_from(says).ok()?;
    for name in FOR_PEOPLE {
        table.remove(name);
    }
    snapshot_of(&told(table, "", place), &[], SnapshotStyle::Toml).ok()
}

/// `table`, which is called `own`, with each name written so that two never read the same, and
/// with no secret.
fn told(table: Table, own: &str, place: &str) -> Table {
    // In these the names are of whoever wrote the file.
    let names_values = matches!(own, "variables" | "path");
    let of_the_row = table.get("name").and_then(Value::as_str).map(str::to_owned);
    let mut now = Table::new();
    for (key, value) in table {
        let named = match key.as_str() {
            key if names_values => Some(key),
            "value" => of_the_row.as_deref(),
            key if own == "auth" => Some(key),
            _ => None,
        };
        let place = format!("{place}\n{key}");
        let value = match value {
            // Where a secret is, and not the secret.
            Value::Table(table) if own == "variables" => Value::Table(table),
            value => told_value(value, &key, named, &place),
        };
        now.insert(written(&key), value);
    }
    now
}

fn told_value(value: Value, own: &str, named: Option<&str>, place: &str) -> Value {
    match value {
        Value::String(text) => told_text(text, named, place),
        Value::Table(table) => Value::Table(told(table, own, place)),
        Value::Array(all) => {
            let each = all.into_iter().enumerate();
            let each = each.map(|(n, one)| told_value(one, "", None, &format!("{place}\n{n}")));
            Value::Array(each.collect())
        }
        other @ (Value::Integer(_) | Value::Float(_) | Value::Boolean(_) | Value::Datetime(_)) => {
            other
        }
    }
}

fn told_text(text: String, named: Option<&str>, place: &str) -> Value {
    // `${env:API_TOKEN}` says whose it is, and is what has to be seen.
    let is_a_variable = text.starts_with("${") && text.find('}') == Some(text.len() - 1);
    // `auth_url` has the name of a secret, and where it points is what has to be seen.
    let is_address = text.starts_with("https://") || text.starts_with("http://");
    let mut hiding = Hiding::new(MARK);
    let mut shown = text.clone();
    if !is_a_variable {
        if let Some(name) = named.filter(|_| !is_address) {
            shown = hiding.value(name, &shown);
        }
        shown = hiding.address(&shown);
        shown = hiding.text(&shown);
    }
    if shown == text {
        return Value::String(text);
    }
    // With its place, which starts at the folder: the same secret elsewhere has another.
    let digest = Contents::of(format!("{place}\n\n{text}").as_bytes()).sha256;
    let mut apart = Table::new();
    apart.insert(SHOWN.to_owned(), Value::String(shown));
    apart.insert(DIGEST.to_owned(), Value::String(digest));
    Value::Table(apart)
}

/// A variable called `a.secret` is not the `secret` of the one called `a`.
fn written(name: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if !name.is_empty() && name.chars().all(is_plain) {
        name.to_owned()
    } else {
        format!("{name:?}")
    }
}

/// What differs between two, each field once.
pub(super) fn differences(before: Option<&Snapshot>, after: Option<&Snapshot>) -> Vec<Change> {
    if before.is_none() && after.is_none() {
        return Vec::new();
    }
    let differ = changes("", before, after);
    let names = differ
        .iter()
        .filter_map(|change| change.field.strip_prefix(": "));
    let fields: BTreeSet<&str> = names.map(|name| field_of(name).0).collect();
    if fields.is_empty() {
        // One that says nothing, and comes or goes.
        let nothing = |snapshot: Option<&Snapshot>| snapshot.map(|_| Said::Nothing);
        return (before.is_some() != after.is_some())
            .then(|| Change {
                field: String::new(),
                before: nothing(before),
                after: nothing(after),
            })
            .into_iter()
            .collect();
    }
    let (before, after) = (said_by(before), said_by(after));
    let change = |field: &str| Change {
        field: field.to_owned(),
        before: before.get(field).cloned(),
        after: after.get(field).cloned(),
    };
    fields.into_iter().map(change).collect()
}

/// The field that `name`, of a snapshot, is of, and which of its two it is.
fn field_of(name: &str) -> (&str, Option<&str>) {
    for own in [SHOWN, DIGEST] {
        if let Some(field) = name.strip_suffix(own).and_then(|f| f.strip_suffix('.')) {
            return (field, Some(own));
        }
    }
    (name, None)
}

fn said_by(snapshot: Option<&Snapshot>) -> BTreeMap<&str, Said> {
    let mut said = BTreeMap::new();
    for (name, value) in snapshot.into_iter().flatten() {
        let (field, apart) = field_of(name);
        match apart {
            None => said.insert(field, Said::Text(value.clone())),
            Some(SHOWN) => said.insert(field, Said::WithSecrets(value.clone())),
            Some(_) => None,
        };
    }
    said
}
