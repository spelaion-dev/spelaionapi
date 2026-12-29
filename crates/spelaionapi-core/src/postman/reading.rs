//! What each file of Postman's is, and what it has. They come from anybody: what is not as it
//! should be is left out, and never stops the rest of its file.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::Path;

use serde_json::Value;

use super::requests::Reader;
use super::secret_places::for_people;
use super::variables::{
    Given, Uses, is_secret_in_query, named_in, without_users, worth, worth_of_all,
};
use super::{Import, NewEnvironment, NewVariable, What, Worth};
use crate::collections::variable_names;

/// Why a file cannot be imported: one of Postman's, or of the other programs' (`importing`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotPostman {
    #[error("it is not a JSON: {detail}")]
    NotJson { detail: String },
    #[error("it is not a YAML: {detail}")]
    NotYaml { detail: String },
    #[error("it is neither a collection nor an environment that can be read")]
    Neither,
    #[error("it is a collection of the format v1: export it as v2.1")]
    OldFormat,
    #[error("it has more than {} MB", LARGEST / 1024 / 1024)]
    TooLarge,
    #[error("it has more files, or folders in folders, than a collection has")]
    TooMany,
    #[error("it cannot be read: {detail}")]
    Unreadable { detail: String },
}

/// Nothing is imported when one of the files is not read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{file}: {problem}")]
pub struct NotRead {
    pub file: String,
    pub problem: NotPostman,
}

/// A larger one is no collection that somebody wrote.
pub(crate) const LARGEST: u64 = 64 * 1024 * 1024;

/// Reads the files of a collection and of its environments, together: each environment gets the
/// variables of the collections.
pub fn read_postman_files(files: &[impl AsRef<Path>]) -> Result<Import, NotRead> {
    let mut texts = Vec::new();
    for file in files {
        let file = file.as_ref();
        let name = file.display().to_string();
        let text = read_file(file).map_err(|problem| NotRead {
            file: name.clone(),
            problem,
        })?;
        texts.push((name, text));
    }
    read_postman(&texts)
}

pub(crate) fn read_file(file: &Path) -> Result<String, NotPostman> {
    let unreadable = |error: std::io::Error| NotPostman::Unreadable {
        detail: error.to_string(),
    };
    // Before it is opened: a pipe would wait for somebody to write in it.
    if !std::fs::metadata(file).map_err(unreadable)?.is_file() {
        return Err(NotPostman::Neither);
    }
    let mut bytes = Vec::new();
    let opened = std::fs::File::open(file).map_err(unreadable)?;
    let read = opened.take(LARGEST + 1).read_to_end(&mut bytes);
    read.map_err(unreadable)?;
    if bytes.len() as u64 > LARGEST {
        return Err(NotPostman::TooLarge);
    }
    String::from_utf8(bytes).map_err(|_| NotPostman::NotJson {
        detail: "it is not text".to_owned(),
    })
}

pub(crate) enum Kind {
    Collection(Value),
    Environment(Value),
}

/// Reads the texts of some files, each with the name that an error gives it.
pub fn read_postman(files: &[(String, String)]) -> Result<Import, NotRead> {
    let mut collections = Vec::new();
    let mut environments = Vec::new();
    for (file, text) in files {
        let kind = kind_of(text).map_err(|problem| NotRead {
            file: file.clone(),
            problem,
        })?;
        match kind {
            Kind::Collection(says) => collections.push(says),
            Kind::Environment(says) => environments.push(says),
        }
    }
    Ok(put_together(&collections, &environments))
}

fn kind_of(text: &str) -> Result<Kind, NotPostman> {
    let text = text.trim_start_matches('\u{feff}');
    let says: Value = serde_json::from_str(text).map_err(|error| NotPostman::NotJson {
        // Its place, and not what is there: it may be a secret.
        detail: format!("line {}, column {}", error.line(), error.column()),
    })?;
    kind_in(says)
}

/// Which one of Postman's `says` is.
pub(crate) fn kind_in(says: Value) -> Result<Kind, NotPostman> {
    // As Postman's API gives them.
    let says = match (says.get("collection"), says.get("environment")) {
        (Some(inside), _) | (None, Some(inside)) if inside.is_object() => inside.clone(),
        _ => says,
    };
    if says.get("info").is_some_and(Value::is_object) && says.get("item").is_some() {
        return Ok(Kind::Collection(says));
    }
    if says.get("values").is_some_and(Value::is_array) {
        return Ok(Kind::Environment(says));
    }
    if says.get("requests").is_some_and(Value::is_array) {
        return Err(NotPostman::OldFormat);
    }
    Err(NotPostman::Neither)
}

/// A value as a text; nothing for what is none.
pub(crate) fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_) => value.to_string(),
    }
}

pub(crate) fn list<'a>(says: &'a Value, field: &str) -> &'a [Value] {
    says.get(field)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub(crate) fn is_true(says: &Value, field: &str) -> bool {
    says.get(field).and_then(Value::as_bool) == Some(true)
}

/// What people see: in one line, and never empty.
pub(crate) fn name_of(name: Option<&Value>) -> String {
    let name = for_people(&name.map(text_of).unwrap_or_default());
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        "unnamed".to_owned()
    } else {
        name
    }
}

/// A variable as Postman has it.
struct Row {
    key: String,
    value: String,
    is_secret: bool,
    /// What another program's files say: here alone it is not known to be one, and the others
    /// that have a part of its value.
    is_secret_elsewhere: bool,
    with: Vec<String>,
}

/// The variables of `rows`, once each: the last one that is on.
fn given(rows: &[Value], reader: &mut Reader, place: &[String]) -> Vec<Row> {
    let mut found: Vec<Row> = Vec::new();
    for row in rows {
        let key = row.get("key").or_else(|| row.get("id"));
        let key = key.map(text_of).unwrap_or_default().trim().to_owned();
        if key.is_empty() {
            continue;
        }
        let is_off =
            is_true(row, "disabled") || row.get("enabled").and_then(Value::as_bool) == Some(false);
        if is_off {
            reader.leave_out(place, What::VariableOff(for_people(&key)));
            continue;
        }
        found.retain(|other| other.key != key);
        found.push(Row {
            value: row.get("value").map(text_of).unwrap_or_default(),
            is_secret: row.get("type").and_then(Value::as_str) == Some("secret"),
            is_secret_elsewhere: reader.has_more && is_true(row, "secretElsewhere"),
            with: list(row, "with")
                .iter()
                .filter(|_| reader.has_more)
                .map(text_of)
                .collect(),
            key,
        });
    }
    found
}

fn row<'a>(rows: &'a [Row], key: &str) -> Option<&'a Row> {
    rows.iter().find(|row| row.key == key)
}

/// A collection, with its variables and the names of all that it uses.
struct Read<'a> {
    says: &'a Value,
    name: String,
    rows: Vec<Row>,
    uses: BTreeSet<String>,
}

impl<'a> Read<'a> {
    fn new(says: &'a Value, environments: &[(String, Vec<Row>)], reader: &mut Reader) -> Self {
        let name = name_of(says.get("info").and_then(|info| info.get("name")));
        let rows = given(list(says, "variable"), reader, std::slice::from_ref(&name));
        let written = says.to_string();
        let mut uses: BTreeSet<String> = rows.iter().map(|row| row.key.clone()).collect();
        let mut left: Vec<String> = named(&written).collect();
        while let Some(key) = left.pop() {
            // What an environment gives it can have others.
            let values = environments.iter().filter_map(|(_, rows)| row(rows, &key));
            if uses.insert(key.clone()) || row(&rows, &key).is_some() {
                let more = values.flat_map(|row| named(&row.value));
                left.extend(more.filter(|other| !uses.contains(other)));
            }
        }
        Self {
            says,
            name,
            rows,
            uses,
        }
    }
}

fn named(text: &str) -> impl Iterator<Item = String> {
    named_in(text).into_iter().map(|(_, name)| name.to_owned())
}

/// The variables that each collection has to have as its own: in Postman one never sees another's.
/// Those of an environment are of them all, but for the ones whose value has one of these.
fn apart(collections: &[Read<'_>], environments: &[(String, Vec<Row>)]) -> BTreeSet<String> {
    let mut apart = BTreeSet::new();
    let Some((first, others)) = collections.split_first() else {
        return apart;
    };
    if others.is_empty() {
        return apart;
    }
    for key in collections
        .iter()
        .flat_map(|one| &one.rows)
        .map(|row| &row.key)
    {
        let is_an_environments = !environments.is_empty()
            && environments
                .iter()
                .all(|(_, rows)| row(rows, key).is_some());
        let value = |one: &Read<'_>| row(&one.rows, key).map(|row| row.value.clone());
        let there = value(first);
        let is_the_same = there.is_some() && others.iter().all(|one| value(one) == there);
        if !is_an_environments && !is_the_same {
            apart.insert(key.clone());
        }
    }
    let rows = collections.iter().map(|one| &one.rows);
    let rows = rows.chain(environments.iter().map(|(_, rows)| rows));
    let rows: Vec<&Row> = rows.flatten().collect();
    loop {
        let before = apart.len();
        for row in &rows {
            if named(&row.value).any(|name| apart.contains(&name)) {
                apart.insert(row.key.clone());
            }
        }
        if apart.len() == before {
            return apart;
        }
    }
}

/// What an environment has here: its own variables, which win over a collection's, as in
/// Postman, and the ones of the collections. Here a variable is always of an environment.
fn all_of(rows: &[Row], collections: &[Read<'_>], reader: &mut Reader) -> Vec<Given> {
    let mut found: Vec<Given> = Vec::new();
    let mut there: BTreeSet<String> = BTreeSet::new();
    let mut add = |reader: &mut Reader, row: &Row, is_environments: bool| {
        let name = reader.names.of(&row.key);
        if there.insert(name.clone()) {
            found.push(Given {
                value: reader.names.written(&row.value),
                is_secret: row.is_secret,
                is_secret_elsewhere: row.is_secret_elsewhere,
                with: row.with.iter().map(|name| reader.names.of(name)).collect(),
                of_environment: is_environments.then(|| row.key.clone()),
                name,
            });
        }
    };
    let is_used = |row: &Row| collections.iter().any(|one| one.uses.contains(&row.key));
    for row in rows {
        // One that is of each, and that none has.
        if !reader.names.apart.contains(&row.key) || !is_used(row) {
            add(reader, row, true);
        }
    }
    for (number, one) in collections.iter().enumerate() {
        reader.names.are_of(number, &one.name);
        for row in rows.iter().filter(|row| one.uses.contains(&row.key)) {
            add(reader, row, true);
        }
        for row in &one.rows {
            add(reader, row, false);
        }
    }
    found
}

pub(crate) fn put_together(collections: &[Value], environments: &[Value]) -> Import {
    put_together_with(Reader::default(), collections, environments)
}

/// The same, of what another program's files say, written as Postman's: a folder can have
/// headers, and what is sent, how long to wait.
pub(crate) fn put_together_more(collections: &[Value], environments: &[Value]) -> Import {
    let reader = Reader {
        has_more: true,
        ..Reader::default()
    };
    put_together_with(reader, collections, environments)
}

fn put_together_with(mut reader: Reader, collections: &[Value], environments: &[Value]) -> Import {
    let mut theirs: Vec<(String, Vec<Row>)> = Vec::new();
    for says in environments {
        let name = name_of(says.get("name"));
        let place = std::slice::from_ref(&name);
        let rows = given(list(says, "values"), &mut reader, place);
        theirs.push((name, rows));
    }
    let collections: Vec<Read<'_>> = collections
        .iter()
        .map(|says| Read::new(says, &theirs, &mut reader))
        .collect();
    reader.names.apart = apart(&collections, &theirs);
    if theirs.is_empty() {
        let first = collections.first().map(|one| one.name.clone());
        theirs.push((first.unwrap_or_else(|| name_of(None)), Vec::new()));
    }
    if let Some(first) = collections.first() {
        reader.names.are_of(0, &first.name);
    }
    let mut own: Vec<(String, Vec<Given>)> = Vec::new();
    for (name, rows) in theirs {
        let rows = all_of(&rows, &collections, &mut reader);
        own.push((name, rows));
    }
    reader.hosts = without_a_scheme(&own);
    let collections: Vec<_> = collections
        .iter()
        .enumerate()
        .map(|(number, one)| {
            reader.names.are_of(number, &one.name);
            reader.collection(one.says)
        })
        .collect();

    let mut built = Vec::new();
    let uses = Uses::new(&reader.taken_out, reader.servers.clone());
    for (name, rows) in &mut own {
        for one in without_users(rows, &uses.servers) {
            reader.leave_out(std::slice::from_ref(name), What::UserOfServer(one));
        }
    }
    let all = worth_of_all(&own, &uses);
    for ((name, _), (found, without)) in own.into_iter().zip(all) {
        for one in without {
            reader.leave_out(std::slice::from_ref(&name), What::Nested(one));
        }
        let taken_out = reader.taken_out.variables.iter();
        let taken_out = taken_out.map(|one| (one.name.clone(), one.worth.clone()));
        let mut variables = Vec::new();
        for (variable, mut worth) in found.into_iter().chain(taken_out).collect::<Vec<_>>() {
            if !has_room(&worth) {
                worth = Worth::Asked;
                let what = What::TooLong(variable.clone());
                reader.leave_out(std::slice::from_ref(&name), what);
            }
            if let Worth::Text(text) = &worth
                && is_secret_in_query(&variable, text)
            {
                let what = What::SecretOfServer(variable.clone());
                reader.leave_out(std::slice::from_ref(&name), what);
            }
            variables.push(NewVariable {
                name: variable,
                worth,
            });
        }
        built.push(NewEnvironment { name, variables });
    }
    // One made only to have the variables, when there are none.
    if environments.is_empty() {
        built.retain(|one| !one.variables.is_empty());
    }
    let all = built.iter().flat_map(|one| &one.variables);
    let with_one: BTreeSet<&String> = all.map(|variable| &variable.name).collect();
    let no_value = reader.used.iter().filter(|name| !with_one.contains(name));
    let no_value = no_value.cloned().collect();
    let renamed = std::mem::take(&mut reader.names.changed);
    let mut left_out = reader.left_out;
    left_out.extend(renamed);
    Import {
        collections,
        environments: built,
        left_out,
        no_value,
    }
}

/// Whether the system's keychain can have it: the one of Windows has 2,560 bytes, in UTF-16.
fn has_room(worth: &Worth) -> bool {
    match worth {
        Worth::Secret(secret) => !cfg!(windows) || secret.expose().encode_utf16().count() <= 1280,
        Worth::Text(_) | Worth::Asked => true,
    }
}

/// The variables that are a host with no scheme wherever they have a value: Postman sends to
/// `http://` then, and here an address says it.
fn without_a_scheme(environments: &[(String, Vec<Given>)]) -> BTreeSet<String> {
    let mut found: BTreeMap<String, bool> = BTreeMap::new();
    for (_, rows) in environments {
        for (name, worth) in worth(rows, &Uses::default()).0 {
            let value = match &worth {
                Worth::Text(text) => text.trim(),
                Worth::Secret(secret) => secret.expose().trim(),
                Worth::Asked => "",
            };
            if !value.is_empty() {
                let is_one = !value.contains("://");
                *found.entry(name).or_insert(true) &= is_one;
            }
        }
    }
    let ones = found.into_iter().filter(|(_, is_one)| *is_one);
    ones.map(|(name, _)| name).collect()
}

/// What the variables of `texts` are called.
pub(super) fn used_in<'a>(texts: impl IntoIterator<Item = &'a str>, used: &mut BTreeSet<String>) {
    for text in texts {
        used.extend(variable_names(text).into_iter().map(str::to_owned));
    }
}
