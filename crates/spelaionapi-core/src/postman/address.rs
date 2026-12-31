//! An address of Postman's: where it starts, its path with each `:name`, and its query.

use std::collections::BTreeMap;

use serde_json::Value;
use url::form_urlencoded;

use super::reading::{list, text_of};
use super::variables::Names;
use crate::collections::{around_variables, is_variable_name, split_address, start_of_address};
use crate::made_up;

/// An address in its parts, with its variables as they are called here.
pub(super) struct Address {
    /// With neither its query nor who sends it.
    pub whole: String,
    /// As it is written, when the address does not have its parameters apart.
    pub query: Option<String>,
    /// The value of each `{name}`.
    pub path: BTreeMap<String, String>,
    /// The user and the password that it had.
    pub user: Option<(String, String)>,
    pub has_fragment: bool,
}

/// The address `url` of a request: a text, or an object that has it in parts too.
pub(super) fn read(url: &Value, names: &mut Names) -> Address {
    let raw = match url.get("raw") {
        Some(raw) => text_of(raw),
        None if url.is_object() => from_parts(url),
        None => text_of(url),
    };
    let (server, rest) = raw.trim().split_at(start_of_address(raw.trim()).len());
    let raw = names.all_variables(server) + &names.written(rest);
    let (raw, fragment) = match raw.split_once('#') {
        Some((before, after)) => (before.to_owned(), !after.is_empty()),
        None => (raw, false),
    };
    let (address, query) = match raw.split_once('?') {
        Some((address, query)) => (address.to_owned(), Some(query.to_owned())),
        None => (raw, None),
    };
    let address = with_scheme(address);
    let mut read = Address {
        whole: String::new(),
        query,
        path: BTreeMap::new(),
        user: None,
        has_fragment: fragment,
    };
    let Some((authority, path)) = split_address(&address) else {
        read.whole = address;
        return read;
    };
    let scheme = &address[..address.len() - authority.len() - path.len()];
    read.whole.push_str(scheme);
    match authority.rsplit_once('@') {
        Some((user, host)) => {
            let (user, password) = user.split_once(':').unwrap_or((user, ""));
            read.user = Some((of_a_user(user), of_a_user(password)));
            read.whole.push_str(host);
        }
        None => read.whole.push_str(authority),
    }
    for piece in path.split_inclusive('/') {
        let (segment, sign) = piece
            .strip_suffix('/')
            .map_or((piece, ""), |segment| (segment, "/"));
        match segment.strip_prefix(':').filter(|name| !name.is_empty()) {
            Some(name) => {
                let own = as_path_name(name);
                read.whole.push_str(&format!("{{{own}}}"));
                let is_it = |one: &&Value| one.get("key").map(text_of).as_deref() == Some(name);
                let value = list(url, "variable").iter().find(is_it);
                let value = value.and_then(|one| one.get("value")).map(text_of);
                let value = names.written(&value.unwrap_or_default());
                read.path.insert(own, value);
            }
            // A brace is no name's there.
            None => read.whole.push_str(&around_variables(segment, |text| {
                text.replace('{', "%7B").replace('}', "%7D")
            })),
        }
        read.whole.push_str(sign);
    }
    read
}

fn as_path_name(name: &str) -> String {
    if is_variable_name(name) {
        return name.to_owned();
    }
    let one = |letter: char| {
        if letter.is_ascii_alphanumeric() || matches!(letter, '_' | '-' | '.') {
            letter
        } else {
            '_'
        }
    };
    name.chars().map(one).collect()
}

/// Postman sends to `http://` what does not say it. One with a scheme that is not here stays.
fn with_scheme(address: String) -> String {
    if address.is_empty() || address.contains("://") || address.starts_with("{{") {
        return address;
    }
    format!("http://{}", address.trim_start_matches('/'))
}

fn from_parts(url: &Value) -> String {
    let joined = |field: &str, sign: &str| match url.get(field) {
        Some(Value::Array(parts)) => {
            let one = |part: &Value| part.get("value").map_or_else(|| text_of(part), text_of);
            parts.iter().map(one).collect::<Vec<_>>().join(sign)
        }
        Some(text) => text_of(text),
        None => String::new(),
    };
    let mut raw = joined("protocol", "");
    if !raw.is_empty() {
        raw.push_str("://");
    }
    raw.push_str(&joined("host", "."));
    if let Some(port) = url.get("port").map(text_of).filter(|port| !port.is_empty()) {
        raw.push(':');
        raw.push_str(&port);
    }
    let path = joined("path", "/");
    if !path.is_empty() {
        raw.push('/');
        raw.push_str(path.trim_start_matches('/'));
    }
    raw
}

/// A name or a value of a query, which is encoded again when it is sent.
pub(super) fn decoded(text: &str) -> String {
    let one = made_up::for_a_form(text);
    let one = one.replace('&', "%26").replace('=', "%3D");
    // Whole when it is no text: a byte that is lost cannot be sent.
    let read = form_urlencoded::parse(one.as_bytes()).next();
    match read {
        Some((read, _)) if !read.contains(char::REPLACEMENT_CHARACTER) => read.into_owned(),
        Some(_) | None => text.to_owned(),
    }
}

/// The same before a host, where a `+` is itself.
fn of_a_user(text: &str) -> String {
    decoded(&text.replace('+', "%2B"))
}

/// The parameters of `query`, as it is written: each with its value, if it has one.
pub(super) fn parameters(query: &str) -> Vec<(String, Option<String>)> {
    let one = |part: &str| match part.split_once('=') {
        Some((name, value)) => (decoded(name), Some(decoded(value))),
        None => (decoded(part), None),
    };
    let parts = query.split('&').filter(|part| !part.is_empty());
    parts.map(one).collect()
}
