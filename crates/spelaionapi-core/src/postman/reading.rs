//! What each file of Postman's is, and what it has. They come from anybody: what is not as it
//! should be is left out, and never stops the rest of its file.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::Path;

use serde_json::Value;

use super::requests::{Reader, go_after_one_address};
use super::secret_places::{Sensitive, for_people};
use super::together::{One, Shared, secrets_of};
use super::variables::{
    Given, Uses, is_secret_in_query, named_in, without_users, worth, worth_of_all,
};
use super::work::{A_ROW, Work};
use super::{Import, NewEnvironment, NewFolder, NewVariable, What, Worth, starts};
use crate::collections::variable_names;

/// Why a file cannot be imported: one of Postman's, or of the other programs', or an OpenAPI
/// (`importing`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotPostman {
    #[error("it is not a JSON: {detail}")]
    NotJson { detail: String },
    #[error("it is not a YAML: {detail}")]
    NotYaml { detail: String },
    #[error("it is neither a collection nor an environment that can be read, nor an OpenAPI")]
    Neither,
    #[error("it is a collection of the format v1: export it as v2.1")]
    OldFormat,
    #[error("it has more than {} MB", LARGEST / 1024 / 1024)]
    TooLarge,
    #[error("it has more files, or folders in folders, than a collection has")]
    TooMany,
    #[error("it cannot be read: {detail}")]
    Unreadable { detail: String },
    #[error("it is a Swagger 2.0, and only OpenAPI 3.0, 3.1 and 3.2 are read")]
    Swagger,
    #[error("it is an OpenAPI {version}, and only 3.0, 3.1 and 3.2 are read")]
    OpenapiVersion { version: String },
    #[error("it describes more than can be written")]
    SaysTooMuch,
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
    put_together(&collections, &environments).map_err(|problem| NotRead {
        file: files
            .first()
            .map(|(file, _)| file.clone())
            .unwrap_or_default(),
        problem,
    })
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
    // Thunder Client's has the list too, with no order apart and its name called in another way.
    let is_old = says.get("order").is_some() || says.get("name").is_some_and(Value::is_string);
    if is_old && says.get("requests").is_some_and(Value::is_array) {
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
    /// What another program's files say: here alone it is not known to be one, and the others
    /// that have a part of its value.
    is_secret_elsewhere: bool,
    with: Vec<String>,
}

/// The variables of a file, once each: the last one that is on.
#[derive(Default)]
struct Rows {
    all: Vec<Row>,
    by_key: BTreeMap<String, usize>,
    /// The ones that it says that are a secret, any of the times that it says them: also where
    /// they are off.
    secrets: BTreeSet<String>,
}

impl Rows {
    fn new(rows: &[Value], reader: &mut Reader, place: &[String]) -> Self {
        let mut found = Self::default();
        for row in rows {
            let key = row.get("key").or_else(|| row.get("id"));
            let key = key.map(text_of).unwrap_or_default().trim().to_owned();
            if key.is_empty() {
                continue;
            }
            if row.get("type").and_then(Value::as_str) == Some("secret") {
                found.secrets.insert(key.clone());
            }
            let is_off = is_true(row, "disabled")
                || row.get("enabled").and_then(Value::as_bool) == Some(false);
            if is_off {
                reader.leave_out(place, What::VariableOff(for_people(&key)));
                continue;
            }
            let value = row.get("value").map(text_of).unwrap_or_default();
            found.all.push(Row {
                key,
                value,
                is_secret_elsewhere: reader.has_more && is_true(row, "secretElsewhere"),
                with: list(row, "with")
                    .iter()
                    .filter(|_| reader.has_more)
                    .map(text_of)
                    .collect(),
            });
        }
        let mut last: BTreeMap<String, usize> = BTreeMap::new();
        for (at, row) in found.all.iter().enumerate() {
            last.insert(row.key.clone(), at);
        }
        let mut at = 0;
        found.all.retain(|row| {
            at += 1;
            last.get(&row.key) == Some(&(at - 1))
        });
        let keys = found.all.iter().enumerate();
        found.by_key = keys.map(|(at, row)| (row.key.clone(), at)).collect();
        found
    }

    fn get(&self, key: &str) -> Option<&Row> {
        self.all.get(*self.by_key.get(key)?)
    }

    fn is_secret(&self, key: &str) -> bool {
        self.secrets.contains(key)
    }
}

/// A collection, with its variables and the names of all that it uses.
struct Read<'a> {
    says: &'a Value,
    name: String,
    rows: Rows,
    uses: BTreeSet<String>,
}

impl<'a> Read<'a> {
    fn new(says: &'a Value, environments: &[(String, Rows)], reader: &mut Reader) -> Self {
        let name = name_of(says.get("info").and_then(|info| info.get("name")));
        let rows = Rows::new(list(says, "variable"), reader, std::slice::from_ref(&name));
        let written = says.to_string();
        let mut uses: BTreeSet<String> = rows.all.iter().map(|row| row.key.clone()).collect();
        let mut left: BTreeSet<String> = named(&written).collect();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        while let Some(key) = left.pop_first() {
            // What an environment gives it can have others.
            let values = environments.iter().filter_map(|(_, rows)| rows.get(&key));
            let values: Vec<&str> = values.map(|row| row.value.as_str()).collect();
            let letters: usize = values.iter().map(|value| value.len()).sum();
            if reader.work.adds(environments.len() + letters) {
                break;
            }
            let more = values.into_iter().flat_map(named);
            left.extend(more.filter(|other| !uses.contains(other) && !seen.contains(other)));
            uses.insert(key.clone());
            seen.insert(key);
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
fn apart(
    collections: &[Read<'_>],
    environments: &[(String, Rows)],
    work: &mut Work,
) -> BTreeSet<String> {
    let mut apart = BTreeSet::new();
    let Some((first, others)) = collections.split_first() else {
        return apart;
    };
    if others.is_empty() {
        return apart;
    }
    let keys = collections.iter().flat_map(|one| &one.rows.all);
    let keys: BTreeSet<&String> = keys.map(|row| &row.key).collect();
    for key in keys {
        if work.adds(environments.len() + collections.len()) {
            return apart;
        }
        let is_an_environments = !environments.is_empty()
            && environments.iter().all(|(_, rows)| rows.get(key).is_some());
        let value = |one: &Read<'_>| one.rows.get(key).map(|row| row.value.clone());
        let there = value(first);
        let is_the_same = there.is_some() && others.iter().all(|one| value(one) == there);
        if !is_an_environments && !is_the_same {
            apart.insert(key.clone());
        }
    }
    // And the ones that have one of those in their value.
    let mut users: BTreeMap<String, Vec<&String>> = BTreeMap::new();
    let rows = collections.iter().map(|one| &one.rows);
    let rows = rows.chain(environments.iter().map(|(_, rows)| rows));
    for row in rows.flat_map(|rows| &rows.all) {
        for name in named(&row.value) {
            users.entry(name).or_default().push(&row.key);
        }
    }
    let mut left: Vec<String> = apart.iter().cloned().collect();
    while let Some(name) = left.pop() {
        for user in users.remove(&name).unwrap_or_default() {
            if apart.insert(user.clone()) {
                left.push(user.clone());
            }
        }
    }
    apart
}

/// What an environment has here: its own variables, which win over a collection's, as in
/// Postman, and the ones of the collections. Here a variable is always of an environment. One
/// that is a secret for any of them is so, whoever says it again without saying that: only
/// another value, of another collection, is another thing.
fn all_of(
    rows: &Rows,
    collections: &[Read<'_>],
    reader: &mut Reader,
    written: &mut Work,
) -> Vec<Given> {
    let mut found: Vec<Given> = Vec::new();
    let mut there: BTreeSet<String> = BTreeSet::new();
    let mut add = |reader: &mut Reader, row: &Row, is_secret: bool, is_environments: bool| {
        let name = reader.names.of(&row.key);
        if !written.is_too_much() && there.insert(name.clone()) {
            written.writes(row.value.len());
            found.push(Given {
                value: reader.names.all_variables(&row.value),
                is_secret,
                is_secret_elsewhere: row.is_secret_elsewhere,
                with: row.with.iter().map(|name| reader.names.of(name)).collect(),
                of_environment: is_environments.then(|| row.key.clone()),
                name,
            });
        }
    };
    let is_secret = |row: &Row, is_environments: bool| {
        let is_it = |one: &Read<'_>| {
            let is_the_same = |own: &Row| own.value == row.value;
            one.rows.is_secret(&row.key)
                && (is_environments || one.rows.get(&row.key).is_none_or(is_the_same))
        };
        rows.is_secret(&row.key) || collections.iter().any(is_it)
    };
    let is_used = |row: &Row| collections.iter().any(|one| one.uses.contains(&row.key));
    for row in &rows.all {
        reader.work.adds(collections.len());
        // One that is of each, and that none has.
        if !reader.names.apart.contains(&row.key) || !is_used(row) {
            add(reader, row, is_secret(row, true), true);
        }
    }
    for (number, one) in collections.iter().enumerate() {
        let len = rows.all.len() + one.rows.all.len();
        if reader.work.adds(len.saturating_mul(collections.len())) {
            break;
        }
        reader.names.are_of(number, &one.name);
        for row in rows.all.iter().filter(|row| one.uses.contains(&row.key)) {
            add(reader, row, is_secret(row, true), true);
        }
        for row in &one.rows.all {
            add(reader, row, is_secret(row, false), false);
        }
    }
    found
}

pub(crate) fn put_together(
    collections: &[Value],
    environments: &[Value],
) -> Result<Import, NotPostman> {
    let (reader, nothing) = (Reader::default(), Shared::default());
    let marked = Marked {
        sensitive: &BTreeSet::new(),
        made_of: &BTreeMap::new(),
    };
    let all = read(reader, collections, environments, nothing, marked)?;
    imported(all)
}

/// The same, of what another program's files say, written as Postman's: a folder can have
/// headers, and what is sent, how long to wait. `shared` is what others have too, and what is a
/// secret waits for them.
pub(crate) fn read_more(
    collections: &[Value],
    environments: &[Value],
    shared: Shared,
    marked: Marked<'_>,
) -> Result<Arriving, NotPostman> {
    let reader = Reader {
        has_more: true,
        ..Reader::default()
    };
    read(reader, collections, environments, shared, marked)
}

/// What another program's files say of what is a secret, that is not in what is written as
/// Postman's.
#[derive(Clone, Copy)]
pub(crate) struct Marked<'a> {
    /// What was in the place of a credential, also when it is not in the collections.
    pub sensitive: &'a BTreeSet<Sensitive>,
    /// The variables that each one that is worked out is made of.
    pub made_of: &'a BTreeMap<String, BTreeSet<String>>,
}

/// What is read, before it is decided what is a secret.
pub(crate) struct Arriving {
    reader: Reader,
    collections: Vec<NewFolder>,
    /// Each environment, with all its variables.
    own: Vec<(String, Vec<Given>)>,
    /// Whether the files have one: if not, there is one made to have the variables.
    has_environments: bool,
    uses: Uses,
    /// What is there at once.
    written: Work,
    shared: Shared,
    /// The variables with no environment, when others have some of them too.
    base: Vec<Given>,
    /// Those that are a secret in each environment for what the others say.
    secrets: Vec<BTreeSet<String>>,
}

/// Decides what is a secret of what `all` have in common.
pub(crate) fn agree(all: &mut [Arriving]) -> Result<(), NotPostman> {
    let has_shared =
        |one: &&mut Arriving| one.shared.environments > 0 || !one.shared.names.is_empty();
    let mut all: Vec<&mut Arriving> = all.iter_mut().filter(has_shared).collect();
    let ones: Vec<One<'_>> = all
        .iter()
        .map(|one| One {
            shared: &one.shared,
            uses: &one.uses,
            environments: &one.own,
            base: &one.base,
            has_none: !one.has_environments,
        })
        .collect();
    let secrets = secrets_of(&ones)?;
    for (one, secrets) in all.iter_mut().zip(secrets) {
        one.secrets = secrets;
    }
    Ok(())
}

fn read(
    mut reader: Reader,
    collections: &[Value],
    environments: &[Value],
    mut shared: Shared,
    marked: Marked<'_>,
) -> Result<Arriving, NotPostman> {
    let mut theirs: Vec<(String, Rows)> = Vec::new();
    for says in environments {
        let name = name_of(says.get("name"));
        let place = std::slice::from_ref(&name);
        let rows = Rows::new(list(says, "values"), &mut reader, place);
        theirs.push((name, rows));
    }
    let collections: Vec<Read<'_>> = collections
        .iter()
        .map(|says| Read::new(says, &theirs, &mut reader))
        .collect();
    reader.names.apart = apart(&collections, &theirs, &mut reader.work);
    if theirs.is_empty() {
        let first = collections.first().map(|one| one.name.clone());
        theirs.push((first.unwrap_or_else(|| name_of(None)), Rows::default()));
    }
    if let Some(first) = collections.first() {
        reader.names.are_of(0, &first.name);
    }
    let mut own: Vec<(String, Vec<Given>)> = Vec::new();
    // All of them are there at once.
    let mut written = Work::default();
    for (name, rows) in theirs {
        let rows = all_of(&rows, &collections, &mut reader, &mut written);
        if reader.work.is_too_much() || written.is_too_much() {
            return Err(NotPostman::TooLarge);
        }
        own.push((name, rows));
    }
    let mut base = Vec::new();
    if !shared.names.is_empty() {
        base = all_of(&Rows::default(), &collections, &mut reader, &mut written);
        if reader.work.is_too_much() || written.is_too_much() {
            return Err(NotPostman::TooLarge);
        }
        let names = shared.names.values_mut();
        for name in names.chain(shared.instead.values_mut()) {
            *name = reader.names.of(name);
        }
    }
    reader.hosts = without_a_scheme(&own, &mut reader.work);
    let collections: Vec<_> = collections
        .iter()
        .enumerate()
        .map(|(number, one)| {
            reader.names.are_of(number, &one.name);
            reader.collection(one.says)
        })
        .collect();
    for one in &collections {
        reader.note_used(one);
    }
    for one in marked.sensitive {
        reader.marks(one);
    }
    reader.marks_what_is_given(marked.made_of);
    let uses = Uses::new(&reader.taken_out, reader.servers.clone());
    for (name, rows) in &mut own {
        for one in without_users(rows, &uses.servers) {
            reader.leave_out(std::slice::from_ref(name), What::UserOfServer(one));
        }
    }
    Ok(Arriving {
        reader,
        collections,
        own,
        has_environments: !environments.is_empty(),
        uses,
        written,
        shared,
        base,
        secrets: Vec::new(),
    })
}

/// What is read, with each variable as a secret or in clear.
pub(crate) fn imported(arriving: Arriving) -> Result<Import, NotPostman> {
    let Arriving {
        mut reader,
        mut collections,
        mut own,
        has_environments,
        mut uses,
        mut written,
        secrets,
        ..
    } = arriving;
    let mut built = Vec::new();
    let mut all = worth_of_all(&own, &uses, &secrets, &mut reader.work);
    let starts = starts::write(&mut collections, &all, &mut reader);
    if reader.work.is_too_much() {
        return Err(NotPostman::TooLarge);
    }
    if !starts.is_empty() {
        for (_, rows) in &mut own {
            for one in &starts {
                if written.writes(one.value.len()) {
                    return Err(NotPostman::TooLarge);
                }
                rows.push(one.clone());
            }
        }
        // Those say which server is asked now.
        reader.used.clear();
        reader.servers.clear();
        for one in &collections {
            reader.note_used(one);
        }
        uses.servers = reader.servers.clone();
        all = worth_of_all(&own, &uses, &secrets, &mut reader.work);
    }
    // What was taken out is of each environment too.
    let taken_out = reader.taken_out.variables.len().saturating_mul(own.len());
    if reader.work.is_too_much() || written.adds(taken_out.saturating_mul(A_ROW)) {
        return Err(NotPostman::TooLarge);
    }
    for one in &mut collections {
        go_after_one_address(one, &mut reader.work);
    }
    if reader.work.is_too_much() {
        return Err(NotPostman::TooLarge);
    }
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
    if !has_environments {
        built.retain(|one| !one.variables.is_empty());
    }
    let all = built.iter().flat_map(|one| &one.variables);
    let with_one: BTreeSet<&String> = all.map(|variable| &variable.name).collect();
    let no_value = reader.used.iter().filter(|name| !with_one.contains(name));
    let no_value = no_value.cloned().collect();
    let renamed = std::mem::take(&mut reader.names.changed);
    let mut left_out = reader.left_out;
    left_out.extend(renamed);
    Ok(Import {
        collections,
        environments: built,
        left_out,
        no_value,
    })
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
fn without_a_scheme(environments: &[(String, Vec<Given>)], work: &mut Work) -> BTreeSet<String> {
    let mut found: BTreeMap<String, bool> = BTreeMap::new();
    for (_, rows) in environments {
        let mut written = Work::default();
        let worths = worth(rows, &Uses::default(), &mut written).0;
        work.did(&written);
        for (name, worth) in worths {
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
