//! A collection as Postman has it (v2.1), with a file for each environment. What the import
//! reads (`crate::postman`) is what is written here: one exported and imported is the same.

use std::collections::BTreeSet;

use serde_json::{Map, Value as Json, json};

use super::whole::{Each, Whole, in_query, replace_name, start_and_path, whole};
use super::{Clean, Given, NewFile, What, free, plain};
use crate::collections::{
    ApiKeyPlace, Auth, Body, Content, Defaults, Folder, Options, Part, Request, Row,
    around_variables, as_file_name, encoded_in_path, has_mistyped, variable_names,
};
use crate::environments::Value;

const SCHEMA: &str = "https://schema.getpostman.com/json/collection/v2.1.0/collection.json";

/// The methods that Postman sends with no body, unless it is told to.
const NO_BODY: [&str; 5] = ["GET", "HEAD", "COPY", "PURGE", "UNLOCK"];

pub(super) fn write(clean: &mut Clean) -> Vec<NewFile> {
    let folder = clean.folder().clone();
    let mut says = item(clean, &folder, &mut Vec::new(), &Auth::None);
    says.remove("name");
    let mut info = json!({ "name": folder.name(), "schema": SCHEMA });
    if let Some(description) = says.remove("description") {
        info["description"] = description;
    }
    says.insert("info".into(), info);
    if clean.environments.is_empty() {
        // Whoever opens it sees them, and gives them their value.
        let one = |name: &String| json!({ "key": name, "value": "", "type": "string" });
        let secrets: Vec<Json> = clean.secrets_used().iter().map(one).collect();
        if !secrets.is_empty() {
            says.insert("variable".into(), secrets.into());
        }
    }
    let own = as_file_name(folder.name());
    let mut files = vec![NewFile::json(
        format!("{own}.postman_collection.json"),
        &says,
    )];
    let mut taken = BTreeSet::new();
    for one in clean.environments.clone() {
        let own = free(&mut taken, &as_file_name(one.name()));
        let name = format!("{own}.postman_environment.json");
        files.push(NewFile::json(name, &environment(clean, &one)));
    }
    files
}

fn environment(clean: &mut Clean, given: &Given) -> Json {
    let place = [given.name().to_owned()];
    clean.leave_out_settings(given);
    let servers = clean.servers();
    let mut values = Vec::new();
    for (name, value) in &given.says.variables {
        let (kind, worth) = match value {
            Value::Secret(_) => ("secret", String::new()),
            Value::Text(text) => {
                let worth = plain(text).unwrap_or_else(|| {
                    clean.leave_out(&place, What::EachPersons(name.clone()));
                    String::new()
                });
                ("default", worth)
            }
        };
        // `https://host/` and `/orders`: there one goes after the other as they are.
        let worth = if servers.contains(name) {
            worth.trim_end_matches('/').to_owned()
        } else {
            worth
        };
        values.push(json!({ "key": name, "value": worth, "type": kind, "enabled": true }));
    }
    json!({
        "name": given.name(),
        "values": values,
        "_postman_variable_scope": "environment",
    })
}

/// A folder, with all that is in it. `given` is who sends what it is in.
fn item(
    clean: &mut Clean,
    folder: &Folder,
    place: &mut Vec<String>,
    given: &Auth,
) -> Map<String, Json> {
    place.push(folder.name().to_owned());
    let mut says = Map::new();
    says.insert("name".into(), folder.name().into());
    let mut own = given.clone();
    if let Defaults::Loaded { says: defaults, .. } = &folder.defaults {
        describe(&mut says, defaults.description.as_ref());
        if let Some(auth) = &defaults.auth {
            says.insert("auth".into(), who(auth));
            own = auth.clone();
        }
        options(clean, &mut says, &defaults.options, place);
        if defaults.headers.iter().any(|row| row.enabled) {
            clean.leave_out(place, What::FolderHeaders);
        }
    }
    let mut items = Vec::new();
    for inside in &folder.folders {
        items.push(Json::from(item(clean, inside, place, &own)));
    }
    for entry in &folder.requests {
        if let Ok(request) = &entry.content {
            place.push(entry.name().to_owned());
            let each = Each {
                place: place.clone(),
                id: entry.id.clone(),
                says: request.clone(),
            };
            if let Some(whole) = whole(clean, &each) {
                items.push(one(clean, &each, &whole, &own));
            }
            place.pop();
        }
    }
    says.insert("item".into(), items.into());
    place.pop();
    says
}

fn describe(says: &mut Map<String, Json>, description: Option<&String>) {
    if let Some(description) = description {
        says.insert("description".into(), description.clone().into());
    }
}

fn options(clean: &mut Clean, says: &mut Map<String, Json>, own: &Options, place: &[String]) {
    if own.connect_timeout.is_some() || own.timeout.is_some() {
        clean.leave_out(place, What::Timeouts);
    }
    if let Some(follows) = own.follow_redirects {
        behave(says, "followRedirects", follows);
    }
}

fn behave(says: &mut Map<String, Json>, name: &str, value: bool) {
    let behavior = says
        .entry("protocolProfileBehavior")
        .or_insert_with(|| json!({}));
    behavior[name] = value.into();
}

fn one(clean: &mut Clean, each: &Each, whole: &Whole, given: &Auth) -> Json {
    let Each { place, says, .. } = each;
    let mut item = Map::new();
    item.insert(
        "name".into(),
        place.last().cloned().unwrap_or_default().into(),
    );
    options(clean, &mut item, &says.options, place);
    if !says.capture.is_empty() {
        clean.leave_out(place, What::Captures(says.capture.len()));
    }
    let mut request = Map::new();
    describe(&mut request, says.description.as_ref());
    request.insert("method".into(), says.method.clone().into());
    request.insert("url".into(), address(clean, place, whole, says));
    if says.auth.is_some() || whole.auth != *given {
        request.insert("auth".into(), who(&whole.auth));
    }
    let mut headers = whole.headers.clone();
    if let Some(own) = &says.body {
        let written = body(clean, each, own, &mut headers);
        request.insert("body".into(), written);
        let method = says.method.to_uppercase();
        if NO_BODY.contains(&method.as_str()) {
            behave(&mut item, "disableBodyPruning", true);
        }
    }
    let headers: Vec<Json> = headers.iter().map(|one| row(one, String::clone)).collect();
    request.insert("header".into(), headers.into());
    item.insert("request".into(), request.into());
    item.into()
}

/// A header or a field, with its value as `write` leaves it. One with none has an empty one.
fn row(one: &Row, write: impl Fn(&String) -> String) -> Json {
    let value = one.value.as_ref().map(write).unwrap_or_default();
    let mut says = Map::new();
    says.insert("key".into(), one.name.clone().into());
    says.insert("value".into(), value.into());
    if !one.enabled {
        says.insert("disabled".into(), true.into());
    }
    describe(&mut says, one.description.as_ref());
    says.into()
}

fn who(auth: &Auth) -> Json {
    let rows = |kind: &str, fields: &[(&str, &str)]| {
        let one =
            |(key, value): &(&str, &str)| json!({ "key": key, "value": value, "type": "string" });
        let rows: Vec<Json> = fields.iter().map(one).collect();
        json!({ "type": kind, kind: rows })
    };
    match auth {
        Auth::None => json!({ "type": "noauth" }),
        Auth::Basic { username, password } => {
            rows("basic", &[("username", username), ("password", password)])
        }
        Auth::Bearer { token } => rows("bearer", &[("token", token)]),
        Auth::ApiKey { name, value, place } => {
            let place = match place {
                ApiKeyPlace::Header => "header",
                ApiKeyPlace::Query => "query",
            };
            rows("apikey", &[("key", name), ("value", value), ("in", place)])
        }
    }
}

/// `text` where each `sign` that is in no variable is.
fn split_outside(text: &str, sign: char) -> Vec<String> {
    let marked = around_variables(text, |text| text.replace(sign, "\0"));
    marked.split('\0').map(str::to_owned).collect()
}

/// The start of an address in the parts that Postman has it in.
fn start_in_parts(start: &str, url: &mut Map<String, Json>) {
    let mut left = start;
    if !start.starts_with("{{")
        && let Some((scheme, rest)) = start.split_once("://")
    {
        url.insert("protocol".into(), scheme.into());
        left = rest;
    }
    let port = left.rfind(':').filter(|at| {
        let port = &left[at + 1..];
        let is_number = !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
        is_number || (variable_names(port).len() == 1 && port.starts_with("{{"))
    });
    if let Some(at) = port {
        url.insert("port".into(), left[at + 1..].into());
        left = &left[..at];
    }
    url.insert("host".into(), split_outside(left, '.').into());
}

fn address(clean: &mut Clean, place: &[String], whole: &Whole, says: &Request) -> Json {
    let mut url = Map::new();
    let (start, before) = start_and_path(&whole.base);
    start_in_parts(start, &mut url);
    let path = format!("{before}{}", whole.path);
    let mut segments = Vec::new();
    let mut variables: Vec<Json> = Vec::new();
    for segment in path.split('/').skip(1) {
        let (segment, own) = in_path(segment, says);
        for name in own.partly {
            clean.leave_out(place, What::PathValue(name));
        }
        if let Some((name, value)) = own.whole
            && !variables.iter().any(|one| one["key"] == name.as_str())
        {
            variables.push(json!({ "key": name, "value": value }));
        }
        segments.push(segment);
    }
    let mut raw = start.to_owned();
    for segment in &segments {
        raw.push('/');
        raw.push_str(segment);
    }
    if !segments.is_empty() {
        url.insert("path".into(), segments.into());
    }
    let mut query = Vec::new();
    let mut sign = '?';
    for one in &says.query {
        let (name, value) = (in_query(&one.name), one.value.as_deref().map(in_query));
        if one.enabled {
            raw.push(sign);
            raw.push_str(&name);
            if let Some(value) = &value {
                raw.push('=');
                raw.push_str(value);
            }
            sign = '&';
        }
        let mut now = row(one, String::clone);
        now["key"] = name.into();
        now["value"] = value.into();
        query.push(now);
    }
    if !query.is_empty() {
        url.insert("query".into(), query.into());
    }
    if !variables.is_empty() {
        url.insert("variable".into(), variables.into());
    }
    url.insert("raw".into(), raw.into());
    url.into()
}

/// The names of a segment of a path: the one that is all of it, with its value, and those that
/// are only a part, which Postman has no way to say.
#[derive(Default)]
struct Names {
    whole: Option<(String, String)>,
    partly: Vec<String>,
}

fn in_path(segment: &str, says: &Request) -> (String, Names) {
    let mut names = Names::default();
    let is_whole = |name: &&String| segment == format!("{{{name}}}");
    if let Some(name) = says.path.keys().find(is_whole) {
        names.whole = Some((name.clone(), says.path[name].clone()));
        return (format!(":{name}"), names);
    }
    let mut now = segment.to_owned();
    for (name, value) in &says.path {
        let own = format!("{{{name}}}");
        let written = around_variables(value, encoded_in_path);
        let with = replace_name(&now, &own, &written);
        if with != now {
            names.partly.push(name.clone());
            now = with;
        }
    }
    // Only a `:` at its start is a name's.
    if let Some(rest) = now.strip_prefix(':') {
        now = format!("%3A{rest}");
    }
    (now, names)
}

fn body(clean: &mut Clean, each: &Each, own: &Body, headers: &mut Vec<Row>) -> Json {
    let place = &each.place;
    let file = |clean: &mut Clean, name: &str| {
        let last = name.rsplit('/').next().unwrap_or(name).to_owned();
        clean.leave_out(place, What::File(last.clone()));
        last
    };
    let (content, language, says) = match own {
        Body::Json(content) => (content, "json", "application/json"),
        Body::Xml(content) => (content, "xml", "application/xml"),
        Body::Text(content) => (content, "text", "text/plain; charset=utf-8"),
        Body::Form { fields } => {
            let rows: Vec<Json> = fields.iter().map(|one| row(one, String::clone)).collect();
            return json!({ "mode": "urlencoded", "urlencoded": rows });
        }
        Body::Multipart { parts } => {
            let one = |part: &Part| {
                let mut says = Map::new();
                says.insert("key".into(), part.name.clone().into());
                if let Some(name) = &part.file {
                    says.insert("type".into(), "file".into());
                    says.insert("src".into(), file(clean, name).into());
                } else {
                    says.insert("type".into(), "text".into());
                    says.insert(
                        "value".into(),
                        part.value.clone().unwrap_or_default().into(),
                    );
                }
                if let Some(own) = &part.content_type {
                    says.insert("contentType".into(), own.clone().into());
                }
                if !part.enabled {
                    says.insert("disabled".into(), true.into());
                }
                describe(&mut says, part.description.as_ref());
                Json::from(says)
            };
            let parts: Vec<Json> = parts.iter().map(one).collect();
            return json!({ "mode": "formdata", "formdata": parts });
        }
        Body::File { file: name } => {
            let name = file(clean, name);
            return json!({ "mode": "file", "file": { "src": name } });
        }
    };
    let text = match content {
        Content::Text { text, variables } => {
            let would_change = !variables && !variable_names(text).is_empty();
            if would_change || (*variables && has_mistyped(text)) {
                clean.leave_out(place, What::Braces);
            }
            text.clone()
        }
        Content::File { file: name } => match clean.text_of_file(&each.id, name) {
            Some(text) => text,
            None => {
                let has_one = headers
                    .iter()
                    .any(|row| row.enabled && row.name.eq_ignore_ascii_case("content-type"));
                if !has_one {
                    headers.push(Row::new("Content-Type", says));
                }
                let name = file(clean, name);
                return json!({ "mode": "file", "file": { "src": name } });
            }
        },
    };
    json!({ "mode": "raw", "raw": text, "options": { "raw": { "language": language } } })
}
