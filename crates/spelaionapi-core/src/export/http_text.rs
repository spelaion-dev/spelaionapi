//! A collection as a `.http`, the text that editors send requests from, and its environments as
//! they read them. A request there has all that it is sent with: nothing is of a folder.

use std::collections::{BTreeMap, BTreeSet};

use url::form_urlencoded;

use super::whole::{Each, Whole, each, in_query, replace_name, whole};
use super::{Clean, NewFile, What, free, plain};
use crate::collections::{
    ApiKeyPlace, Auth, Body, Content, Part, Row, around_variables, as_file_name, encoded_in_path,
    has_mistyped, variable_names, with_lf,
};
use crate::environments::Value;
use crate::send::written_form;

const ENVIRONMENTS: &str = "http-client.env.json";

/// The ones that the format has. An editor takes any other word for the start of an address.
const METHODS: [&str; 9] = [
    "GET", "HEAD", "POST", "PUT", "DELETE", "CONNECT", "PATCH", "OPTIONS", "TRACE",
];

pub(super) fn write(clean: &mut Clean) -> Vec<NewFile> {
    let folder = clean.folder().clone();
    super::whole::leave_out_options(clean, false);
    let mut text = String::new();
    for one in each(&folder) {
        if !METHODS.contains(&one.says.method.as_str()) {
            clean.leave_out_method(&one.place, &one.says.method);
            continue;
        }
        if let Some(whole) = whole(clean, &one) {
            if !text.is_empty() {
                text.push('\n');
            }
            request(clean, &mut text, &one, &whole);
        }
    }
    let mut files = vec![NewFile {
        name: format!("{}.http", as_file_name(folder.name())),
        bytes: text.into_bytes(),
    }];
    let environments = environments(clean);
    if !environments.is_empty() {
        files.push(NewFile::json(ENVIRONMENTS.into(), &environments));
    }
    files
}

fn environments(clean: &mut Clean) -> BTreeMap<String, BTreeMap<String, String>> {
    let servers = clean.servers();
    let mut taken = BTreeSet::new();
    let mut all = BTreeMap::new();
    for given in clean.environments.clone() {
        clean.leave_out_settings(&given);
        let place = [given.name().to_owned()];
        let mut own = BTreeMap::new();
        for (name, value) in &given.says.variables {
            let worth = match value {
                Value::Secret(_) => String::new(),
                Value::Text(text) => plain(text).unwrap_or_else(|| {
                    clean.leave_out(&place, What::EachPersons(name.clone()));
                    String::new()
                }),
            };
            let worth = if servers.contains(name) {
                worth.trim_end_matches('/').to_owned()
            } else {
                worth
            };
            own.insert(name.clone(), worth);
        }
        all.insert(free(&mut taken, given.name()), own);
    }
    all
}

/// A text for people, in comments. One that starts with an `@` would say how it is sent.
fn comments(text: &mut String, says: &str) {
    for line in says.lines() {
        let line = line.trim_end();
        let sign = if line.trim_start().starts_with('@') {
            "# | "
        } else if line.is_empty() {
            "#"
        } else {
            "# "
        };
        text.push_str(&format!("{sign}{line}\n"));
    }
}

fn request(clean: &mut Clean, text: &mut String, each: &Each, whole: &Whole) {
    let place = &each.place;
    let says = &each.says;
    let name = place[1..].join(" / ");
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    text.push_str(&format!("### {name}\n"));
    if let Some(description) = &says.description {
        comments(text, description);
    }
    if !whole.options.follow_redirects.value {
        text.push_str("# @no-redirect\n");
    }
    if let Some(seconds) = whole.options.timeout.value {
        text.push_str(&format!("# @timeout {seconds}\n"));
    }
    if let Some(seconds) = whole.options.connect_timeout.value {
        text.push_str(&format!("# @connection-timeout {seconds}\n"));
    }

    let mut headers = Vec::new();
    for row in &whole.headers {
        if row.enabled {
            headers.push(row.clone());
        } else {
            clean.leave_out(place, What::Off(row.name.clone()));
        }
    }
    let mut query = Vec::new();
    for row in &says.query {
        if row.enabled {
            query.push(row.clone());
        } else {
            clean.leave_out(place, What::Off(row.name.clone()));
        }
    }
    who(clean, place, &whole.auth, &mut headers, &mut query);
    let sent = says
        .body
        .as_ref()
        .and_then(|own| body(clean, each, own, &mut headers));

    text.push_str(&format!(
        "{} {}\n",
        says.method,
        address(whole, each, &query)
    ));
    for Row { name, value, .. } in &headers {
        let value = value.as_deref().unwrap_or_default();
        text.push_str(format!("{name}: {value}").trim_end());
        text.push('\n');
    }
    if let Some(sent) = sent {
        text.push_str(&format!("\n{}\n", sent.trim_end_matches('\n')));
    }
}

fn address(whole: &Whole, each: &Each, query: &[Row]) -> String {
    let mut path = whole.path.clone();
    for (name, value) in &each.says.path {
        let written = around_variables(value, encoded_in_path);
        path = replace_name(&path, &format!("{{{name}}}"), &written);
    }
    let mut address = format!("{}{path}", whole.base);
    let mut sign = '?';
    for row in query {
        address.push(sign);
        address.push_str(&in_query(&row.name));
        if let Some(value) = &row.value {
            address.push('=');
            address.push_str(&in_query(value));
        }
        sign = '&';
    }
    // A space ends it.
    around_variables(&address, |text| text.replace(' ', "%20"))
}

fn who(
    clean: &mut Clean,
    place: &[String],
    auth: &Auth,
    headers: &mut Vec<Row>,
    query: &mut Vec<Row>,
) {
    match auth {
        Auth::None => {}
        Auth::Bearer { token } => {
            headers.push(Row::new("Authorization", format!("Bearer {token}")));
        }
        Auth::Basic { username, password } => {
            // The two are apart, and whoever reads it puts them together.
            let is_a_word = |text: &str| !text.is_empty() && !text.contains(char::is_whitespace);
            if is_a_word(username) && is_a_word(password) {
                let value = format!("Basic {username} {password}");
                headers.push(Row::new("Authorization", value));
            } else {
                clean.leave_out(place, What::Auth);
            }
        }
        Auth::ApiKey { name, value, place } => {
            let row = Row::new(name.clone(), value.clone());
            match place {
                ApiKeyPlace::Header => headers.push(row),
                ApiKeyPlace::Query => query.push(row),
            }
        }
    }
}

/// Whether each line of `text` is only that there: some start a file, a script or another
/// request.
fn is_only_text(text: &str) -> bool {
    let means_more = |line: &str| {
        ["###", "< ", "<\t", "<@", "<> ", "> ", ">\t", ">>"]
            .iter()
            .any(|start| line.starts_with(start))
    };
    !text.lines().any(means_more)
}

fn body(clean: &mut Clean, each: &Each, own: &Body, headers: &mut Vec<Row>) -> Option<String> {
    let place = &each.place;
    let is_type = |row: &Row| row.name.eq_ignore_ascii_case("content-type");
    let given = headers.iter().find(|row| is_type(row));
    let given = given.map(|row| row.value.clone().unwrap_or_default());
    let (written, kind) = match own {
        Body::Json(content) => (content_text(clean, each, content)?, "application/json"),
        Body::Xml(content) => (content_text(clean, each, content)?, "application/xml"),
        Body::Text(content) => {
            let text = content_text(clean, each, content)?;
            (text, "text/plain; charset=utf-8")
        }
        Body::Form { fields } => {
            for row in fields.iter().filter(|row| !row.enabled) {
                clean.leave_out(place, What::Off(row.name.clone()));
            }
            let encoded = |text: &str| form_urlencoded::byte_serialize(text.as_bytes()).collect();
            let form = written_form(fields, |text| around_variables(text, encoded))?;
            (form, "application/x-www-form-urlencoded")
        }
        Body::Multipart { parts } => {
            let (text, boundary) = in_parts(clean, place, parts)?;
            let kind = given.as_deref().unwrap_or("multipart/form-data");
            let kind = format!("{}; boundary={boundary}", kind.trim_end_matches([';', ' ']));
            headers.retain(|row| !is_type(row));
            headers.push(Row::new("Content-Type", kind));
            return Some(text);
        }
        Body::File { file } => return Some(file_line(clean, place, file)),
    };
    if given.is_none() {
        headers.push(Row::new("Content-Type", kind));
    }
    Some(written)
}

fn file_line(clean: &mut Clean, place: &[String], file: &str) -> String {
    let last = file.rsplit('/').next().unwrap_or(file).to_owned();
    let line = format!("< ./{last}");
    clean.leave_out(place, What::File(last));
    line
}

/// What a body that is a text says. `None`: nothing, or what cannot be written.
fn content_text(clean: &mut Clean, each: &Each, content: &Content) -> Option<String> {
    let place = &each.place;
    let text = match content {
        Content::Text { text, variables } => {
            let would_change = !variables && !variable_names(text).is_empty();
            if would_change || (*variables && has_mistyped(text)) {
                clean.leave_out(place, What::Braces);
            }
            with_lf(text)
        }
        Content::File { file } => match clean.text_of_file(&each.id, file) {
            Some(text) if is_only_text(&text) => with_lf(&text),
            Some(_) | None => return Some(file_line(clean, place, file)),
        },
    };
    if text.is_empty() {
        return None;
    }
    if !is_only_text(&text) {
        clean.leave_out(place, What::Body);
        return None;
    }
    Some(text)
}

/// The parts as they are sent, and what is between them.
fn in_parts(clean: &mut Clean, place: &[String], parts: &[Part]) -> Option<(String, String)> {
    for part in parts.iter().filter(|part| !part.enabled) {
        clean.leave_out(place, What::Off(part.name.clone()));
    }
    let parts: Vec<&Part> = parts.iter().filter(|part| part.enabled).collect();
    if parts.is_empty() {
        return None;
    }
    let values = || parts.iter().filter_map(|part| part.value.as_deref());
    if !values().all(is_only_text) {
        clean.leave_out(place, What::Body);
        return None;
    }
    let mut boundary = "boundary".to_owned();
    while values().any(|value| value.contains(&boundary)) {
        boundary.push('-');
        boundary.push_str("boundary");
    }
    let quoted = |name: &str| {
        name.replace('"', "%22")
            .replace('\r', "%0D")
            .replace('\n', "%0A")
    };
    let mut text = String::new();
    for part in parts {
        text.push_str(&format!(
            "--{boundary}\nContent-Disposition: form-data; name=\"{}\"",
            quoted(&part.name)
        ));
        if let Some(file) = &part.file {
            let last = file.rsplit('/').next().unwrap_or(file);
            text.push_str(&format!("; filename=\"{}\"", quoted(last)));
        }
        let usual = part.file.as_ref().map(|_| "application/octet-stream");
        let own = part.content_type.as_deref().filter(|own| !own.is_empty());
        if let Some(own) = own.or(usual) {
            text.push_str(&format!("\nContent-Type: {own}"));
        }
        let says = match &part.file {
            Some(file) => file_line(clean, place, file),
            None => with_lf(part.value.as_deref().unwrap_or_default()),
        };
        text.push_str(&format!("\n\n{says}\n"));
    }
    text.push_str(&format!("--{boundary}--"));
    Some((text, boundary))
}
