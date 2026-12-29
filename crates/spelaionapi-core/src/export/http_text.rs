//! A collection as a `.http`, the text that editors send requests from, and its environments as
//! they read them. A request there has all that it is sent with: nothing is of a folder.
//!
//! Those editors do more than send: a line can run code, send a file or start another request, and
//! what is between two braces can be code too. A collection can be somebody else's, so nothing
//! that it says may be more than what is sent. What each one looks for is in `means_more`,
//! `is_code` and `is_one_line`; whatever has it is left out, and told.

use std::collections::{BTreeMap, BTreeSet};

use url::form_urlencoded;

use super::whole::{Each, Whole, each, in_query, replace_name, whole};
use super::{Clean, NewFile, What, free, plain};
use crate::collections::{
    ApiKeyPlace, Auth, Body, Content, Part, Row, around_variables, as_file_name, encoded_in_path,
    has_mistyped, is_token, variable_names, with_lf,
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
    let environments = environments(clean);
    let (text, environments) = with_plain_names(clean, &text, environments);
    let mut files = vec![NewFile {
        name: format!("{}.http", as_file_name(folder.name())),
        bytes: text.into_bytes(),
    }];
    if !environments.is_empty() {
        files.push(NewFile::json(ENVIRONMENTS.into(), &environments));
    }
    files
}

/// What each environment has, by its name.
type Environments = BTreeMap<String, BTreeMap<String, String>>;

/// The names that an editor has for something of its own: `{{process}}` would be written with all
/// that the person's system has set.
const RESERVED: [&str; 14] = [
    "console",
    "global",
    "globalThis",
    "httpFile",
    "httpRegion",
    "module",
    "navigator",
    "performance",
    "process",
    "request",
    "require",
    "response",
    "sleep",
    "test",
];

/// Whether the name of a variable is more than a name there: `{{process.env.HOME}}` is code, and
/// `request_proxy` says how all is sent.
fn is_code(name: &str) -> bool {
    name.contains('.') || name.starts_with("request_") || RESERVED.contains(&name)
}

/// `text` and what goes with it with another name for each variable that would be code, in a
/// comment too: whatever is between two braces is looked at.
fn with_plain_names(clean: &mut Clean, text: &str, all: Environments) -> (String, Environments) {
    let mut names: BTreeSet<&str> = variable_names(text).into_iter().collect();
    names.extend(all.values().flat_map(BTreeMap::keys).map(String::as_str));
    let (code, plain): (Vec<&str>, Vec<&str>) = names.into_iter().partition(|name| is_code(name));
    let mut taken: BTreeSet<String> = plain.iter().map(|name| name.to_lowercase()).collect();
    for name in code {
        let mut own = name.replace('.', "_");
        if is_code(&own) {
            own.insert_str(0, "own_");
        }
        // With a `-`, as the names of files have, it would be a subtraction.
        let start = own.clone();
        let mut n = 2;
        while !taken.insert(own.to_lowercase()) {
            own = format!("{start}_{n}");
            n += 1;
        }
        clean.renamed.insert(name.to_owned(), own);
    }
    let renamed = &clean.renamed;
    let now = |name: &str| renamed.get(name).map_or(name, String::as_str).to_owned();
    let mut written = text.to_owned();
    for (was, own) in renamed {
        written = written.replace(&format!("{{{{{was}}}}}"), &format!("{{{{{own}}}}}"));
    }
    let all = all.into_iter().map(|(called, own)| {
        let own = own.into_iter().map(|(name, value)| (now(&name), value));
        (called, own.collect())
    });
    let all = all.collect();
    // The person is told the name that whoever gets it sees.
    for one in &mut clean.left_out {
        if let What::Secret(name) = &mut one.what
            && let Some(own) = clean.renamed.get(name)
        {
            name.clone_from(own);
        }
    }
    let place = [clean.folder().name().to_owned()];
    for name in clean.renamed.keys().cloned().collect::<Vec<_>>() {
        clean.leave_out(&place, What::Renamed(name));
    }
    (written, all)
}

fn environments(clean: &mut Clean) -> Environments {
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
                // What a variable is worth is looked at again there, and here it is not.
                Value::Text(text) if text.contains("{{") => {
                    clean.leave_out(&place, What::Braces);
                    String::new()
                }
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

/// What an editor takes for a space: JavaScript has one more.
fn is_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// What ends a line for some program: only the first two do for all of them.
fn ends_line(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// Whether `value` stays in the line where it is written, and has no code.
fn is_one_line(value: &str) -> bool {
    !value.contains(|c: char| c.is_control() && c != '\t' || ends_line(c)) && !has_mistyped(value)
}

/// Whether `row` is a header there and nothing else. The one that ends so names a certificate of
/// the person's to be shown.
fn is_header(row: &Row) -> bool {
    is_token(&row.name)
        && !row.name.starts_with('#')
        && !row.name.to_ascii_lowercase().ends_with("clientcert")
        && is_one_line(row.value.as_deref().unwrap_or_default())
}

/// A text for people, in comments. One that starts with an `@` would say how it is sent.
fn comments(text: &mut String, says: &str) {
    for line in with_lf(says).split(ends_line) {
        let line = line.trim_end_matches(is_space);
        let sign = if line.trim_start_matches(is_space).starts_with('@') {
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
    let words = name.split(|c: char| is_space(c) || c.is_control());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    let name = words.join(" ");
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
    if sent.as_deref().is_some_and(looks_like_graphql) {
        text.push_str("# @no-gql-parsing\n");
    }

    let (address, is_whole) = address(whole, each, &query);
    if !is_whole {
        clean.leave_out(place, What::Braces);
    }
    text.push_str(&format!("{} {address}\n", says.method));
    for row in &headers {
        if !is_header(row) {
            clean.leave_out(place, What::Header(row.name.clone()));
            continue;
        }
        let Row { name, value, .. } = row;
        let value = value.as_deref().unwrap_or_default();
        text.push_str(format!("{name}: {value}").trim_end());
        text.push('\n');
    }
    if let Some(sent) = sent {
        text.push_str(&format!("\n{}\n", sent.trim_end_matches('\n')));
    }
}

/// `text` with each letter that `is_one` says as an address writes it.
fn encoded(text: &str, is_one: impl Fn(char) -> bool) -> String {
    let mut now = String::with_capacity(text.len());
    for c in text.chars() {
        if is_one(c) {
            let mut bytes = [0; 4];
            for byte in c.encode_utf8(&mut bytes).bytes() {
                now.push_str(&format!("%{byte:02X}"));
            }
        } else {
            now.push(c);
        }
    }
    now
}

/// Where a request goes, and whether all of its braces are still so.
fn address(whole: &Whole, each: &Each, query: &[Row]) -> (String, bool) {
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
    // A space ends it, and braces with no variable are code.
    let written = around_variables(&address, |text| {
        encoded(&text.replace("{{", "%7B%7B"), |c| {
            is_space(c) || c.is_control()
        })
    });
    (written, !has_mistyped(&address))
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
        Auth::Bearer { token } if !is_one_line(token) => clean.leave_out(place, What::Auth),
        Auth::Bearer { token } => {
            headers.push(Row::new("Authorization", format!("Bearer {token}")));
        }
        Auth::Basic { username, password } => {
            // The two are apart, and whoever reads it puts them together.
            let is_a_word =
                |text: &str| !text.is_empty() && !text.contains(is_space) && is_one_line(text);
            if is_a_word(username) && is_a_word(password) {
                let value = format!("Basic {username} {password}");
                headers.push(Row::new("Authorization", value));
            } else {
                clean.leave_out(place, What::Auth);
            }
        }
        Auth::ApiKey {
            name,
            value,
            place: at,
        } => {
            let row = Row::new(name.clone(), value.clone());
            match at {
                ApiKeyPlace::Header if !is_header(&row) => clean.leave_out(place, What::Auth),
                ApiKeyPlace::Header => headers.push(row),
                ApiKeyPlace::Query => query.push(row),
            }
        }
    }
}

/// The words that start another request when something is after them, in a body too.
const STARTS: [&str; 38] = [
    "ACL",
    "AMQP",
    "BASELINE-CONTROL",
    "CHECKIN",
    "CHECKOUT",
    "CONNECT",
    "COPY",
    "DELETE",
    "EVENTSOURCE",
    "GET",
    "GRAPHQL",
    "GRPC",
    "HEAD",
    "LOCK",
    "MERGE",
    "MKACTIVITY",
    "MKCALENDAR",
    "MKCOL",
    "MKWORKSPACE",
    "MOVE",
    "MQTT",
    "MQTTS",
    "OPTIONS",
    "PATCH",
    "POST",
    "PROPFIND",
    "PROPPATCH",
    "PUT",
    "REPORT",
    "SEARCH",
    "SSE",
    "TRACE",
    "UNLOCK",
    "VERSION-CONTROL",
    "WEBSOCKET",
    "WS",
    "WSS",
    "proto",
];

/// Whether an editor does something with a line of a body but sending it: it is a comment or says
/// how to send, a variable, a check, a script, a file, an answer or another request. Each editor
/// has its own, and they skip the spaces before.
fn means_more(line: &str) -> bool {
    let line = line.trim_start_matches(is_space);
    let starts = ["#", "//", "/*", "@", "??", ">", "HTTP/"];
    if starts.iter().any(|start| line.starts_with(start)) {
        return true;
    }
    // Every XML has a `<` with a name after it.
    if let Some(after) = line.strip_prefix('<') {
        return after.is_empty() || after.starts_with(|c| is_space(c) || "@>{<".contains(c));
    }
    let word = line.split(is_space).next().unwrap_or_default();
    word.len() < line.len() && STARTS.contains(&word)
}

/// Whether each line of `text` is only that there, and no brace of it starts code.
fn is_only_text(text: &str) -> bool {
    !has_mistyped(text) && !text.split(ends_line).any(means_more)
}

/// Whether a body has a line that some editor takes for a GraphQL, unless it is told that it is
/// not.
fn looks_like_graphql(text: &str) -> bool {
    text.split(ends_line).any(|line| {
        let line = line.trim_start_matches(is_space);
        let starts = ["query", "mutation", "fragment", "gql"];
        starts.iter().any(|start| line.starts_with(start))
    })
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
        Body::File { file } => return file_line(clean, place, file),
    };
    if given.is_none() {
        headers.push(Row::new("Content-Type", kind));
    }
    Some(written)
}

/// `None`: its name would say more than which file it is.
fn file_line(clean: &mut Clean, place: &[String], file: &str) -> Option<String> {
    let last = file.rsplit('/').next().unwrap_or(file).to_owned();
    if !is_one_line(&last) {
        clean.leave_out(place, What::Body);
        return None;
    }
    let line = format!("< ./{last}");
    clean.leave_out(place, What::File(last));
    Some(line)
}

/// What a body that is a text says. `None`: nothing, or what cannot be written.
fn content_text(clean: &mut Clean, each: &Each, content: &Content) -> Option<String> {
    let place = &each.place;
    let text = match content {
        Content::Text { text, variables } => {
            let would_change = !variables && !variable_names(text).is_empty();
            if would_change {
                clean.leave_out(place, What::Braces);
            }
            with_lf(text)
        }
        Content::File { file } => match clean.text_of_file(&each.id, file) {
            Some(text) if is_only_text(&text) => with_lf(&text),
            Some(_) | None => return file_line(clean, place, file),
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
    let is_plain = |part: &&Part| {
        let kind = part.content_type.as_deref().unwrap_or_default();
        // Nothing is a variable in a name.
        is_one_line(kind) && !part.name.contains("{{")
    };
    if !values().all(is_only_text) || !parts.iter().all(is_plain) {
        clean.leave_out(place, What::Body);
        return None;
    }
    let mut boundary = "boundary".to_owned();
    while values().any(|value| value.contains(&boundary)) {
        boundary.push('-');
        boundary.push_str("boundary");
    }
    let quoted = |name: &str| encoded(name, |c| c == '"' || c.is_control() || ends_line(c));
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
            Some(file) => file_line(clean, place, file)?,
            None => with_lf(part.value.as_deref().unwrap_or_default()),
        };
        text.push_str(&format!("\n\n{says}\n"));
    }
    text.push_str(&format!("--{boundary}--"));
    Some((text, boundary))
}
