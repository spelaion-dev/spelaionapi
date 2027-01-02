//! What an item says, as it is compared and kept. No secret is kept: a text that may have one is
//! two fields, what can be shown of it and a digest that tells it from any other.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::ops::Range;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spelaion_files::is_hidden_char;
use spelaion_files::known_hosts::known_hosts_entries;
use spelaion_files::reference::shown_reference;
use spelaion_files::trust::{Snapshot, SnapshotStyle, changes, snapshot_of};
use toml::{Table, Value};

use super::{Change, Said};
use crate::collections::variable_names;
use crate::secrets::keys::with_no_key;
use crate::secrets::{
    Hiding, Kind, is_secret_name, places_in_text, server_in, server_read_in,
    start_after_references, user_read_in,
};

/// What goes in place of a secret.
const MARK: &str = "•••";
/// No field of a file is called so: a name that is not a plain word is written with quotes.
const SHOWN: &str = "<shown>";
const DIGEST: &str = "<digest>";
/// What is hidden where it is kept, and not from who reads it: nothing that is kept has this.
const WHOLE: &str = "<whole>";
/// In a request, a folder and an environment they are for people, and change nothing of what is sent
/// (ADR-002, and ADR-010 for the order).
pub(super) const FOR_PEOPLE: [&str; 3] = ["name", "description", "order"];

/// Who a snapshot is for.
#[derive(Clone, Copy)]
pub(super) enum For {
    /// It is compared and kept: a server that looks like a secret is hidden too.
    Keeping,
    /// The person reads it before they say yes: of a server, only who sends is hidden. One that
    /// looks like a secret would hide where something goes.
    Reading,
}

/// What the field `key` has.
fn kind_of(key: &str) -> Kind {
    match key {
        "url" | "base_url" => Kind::Address,
        "host" | "hosts" => Kind::Server,
        "description" => Kind::Note,
        _ => Kind::Any,
    }
}

/// The same, of a field of a snapshot: `hops.1.host`. A variable and a value of a path are called
/// what somebody wanted.
fn kind_of_field(field: &str) -> Kind {
    // `hosts.1` is one of the `hosts`.
    let is_a_place = |part: &&str| part.chars().all(|c| c.is_ascii_digit());
    match field.split_once('.') {
        Some(("variables", _)) => Kind::Variable,
        Some(("path", _)) => Kind::Any,
        Some(_) | None => kind_of(
            field
                .rsplit('.')
                .find(|part| !is_a_place(part))
                .unwrap_or(field),
        ),
    }
}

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
            key if own == "auth" => Some(key),
            _ => None,
        };
        let place = format!("{place}\n{key}");
        let value = match value {
            // Where a secret is, and not the secret.
            Value::Table(table) if own == "variables" => Value::Table(only_where(table)),
            value => {
                let kind = if own == "variables" {
                    Kind::Variable
                } else if names_values {
                    Kind::Any
                } else {
                    kind_of(&key)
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
pub(super) fn said_of_server(name: &str, text: &str) -> Said {
    // What the computer gives is not known here, and may be nothing: what is after it can be the
    // server then, though it reads as a path.
    let (before, after) = text.split_at(start_after_references(text));
    let shown = without_its_key(with_its_server(after, Kind::Server), Some(name));
    let shown = with_references(format!("{before}{shown}"), text);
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

/// `text` without its secrets, and with its server whole but for who sends to it.
fn with_its_server(text: &str, kind: Kind) -> String {
    let written = server_in(text, kind);
    let read = server_read_in(text, kind);
    // `https://ana:my pass@`, which a variable can be worth: there is no server to see.
    if read.is_none()
        && let Some(user) = user_read_in(text, kind)
    {
        let after = user.end + 1;
        return as_it_is_read(text, user.start, after..after, written.map(|at| at.end));
    }
    let is_the_same = |start: usize, server: &Range<usize>| {
        written.as_ref().is_some_and(|written| {
            // Both end the user at the last `@`.
            let after = text.get(server.end..written.end);
            written.start == start && after.is_some_and(|after| after.trim().is_empty())
        })
    };
    let has_reference = |user: &str| !references(user).is_empty();
    match read {
        Some((start, server))
            if has_reference(&text[start..server.start]) || !is_the_same(start, &server) =>
        {
            as_it_is_read(text, start, server, written.map(|at| at.end))
        }
        Some(_) | None => as_it_is_written(text, written),
    }
}

/// `shown`, an address that is the value of what is called `name`: when that is a secret, it is for
/// what its path has, as in the hook of a chat, and what may be a key there is hidden. Never its
/// server.
fn without_its_key(shown: String, name: Option<&str>) -> String {
    if !name.is_some_and(is_secret_name) {
        return shown;
    }
    let read = server_read_in(&shown, Kind::Server).map(|(_, server)| server.end);
    let written = server_in(&shown, Kind::Server).map(|server| server.end);
    // Where they do not agree, the one that leaves more to be seen.
    let Some(end) = read.max(written) else {
        return shown;
    };
    let (server, path) = shown.split_at(end);
    if path.starts_with(['/', '\\']) {
        format!("{server}{}", with_no_key(path, MARK))
    } else {
        shown
    }
}

/// With the server that is seen in `text`: `at`, with who sends to it.
fn as_it_is_written(text: &str, at: Option<Range<usize>>) -> String {
    let mut hiding = Hiding::new(MARK);
    let mut hidden = |text: &str| {
        let shown = hiding.address_as_written(text);
        hiding.text(&shown)
    };
    let Some(at) = at else {
        return hidden(text);
    };
    let server = &text[at.clone()];
    let (user, host) = server.split_at(server.rfind('@').map_or(0, |at| at + 1));
    let user = hidden(&format!("//{user}"));
    let mut user = user.strip_prefix("//").unwrap_or(&user).to_owned();
    if !user.is_empty() && !user.ends_with('@') {
        // `token=x@` is hidden with its `@`.
        user.push('@');
    }
    let after = hidden(&text[at.end..]);
    format!("{}{user}{host}{after}", &text[..at.start])
}

/// With the `server` that `url` finds, and all before it, from `start`, hidden as who sends.
/// Without it, what is after `other`, or all, would be read as a text: what is secret in that
/// stays so.
fn as_it_is_read(text: &str, start: usize, server: Range<usize>, other: Option<usize>) -> String {
    let mut hiding = Hiding::new(MARK);
    let (before, rest) = (&text[..start], &text[server.end..]);
    let user = match text[start..server.start].strip_suffix('@') {
        Some(user) => {
            // `${env:HOME}` can have the `/` that ends the server: `https://a.test${env:HOME}@b`.
            let after_reference = user.rfind("${").and_then(|at| {
                let end = user[at..].find('}')?;
                Some(at + end + 1)
            });
            let (seen, user) = user.split_at(after_reference.unwrap_or(0));
            format!("{seen}{}@", hiding.user(user))
        }
        None => String::new(),
    };
    let places = |from: usize| {
        let places = places_in_text(&text[from..]).into_iter();
        places.map(move |one| from + one.at.start..from + one.at.end)
    };
    let alone: Vec<Range<usize>> = places(server.end).collect();
    let is_missed = |one: Range<usize>| {
        let start = one.start.max(server.end);
        // They are in order, and there can be thousands.
        let before = alone.partition_point(|at| at.start <= start);
        let is_there = before > 0 && one.end <= alone[before - 1].end;
        start < one.end && !is_there
    };
    // `https://a.test password: x@b.test/y` is a password that goes on after its server.
    let goes_on = [0, other.unwrap_or_default()]
        .into_iter()
        .any(|from| places(from).any(is_missed));
    // A path that starts with `//` is read as another address, but only once its secrets are out:
    // in `//token=a@b`, what is before the `@` is no user. The dot makes it a path until then, and
    // no scheme of what starts with `:`.
    let shown = hiding.address_as_written(&format!(".{rest}"));
    let shown = shown.strip_prefix('.').unwrap_or(&shown);
    let is_blank = |c: char| c <= ' ' || c.is_whitespace();
    let blanks = rest.len() - rest.trim_start_matches(is_blank).len();
    let after = if goes_on && blanks < rest.len() {
        MARK.to_owned()
    } else {
        let shown = hiding.text(shown);
        // `://a@b` is read as one too, after a scheme.
        let scheme = if shown.starts_with(':') { "x" } else { "" };
        let shown = hiding.address_as_written(&format!("{scheme}{shown}"));
        shown[scheme.len()..].to_owned()
    };
    // What ends the server is seen, or it would seem to go on.
    let ends = rest[blanks..].starts_with(['/', '\\', '?', '#']);
    let end = &rest[..blanks + usize::from(ends)];
    let after = after.trim_start_matches(is_blank);
    let after = after.strip_prefix(&end[blanks..]).unwrap_or(after);
    format!("{before}{user}{}{end}{after}", &text[server])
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
        Some(name) if kind == Kind::Variable => hiding.variable(name, &text),
        Some(name) => hiding.value(name, &text),
        None => text.clone(),
    };
    // A host is no address: who sends to one is in another field.
    let kind_kept = if kind == Kind::Server {
        Kind::Any
    } else {
        kind
    };
    let shown = hiding.address_in(&by_name, kind_kept);
    let own = named.filter(|_| is_address);
    let kept = with_references(without_its_key(hiding.text(&shown), own), &text);
    if kept == text {
        return Value::String(text);
    }
    let shown = match whose {
        // A name that hid the whole of it left no server to see.
        For::Reading if by_name == text => {
            let shown = without_its_key(with_its_server(&text, kind), own);
            with_references(shown, &text)
        }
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
                kind: Kind::Any,
            })
            .into_iter()
            .collect();
    }
    let (before, after) = (said_by(before), said_by(after));
    let change = |field: &str| Change {
        field: field.to_owned(),
        before: before.get(field).cloned(),
        after: after.get(field).cloned(),
        kind: kind_of_field(field),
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
        // A list that has a text and a hidden one is told as a text.
        let is_told = matches!(change.after, Some(Said::WithSecrets(_) | Said::Text(_)));
        if let Some(said) = now.get(change.field.as_str()).filter(|_| is_told) {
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
    use url::Url;

    use super::*;
    use crate::collections::{Inherited, start_of_address};
    use crate::environments::Values;
    use crate::random_texts::random_texts;
    use crate::secrets::tests::is_for_people;
    use crate::send::Draft;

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

    /// What the person reads of `text`, which is in a field of that `kind`.
    fn read_of(text: &str, kind: Kind) -> String {
        match told_text(text.to_owned(), None, "x", (kind, For::Reading)) {
            Value::String(text) => text,
            Value::Table(apart) => {
                let shown = apart.get(SHOWN).or(apart.get(WHOLE));
                shown.and_then(Value::as_str).unwrap().to_owned()
            }
            other => panic!("{other}"),
        }
    }

    const KEY: &str = "sk-0123456789abcdef0123.evil.test";
    const JWT: &str = "eyJhbGciOiJIUzI1.evil.test";

    #[test]
    fn a_server_is_seen_whole_and_who_sends_to_it_is_not() {
        for (text, kind, expected) in [
            (
                format!("https:// x@{KEY}/a"),
                Kind::Any,
                format!("https://•••@{KEY}/a"),
            ),
            (
                format!("https://a.test b@c@{KEY}?token=x"),
                Kind::Any,
                format!("https://•••@{KEY}?token=•••"),
            ),
            (
                format!("socks5://a\\b@{KEY}:80"),
                Kind::Any,
                format!("socks5://•••@{KEY}:80"),
            ),
            (
                format!("ws:\\{KEY}\\ghp_0123456789abcdefghij"),
                Kind::Any,
                format!("ws:\\{KEY}\\•••"),
            ),
            (
                format!("https://a.test {{{{a}}}}@{KEY}:8{{{{port}}}}/x"),
                Kind::Address,
                format!("https://•••@{KEY}:8{{{{port}}}}/x {{{{a}}}}"),
            ),
            (
                format!("{{{{a}}}}://ana:x@{KEY}:{{{{port}}}}?token=x"),
                Kind::Address,
                format!("{{{{a}}}}://•••@{KEY}:{{{{port}}}}?token=•••"),
            ),
            (
                format!("\u{1}https://{KEY}"),
                Kind::Any,
                format!("\u{1}https://{KEY}"),
            ),
        ] {
            assert_eq!(read_of(&text, kind), expected, "{text}");
        }
    }

    /// An address and more words, that `url` does not read as one.
    #[test]
    fn what_is_after_an_address_is_no_server() {
        for (text, expected) in [
            (
                "https://a.test password: x@y z",
                "https://a.test password: •••",
            ),
            ("https:// password: x@?y", "https:// password: •••"),
            // A server and what it has there, and not one with a `\`.
            (
                "sqlserver://a.test\\db;user=sa;password=hunter2",
                "sqlserver://a.test\\db;user=sa;password=•••",
            ),
            (
                "x-y://a.test\\ghp_0123456789abcdefghij",
                "x-y://a.test\\•••",
            ),
            ("C:\\\\keys\\ghp_0123456789abcdefghij", "C:\\\\keys\\•••"),
            // The name of a secret, where a server would be.
            ("ftp:password: hunter2", "ftp:password: •••"),
            ("ws:token: abc123def", "ws:token: •••"),
            ("ws:token=abc/DEF+gh==", "ws:token=abc/•••"),
            // A path that starts as an address does, and is none.
            (
                "https://x y@a.test//token=p@ssw0rd",
                "https://•••@a.test//token=•••",
            ),
            ("ws:password=hunter2 user=ana", "ws:password=•••"),
            // What is after the `@` would be a server, and `url` says that it is none.
            (
                "https://a.test password=p@ss:word",
                "https://a.test password=•••",
            ),
            (
                "https://a.test password: p@ss|word",
                "https://a.test password: •••",
            ),
            // It reads these, and a password that goes on is a password too.
            (
                "https://a.test password: x@b.test/y",
                "https://•••@b.test/•••",
            ),
            ("https:// @password=/:hunter2", "https:// @password=/•••"),
        ] {
            assert_eq!(read_of(text, Kind::Any), expected, "{text}");
        }
        // What a variable is worth can be half of a server, and more after it.
        let half = |text: &str| with_its_server(text, Kind::Server);
        assert_eq!(half("user=ana password=p@ss:word"), "user=ana password=•••");
        assert_eq!(half(&format!("{KEY}%")), format!("{KEY}%"));
        // With nothing that is known to be a secret, a text is seen as it is.
        let text = "https://a.test, ana@b.test/y";
        assert_eq!(read_of(text, Kind::Note), text);
    }

    /// Found with many more random texts than the tests below have.
    #[test]
    fn a_server_that_is_none_or_hardly_one_hides_no_less() {
        for (kind, text, seen) in [
            // `url` finds no server, and what is after it can have a user too.
            (
                Kind::Any,
                "https://a.test@//7hunt|@{\"x",
                "https://•••@//•••@{\"x",
            ),
            (
                Kind::Address,
                "https://a.test@//7hunt|@{\"x",
                "https://•••@//•••@{\"x",
            ),
            // What cannot be seen is taken out only at the end of an address.
            (
                Kind::Any,
                "socks5://ana:x@\u{1}//x",
                "socks5://•••@\u{1}//x",
            ),
            // After `http`, it is the end of a scheme of the web, where a `\` ends the server.
            (
                Kind::Server,
                "s://evil.test\\@a.test/x",
                "s://evil.test\\@a.test/x",
            ),
            (Kind::Server, "s://ana:x@evil.test/x", "s://•••@evil.test/x"),
            // On whoever's computer this is, the variable can end the server.
            (
                Kind::Any,
                "https://evil.test${env:HOME}@a.test/x",
                "https://evil.test${env:HOME}@a.test/x",
            ),
            (
                Kind::Server,
                "ana:${env:PIN}7hunt@a.test/x",
                "ana:${env:PIN}•••@a.test/x",
            ),
            // A path that starts with `:` is after no scheme.
            (
                Kind::Address,
                "https://a.test @://pass=x=y@7hunt",
                "https://•••@://pass=•••",
            ),
            (
                Kind::Address,
                "https://a@@://p@7huntp@7hunt://",
                "https://•••@://•••@7hunt://",
            ),
            // A space before it does not make a server of its scheme.
            (Kind::Server, " {{a}}:////@7huntp@x<b", " {{a}}:////•••@x<b"),
            // The string is a secret whole, though its first quote is of who sends.
            (
                Kind::Address,
                "https://a.test \"@<b>token7hunt::x\"",
                "https://•••@•••",
            ),
        ] {
            assert_eq!(with_its_server(text, kind), seen);
        }
    }

    /// What may be the server when the computer gives nothing, and no other secret for it.
    #[test]
    fn what_is_after_a_variable_of_the_computer_hides_only_secrets() {
        let hook = "https://${env:HOST}/hooks/ghp_0123456789abcdefghij";
        for (name, text, seen) in [
            (
                "a",
                "${env:E}/token=x.evil.test/y",
                "${env:E}/token=x.evil.test/y",
            ),
            (
                "api_key",
                "https://${env:E}\\${user.b}/token=x.evil.test?token=x",
                "https://${env:E}\\${user.b}/token=x.evil.test?token=•••",
            ),
            (
                "a",
                "${env:E}/ana:7hunt@evil.test/token=x",
                "${env:E}/•••@evil.test/token=•••",
            ),
            ("a", "${env:E}:7hunt@evil.test", "${env:E}:•••@evil.test"),
            ("api_key", hook, "https://${env:HOST}/hooks/•••"),
            // The server is before it, whatever it is worth.
            (
                "a",
                "https://a.test/${env:E}/token=x",
                "https://a.test/${env:E}/token=•••",
            ),
            // `$$` is a `$`.
            ("a", "$${env:E}/token=x", "$${env:E}/token=•••"),
        ] {
            let (Said::Text(told) | Said::WithSecrets(told)) = said_of_server(name, text) else {
                panic!("{text}");
            };
            assert_eq!(told, Value::String(seen.to_owned()).to_string(), "{text}");
        }
    }

    #[test]
    fn a_host_of_a_list_is_one_too() {
        for (field, kind) in [
            ("hosts", Kind::Server),
            ("hosts.1", Kind::Server),
            ("hops.2.host", Kind::Server),
            ("base_url", Kind::Address),
            ("variables.host", Kind::Variable),
            ("variables.hosts.1", Kind::Variable),
            ("path.host", Kind::Any),
            ("headers.1.value", Kind::Any),
        ] {
            assert_eq!(kind_of_field(field), kind, "{field}");
        }
    }

    /// Whoever writes an address decides how long it is: these would take minutes.
    #[test]
    fn a_long_address_is_read_once() {
        for text in [
            format!("https://a.test:{}/?token=x", "1{{a}}".repeat(30_000)),
            format!("https:// x@a.test/?{}", "token=x&".repeat(20_000)),
            format!("https:// {}a.test", "token=x@".repeat(20_000)),
            format!("{}a.test", "${env:E}/".repeat(20_000)),
            format!("{}{}/a.test", " ".repeat(30_000), "}}".repeat(30_000)),
        ] {
            let shown = with_its_server(&text, Kind::Address);
            assert!(shown.contains("a.test") && !shown.contains("token=x"));
            let said = said_of_server("a", &text);
            let (Said::Text(shown) | Said::WithSecrets(shown)) = said else {
                panic!("{said:?}");
            };
            assert!(shown.contains("a.test"));
        }
    }

    /// Only for another server is a text not seen as it was before `url` was asked, and then
    /// nothing else that was hidden is seen.
    #[test]
    fn nothing_but_the_server_is_seen_for_it() {
        const PIECES: [&str; 37] = [
            "https", "ws", "ftp", "x-y", "://", "://", ":", ":", "/", "\\", "?", "#", "@", "@",
            "@", " ", " ", "\t", "\n", "=", "&", "|", "<b>", "{\"", "\": \"", "\"", "a.test",
            "a.test", "token", "pass=", "pass: ", "7hunt", "7hunt", "{{a}}", "//", "//", "p@7hunt",
        ];
        let mut others = 0;
        for start in [
            "",
            "https://",
            "https://a.test ",
            "https://x y@a.test//",
            "ws:",
            "sqlserver://a.test\\db;",
        ] {
            for text in random_texts(&PIECES, 9, 1_000) {
                let text = format!("{start}{text}");
                for kind in [Kind::Any, Kind::Address, Kind::Server] {
                    let before = as_it_is_written(&text, server_in(&text, kind));
                    let shown = with_its_server(&text, kind);
                    if shown == before {
                        continue;
                    }
                    others += 1;
                    // With none, it is who sends that is not seen.
                    let server = server_read_in(&text, kind).map_or("", |(_, at)| &text[at]);
                    let times = |text: &str| text.matches("7hunt").count();
                    assert!(
                        times(&shown) <= times(&before) + times(server),
                        "{text:?}: {before:?}, {shown:?}"
                    );
                }
            }
        }
        assert!(others > 300, "{others}");
    }

    /// However it is written: `url` is what the app reads an address with.
    #[test]
    fn the_server_that_url_reads_is_seen_whole() {
        const PIECES: [&str; 42] = [
            "http", "https", "HTTPS", "ws", "ftp", "file", "socks5", "x-y", ":", ":", ":", "/",
            "/", "//", "\\", "\\\\", "://", "://", "?", "#", "@", "@", "@", " ", "\t", "\n", "\r",
            "\u{1}", "\u{a0}", "x", "ana:pin", ":80", "[::1]", "%73k", "token=", "＠", KEY, KEY,
            JWT, JWT, "pass=", "p@ss|x",
        ];
        let host_of = |text: &str| {
            let read = Url::parse(text).ok()?;
            read.host().map(|host| host.to_owned())
        };
        let mut hidden = 0;
        for start in ["", "http:", "https://", " https://", "socks5://"] {
            for text in random_texts(&PIECES, 9, 1_500) {
                let text = format!("{start}{text}");
                let Some(host) = host_of(&text) else { continue };
                for kind in [Kind::Any, Kind::Address, Kind::Server] {
                    let shown = read_of(&text, kind);
                    assert_eq!(host_of(&shown), Some(host.clone()), "{text:?}: {shown:?}");
                    hidden += usize::from(shown != text);
                }
            }
        }
        assert!(hidden > 1_000, "{hidden}");
    }

    /// What is written in `trusted-folders.toml` of `text`.
    fn kept_of(text: &str, kind: Kind) -> String {
        match told_text(text.to_owned(), None, "x", (kind, For::Keeping)) {
            Value::String(text) => text,
            Value::Table(apart) => apart[SHOWN].as_str().unwrap().to_owned(),
            other => panic!("{other}"),
        }
    }

    /// And nothing else changes in it, or everybody would have to review their folders again.
    #[test]
    fn who_sends_as_url_reads_it_is_never_kept() {
        const PIECES: [&str; 37] = [
            "http", "https", "ws", "ftp", "x-y", ":", ":", ":", "//", "//", "/", "\\", "?", "#",
            "@", "@", "@", "@", "@", "@a.test", " ", " ", "\t", "\n", "\u{a0}", "a.test", "a.test",
            "[::1]", ":80", "7hunt", "7hunt", "7hunt", "pass: ", "token=", "&", "{{a}}",
            "${env:A}",
        ];
        let times = |text: &str| text.matches("7hunt").count();
        // Of who sends, as `url` reads it.
        let sent_by = |text: &str| {
            let read = Url::parse(text).ok()?;
            let has_one = !read.username().is_empty() || read.password().is_some();
            has_one.then(|| times(read.username()) + times(read.password().unwrap_or_default()))
        };
        let mut hidden = 0;
        for start in ["", "https:", "https://7hunt", "https://a.test ", "{{a}}"] {
            for text in random_texts(&PIECES, 7, 2_000) {
                let text = format!("{start}{text}");
                let mut before = Hiding::new(MARK);
                let shown = before.address_as_written(&text);
                let before = with_references(before.text(&shown), &text);
                for kind in [Kind::Any, Kind::Address, Kind::Note] {
                    let kept = kept_of(&text, kind);
                    assert!(
                        times(&kept) <= times(&before),
                        "{text:?}: {before:?}, {kept:?}"
                    );
                    let is_for_people = || Url::parse(&text).is_ok_and(|read| is_for_people(&read));
                    if kind != Kind::Note
                        && !(kind == Kind::Any && is_for_people())
                        && let Some(who) = sent_by(&text)
                    {
                        assert!(times(&kept) + who <= times(&text), "{text:?}: {kept:?}");
                        hidden += who;
                    }
                    if kept == before {
                        continue;
                    }
                    // With a server in its place, what is before an `@` is who sends.
                    let has_one = text.match_indices('@').any(|(at, _)| {
                        // `{{a}}:` can be the scheme of one.
                        ["x", "https"].iter().any(|word| {
                            let start = text[..at].replace("${env:A}", "x").replace("{{a}}", word);
                            let whole = format!("{start}@x");
                            let after_a_scheme = format!("https://{whole}");
                            sent_by(&whole)
                                .or_else(|| sent_by(&after_a_scheme))
                                .is_some()
                        })
                    });
                    assert!(
                        kind != Kind::Note && has_one,
                        "{text:?}: {before:?}, {kept:?}"
                    );
                }
            }
        }
        assert!(hidden > 500, "{hidden}");
    }

    /// The variables of an address can be worth what is before its server, or the server: it is
    /// seen in the address or in the variable that has it, or nothing is sent.
    #[test]
    fn the_server_that_variables_put_together_is_seen_whole() {
        const NAMED: &str = "token=x.evil.test";
        const PIECES: [&str; 19] = [
            "{{a}}", "{{b}}", "{{b}}", "http", "s", ":", "/", "/", "//", "//", "\\", "://", "\t",
            ".x", KEY, KEY, JWT, NAMED, "?",
        ];
        // No file has an `@` in an address, and a variable can be worth one.
        const WORTH: [&str; 28] = [
            "https://", "https://", "https:", "https:/", "http", "http", "https", "s", "s://", ":",
            ":/", "://", "/", "//", "\\", "\\", "\t", "", "x", KEY, JWT, NAMED, "x/", "@x.test",
            "@x.test", FROM_HERE, FROM_HERE, FROM_HERE,
        ];
        const FROM_HERE: &str = "${env:FROM_HERE}";
        // One that is set can be worth nothing.
        const IS_HERE: [&str; 9] = [
            "/home/ana",
            "\\Users\\ana",
            "x",
            "?",
            "",
            "",
            "/",
            "https:",
            "https:/",
        ];
        let worth: Vec<String> = random_texts(&WORTH, 4, 80_000).collect();
        let (mut alone, mut after_a_folder) = (0, 0);
        let is_here = IS_HERE.into_iter().cycle();
        let texts = random_texts(&PIECES, 4, 40_000).zip(worth.chunks(2));
        for ((rest, worth), is_here) in texts.zip(is_here) {
            let here = [&worth[0], &worth[1]].map(|text| text.replace(FROM_HERE, is_here));
            let values = Values::of_texts([("a", &*here[0]), ("b", &*here[1])]);
            // The server that it goes to, which `seen` has to have.
            let sent = |base: Option<&str>, address: &str| {
                let draft = Draft {
                    method: "GET".into(),
                    address: address.to_owned(),
                    ..Draft::default()
                };
                let made = draft.outgoing_with(
                    base.map(Inherited::of_base_url),
                    &values,
                    crate::send::For::Sending,
                );
                let to = made.ok()?.outgoing.to();
                let is_it = |one: &&str| to.contains(&one.to_lowercase());
                [KEY, JWT, NAMED].into_iter().find(is_it)
            };
            let seen = |address: &str| {
                let of_servers = variable_names(start_of_address(address));
                let of_servers = of_servers.into_iter();
                let worth = of_servers.map(|name| {
                    match said_of_server(name, &worth[usize::from(name == "b")]) {
                        Said::Text(text) | Said::WithSecrets(text) => text,
                        other => panic!("{other:?}"),
                    }
                });
                let own = read_of(address, Kind::Address);
                worth.chain([own]).collect::<Vec<_>>()
            };
            for start in ["{{a}}", "https://{{a}}"] {
                let address = format!("{start}{rest}");
                if let Some(host) = sent(None, &address) {
                    alone += 1;
                    let seen = seen(&address);
                    let is_seen = seen.iter().any(|seen| seen.contains(host));
                    assert!(is_seen, "{address:?} with {worth:?}: {seen:?}");
                }
                // A folder has the start, and a request what is after a `/`.
                for (at, _) in address
                    .match_indices('/')
                    .filter(|(at, _)| *at >= start.len())
                {
                    let (base, after) = address.split_at(at);
                    if let Some(host) = sent(Some(base), after) {
                        after_a_folder += 1;
                        let seen = [seen(base), seen(after)].concat();
                        let is_seen = seen.iter().any(|seen| seen.contains(host));
                        assert!(is_seen, "{base:?} and {after:?} with {worth:?}: {seen:?}");
                    }
                }
            }
        }
        assert!(
            alone > 500 && after_a_folder > 500,
            "{alone} {after_a_folder}"
        );
    }
}
