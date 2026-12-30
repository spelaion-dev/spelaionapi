//! Our entry in a TOML file: `[mcp_servers.spelaionapi]`.

use ::toml::{Table, Value as Read};
use toml_edit::{Array, DocumentMut, Item, TableLike, Value};

use super::{ClientFileError, Entry, Program, SERVER_NAME, with_ends_of};

const SERVERS: &str = "mcp_servers";

pub(super) fn by_hand(program: &Program) -> String {
    let mut document = DocumentMut::new();
    // A new document has room for it.
    let _ = put(&mut document, program);
    document.to_string()
}

pub(super) fn entry(body: &str) -> Result<Option<Entry>, ClientFileError> {
    let file = read(body)?;
    let Some(servers) = file.get(SERVERS) else {
        return Ok(None);
    };
    let servers = servers.as_table().ok_or(ClientFileError::Unexpected)?;
    Ok(servers.get(SERVER_NAME).map(|entry| Entry {
        command: entry
            .get("command")
            .and_then(Read::as_str)
            .map(str::to_owned),
        args: entry.get("args").and_then(Read::as_array).and_then(|args| {
            let args = args.iter().map(|arg| arg.as_str().map(str::to_owned));
            args.collect()
        }),
        is_off: entry.get("enabled").and_then(Read::as_bool) == Some(false),
    }))
}

/// All that the file says but our entry.
pub(super) fn others(body: &str) -> Result<Table, ClientFileError> {
    let mut file = read(body)?;
    if let Some(Read::Table(servers)) = file.get_mut(SERVERS) {
        servers.remove(SERVER_NAME);
        if servers.is_empty() {
            file.remove(SERVERS);
        }
    }
    Ok(file)
}

pub(super) fn with_entry(body: &str, program: &Program) -> Result<String, ClientFileError> {
    let mut document: DocumentMut = body
        .parse()
        .map_err(|error: toml_edit::TomlError| not_valid(body, error.span()))?;
    put(&mut document, program)?;
    Ok(with_ends_of(body, document.to_string()))
}

fn read(body: &str) -> Result<Table, ClientFileError> {
    body.parse()
        .map_err(|error: ::toml::de::Error| not_valid(body, error.span()))
}

fn not_valid(body: &str, span: Option<std::ops::Range<usize>>) -> ClientFileError {
    let at = span.map_or(0, |span| span.start.min(body.len()));
    let before = &body.as_bytes()[..at];
    let line = 1 + before.iter().filter(|byte| **byte == b'\n').count();
    ClientFileError::NotValid { line }
}

fn put(document: &mut DocumentMut, program: &Program) -> Result<(), ClientFileError> {
    let servers = document.entry(SERVERS).or_insert_with(|| {
        let mut servers = toml_edit::Table::new();
        servers.set_implicit(true);
        Item::Table(servers)
    });
    let servers = servers
        .as_table_like_mut()
        .ok_or(ClientFileError::Unexpected)?;
    if !servers.get(SERVER_NAME).is_some_and(Item::is_table_like) {
        servers.insert(SERVER_NAME, toml_edit::table());
    }
    let entry = servers
        .get_mut(SERVER_NAME)
        .and_then(Item::as_table_like_mut)
        .ok_or(ClientFileError::Unexpected)?;
    set(entry, "command", program.command.as_str().into());
    let args: Array = program.args.iter().map(String::as_str).collect();
    set(entry, "args", args.into());
    Ok(())
}

/// Its comment stays.
fn set(entry: &mut dyn TableLike, key: &str, mut value: Value) {
    if let Some(old) = entry.get_mut(key).and_then(Item::as_value_mut) {
        *value.decor_mut() = old.decor().clone();
        *old = value;
    } else {
        entry.insert(key, Item::Value(value));
    }
}
