//! What an item says, as it is compared and kept. No secret is kept: a text that may have one is
//! two fields, what can be shown of it and a digest that tells it from any other.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spelaion_files::is_hidden_char;
use spelaion_files::known_hosts::known_hosts_entries;
use spelaion_files::reference::shown_reference;
use spelaion_files::trust::{Snapshot, SnapshotStyle, changes, snapshot_of};
use toml::{Table, Value};

use super::{Change, Said};
use crate::collections::{split_address, variable_names};
use crate::secrets::Hiding;

/// What goes in place of a secret.
const MARK: &str = "•••";
/// No field of a file is called so: a name that is not a plain word is written with quotes.
const SHOWN: &str = "<shown>";
const DIGEST: &str = "<digest>";
/// What is hidden where it is kept, and not from who reads it: nothing that is kept has this.
const WHOLE: &str = "<whole>";
/// In a request, a folder and an environment they are for people, and decide nothing (ADR-002).
pub(super) const FOR_PEOPLE: [&str; 2] = ["name", "description"];

/// Who a snapshot is for.
#[derive(Clone, Copy)]
pub(super) enum For {
    /// It is compared and kept: a server that looks like a secret is hidden too.
    Keeping,
    /// The person reads it before they say yes: of a server, only who sends is hidden. One that
    /// looks like a secret would hide where something goes.
    Reading,
}

/// What a text is, by the field that it is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// It can be a whole address, and it says so itself.
    Any,
    /// Of a request or of a folder: a variable can start it.
    Address,
    /// A host, with its port or not, or what a variable gives to one.
    Server,
}

impl Kind {
    fn of(key: &str) -> Self {
        match key {
            "url" | "base_url" | "token_url" | "authorization_url" | "redirect_url" => {
                Self::Address
            }
            "host" | "hosts" => Self::Server,
            _ => Self::Any,
        }
    }
}

/// What is before the server of an address, however whoever reads it finds it: `https:\\a.test`
/// says one too, and an end of line is taken out wherever it is.
static BEFORE_SERVER: LazyLock<Regex> = LazyLock::new(|| {
    // `~` is any end of line, or a tab.
    let written = concat!(
        r"^\s*(?:(?i:h~t~t~p~(?:s~)?:)[/\\\t\r\n]*",
        r"|(?:[A-Za-z][\w+.-]*|\{\{[\w.-]+\}\}):[/\\]{2,})",
    );
    Regex::new(&written.replace('~', r"[\t\r\n]*")).expect("a regular expression")
});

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

    /// Of all that `file` has.
    pub fn of_file(file: &mut File) -> io::Result<Self> {
        Self::copied(file, &mut io::sink())
    }

    /// The same, written in `into` too: what it says is of those bytes, whatever is written in
    /// `file` later.
    pub fn copied(file: &mut File, into: &mut impl Write) -> io::Result<Self> {
        let mut digest = Sha256::new();
        let mut bytes = 0;
        let mut some = vec![0; 64 * 1024];
        file.rewind()?;
        loop {
            match file.read(&mut some) {
                Ok(0) => break,
                Ok(read) => {
                    digest.update(&some[..read]);
                    into.write_all(&some[..read])?;
                    bytes += read as u64;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(Self {
            sha256: hex(&digest.finalize()),
            bytes,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What `says` says, all but the fields `skip`, which is the item `place`. `None`: it cannot be written, and so it cannot be
/// trusted.
pub(super) fn snapshot(
    says: &impl Serialize,
    skip: &[&str],
    place: &str,
    whose: For,
) -> Option<Snapshot> {
    let mut table = Table::try_from(says).ok()?;
    for name in skip {
        table.remove(*name);
    }
    snapshot_of(&told(table, "", place, whose), &[], SnapshotStyle::Toml).ok()
}

/// The entries of a `known_hosts`, each by its servers and the kind of its key: another key for
/// the same ones reads as a change. A key there is public, and is shown whole.
pub(super) fn known_hosts(text: &str) -> Snapshot {
    let mut entries = Snapshot::new();
    for entry in known_hosts_entries(text) {
        let mut words: Vec<&str> = entry.split_whitespace().collect();
        // A marker, the servers and the kind; or the last two.
        let named = if entry.starts_with('@') { 3 } else { 2 };
        let says = words.split_off(named.min(words.len())).join(" ");
        let name = words.join(" ");
        let name = if name.chars().any(is_hidden_char) {
            quoted(&name)
        } else {
            name
        };
        let mut field = name.clone();
        let mut n = 1;
        while entries.contains_key(&field) {
            n += 1;
            field = format!("{name} ({n})");
        }
        entries.insert(field, Value::String(says).to_string());
    }
    entries
}

/// `table`, which is called `own`, with each name written so that two never read the same, and
/// with no secret.
fn told(table: Table, own: &str, place: &str, whose: For) -> Table {
    // In these the names are of whoever wrote the file.
    let names_values = matches!(own, "variables" | "path");
    let of_the_row = table.get("name").and_then(Value::as_str).map(str::to_owned);
    let mut now = Table::new();
    for (key, value) in table {
        let named = match key.as_str() {
            key if names_values => Some(key),
            "value" => of_the_row.as_deref(),
            // `token_url` and `authorization_url` have the names of secrets, and who is asked for
            // a token, for what and how is what has to be seen.
            "grant" | "token_url" | "authorization_url" | "redirect_url" | "client_id"
            | "scope"
                if own == "auth" =>
            {
                None
            }
            key if own == "auth" => Some(key),
            _ => None,
        };
        let place = format!("{place}\n{key}");
        let value = match value {
            // Where a secret is, and not the secret.
            Value::Table(table) if own == "variables" => Value::Table(only_where(table)),
            value => {
                let kind = if names_values {
                    Kind::Any
                } else {
                    Kind::of(&key)
                };
                told_value(value, &key, named, &place, (kind, whose))
            }
        };
        // A table with only a `secret` is where one is, and any other text there is hidden: here
        // it can be the name that somebody gave to a variable.
        let name = if names_values && key == "secret" {
            quoted(&key)
        } else {
            written(&key)
        };
        now.insert(name, value);
    }
    only_where(now)
}

/// `table`, which says no secret where it has to say where one is. `snapshot_of` looks only at the
/// ones that are called `password`, and here a variable or a token has one too.
fn only_where(mut table: Table) -> Table {
    if table.len() == 1
        && let Some(Value::String(text)) = table.get_mut("secret")
    {
        *text = shown_reference(text).to_owned();
    }
    table
}

fn told_value(
    value: Value,
    own: &str,
    named: Option<&str>,
    place: &str,
    (kind, whose): (Kind, For),
) -> Value {
    match value {
        Value::String(text) => told_text(text, named, place, (kind, whose)),
        Value::Table(table) => Value::Table(told(table, own, place, whose)),
        Value::Array(all) => {
            let each = all.into_iter().enumerate();
            let each = each
                .map(|(n, one)| told_value(one, "", None, &format!("{place}\n{n}"), (kind, whose)));
            Value::Array(each.collect())
        }
        other @ (Value::Integer(_) | Value::Float(_) | Value::Boolean(_) | Value::Datetime(_)) => {
            other
        }
    }
}

/// Each `${env:…}`, `${user.…}` and `{{…}}` of `text`: what is taken from the computer or from an
/// environment, and never a secret.
fn references(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        rest = &rest[at..];
        // `$$` is a `$`.
        if let Some(after) = rest.strip_prefix("$$") {
            rest = after;
            continue;
        }
        let is_one = rest.starts_with("${env:") || rest.starts_with("${user.");
        let end = rest.find('}').filter(|_| is_one).map_or(1, |end| end + 1);
        if is_one && end > 1 {
            found.push(rest[..end].to_owned());
        }
        rest = &rest[end..];
    }
    let variables = variable_names(text).into_iter();
    found.extend(variables.map(|name| format!("{{{{{name}}}}}")));
    found
}

/// `shown`, which is `text` with its secrets hidden, with all that `text` refers to: what was
/// hidden with a secret goes after it.
fn with_references(mut shown: String, text: &str) -> String {
    let mut there: BTreeMap<String, usize> = BTreeMap::new();
    for reference in references(&shown) {
        *there.entry(reference).or_default() += 1;
    }
    for reference in references(text) {
        match there.get_mut(&reference) {
            Some(times) if *times > 0 => *times -= 1,
            Some(_) | None => {
                shown.push(' ');
                shown.push_str(&reference);
            }
        }
    }
    shown
}

/// The variable `name` of an environment, which has a part in the server of an address: whole,
/// whatever it is called, but for who sends it.
pub(super) fn said_of_server(text: &str) -> Said {
    let shown = with_references(with_its_server(text, Kind::Server), text);
    let written = Value::String(shown.clone()).to_string();
    if shown == text {
        Said::Text(written)
    } else {
        Said::WithSecrets(written)
    }
}

/// How the variable `name` of an environment is called in a snapshot.
pub(super) fn variable_field(name: &str) -> String {
    let name = if name == "secret" {
        quoted(name)
    } else {
        written(name)
    };
    format!("variables.{name}")
}

/// Where the server of `text` is, with who sends to it, when it has one.
fn server_in(text: &str, kind: Kind) -> Option<Range<usize>> {
    let start = match (BEFORE_SERVER.find(text), kind) {
        (Some(before), _) => before.end(),
        (None, Kind::Any) => return None,
        (None, Kind::Address) => split_address(text).map(|_| 0)?,
        (None, Kind::Server) => 0,
    };
    let len = text[start..].find(['/', '\\', '?', '#', ' ']);
    Some(start..len.map_or(text.len(), |len| start + len))
}

/// `text` without its secrets, and with its server whole but for who sends to it.
fn with_its_server(text: &str, kind: Kind) -> String {
    let mut hiding = Hiding::new(MARK);
    let mut hidden = |text: &str| {
        let shown = hiding.address(text);
        hiding.text(&shown)
    };
    let Some(at) = server_in(text, kind) else {
        return hidden(text);
    };
    let server = &text[at.clone()];
    let (user, host) = server.split_at(server.rfind('@').map_or(0, |at| at + 1));
    let user = hidden(&format!("//{user}"));
    let user = user.strip_prefix("//").unwrap_or(&user);
    let after = hidden(&text[at.end..]);
    format!("{}{user}{host}{after}", &text[..at.start])
}

fn told_text(text: String, named: Option<&str>, place: &str, (kind, whose): (Kind, For)) -> Value {
    // `${env:API_TOKEN}` says whose it is, and is what has to be seen.
    let is_a_variable = text.starts_with("${") && text.find('}') == Some(text.len() - 1);
    // `auth_url` has the name of a secret, and where it points is what has to be seen.
    let starts_as = |scheme: &str| {
        let start = text.trim_start().get(..scheme.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    let is_address = starts_as("https://") || starts_as("http://");
    if is_a_variable {
        return Value::String(text);
    }
    let mut hiding = Hiding::new(MARK);
    let by_name = match named.filter(|_| !is_address) {
        Some(name) => hiding.value(name, &text),
        None => text.clone(),
    };
    let shown = hiding.address(&by_name);
    let kept = with_references(hiding.text(&shown), &text);
    if kept == text {
        return Value::String(text);
    }
    let shown = match whose {
        // A name that hid the whole of it left no server to see.
        For::Reading if by_name == text => with_references(with_its_server(&text, kind), &text),
        For::Reading | For::Keeping => kept,
    };
    let mut apart = Table::new();
    if shown == text {
        // In a table all the same: it is the same field as in what is kept.
        apart.insert(WHOLE.to_owned(), Value::String(text));
        return Value::Table(apart);
    }
    // With its place, which starts at the folder: the same secret elsewhere has another.
    let digest = Contents::of(format!("{place}\n\n{text}").as_bytes()).sha256;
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
        quoted(name)
    }
}

fn quoted(name: &str) -> String {
    format!("{name:?}")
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

/// The field that `name`, of a snapshot, is of, and which of its parts it is.
fn field_of(name: &str) -> (&str, Option<&str>) {
    for own in [SHOWN, DIGEST, WHOLE] {
        if let Some(field) = name.strip_suffix(own).and_then(|f| f.strip_suffix('.')) {
            return (field, Some(own));
        }
    }
    (name, None)
}

/// What a person reads of `change`, of an item that says `now`.
pub(super) fn read_whole(changes: &mut [Change], now: &Snapshot) {
    let now = said_by(Some(now));
    for change in changes {
        let is_hidden = matches!(change.after, Some(Said::WithSecrets(_)));
        if let Some(said) = now.get(change.field.as_str()).filter(|_| is_hidden) {
            change.after = Some(said.clone());
        }
    }
}

fn said_by(snapshot: Option<&Snapshot>) -> BTreeMap<&str, Said> {
    let mut said = BTreeMap::new();
    for (name, value) in snapshot.into_iter().flatten() {
        let (field, apart) = field_of(name);
        match apart {
            None | Some(WHOLE) => said.insert(field, Said::Text(value.clone())),
            Some(SHOWN) => said.insert(field, Said::WithSecrets(value.clone())),
            Some(_) => None,
        };
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `snapshot_of` hides it only in what is called `password`.
    #[test]
    fn what_is_not_where_a_secret_is_is_hidden_whatever_has_it() {
        for text in [
            "variables = { db = { secret = \"@\" } }",
            "auth = { token = { secret = \"@\" } }",
            "tls = { key_password = { secret = \"@\" } }",
            "hops = [{ password = { secret = \"@\" } }]",
        ] {
            for whose in [For::Keeping, For::Reading] {
                let with = |secret: &str| {
                    let says: Table = toml::from_str(&text.replace('@', secret)).unwrap();
                    snapshot(&says, &[], "x", whose).unwrap()
                };
                let hidden = with("hunter2");
                assert!(!format!("{hidden:?}").contains("hunter2"), "{hidden:?}");
                // And where one is, is seen.
                assert!(format!("{:?}", with("env:DB")).contains("env:DB"));
            }
        }
    }
}
