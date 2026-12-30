//! A request as Postman says it. One place alone reads them all, and decides there what is a
//! secret and that no file of the person's is named (`postman`).

use serde_json::{Value, json};

use crate::collections::{Body, Content, Part, Row};
use crate::curl::Pasted;

/// What `pasted` asks for, as an item of a collection called `name`.
pub(crate) fn item_of(name: &str, pasted: &Pasted) -> Value {
    let mut headers = rows(&pasted.headers);
    let body = pasted.body.as_ref().map(|body| match body {
        Body::Json(content) => of_a_text(content, "json", &mut headers),
        Body::Xml(content) => of_a_text(content, "xml", &mut headers),
        Body::Text(content) => of_a_text(content, "text", &mut headers),
        Body::Form { fields } => json!({ "mode": "urlencoded", "urlencoded": rows(fields) }),
        Body::Multipart { parts } => {
            let parts: Vec<Value> = parts.iter().map(part).collect();
            json!({ "mode": "formdata", "formdata": parts })
        }
        Body::File { file } => json!({ "mode": "file", "file": { "src": file } }),
    });
    json!({
        "name": name,
        "request": {
            "method": pasted.method,
            "url": as_it_is(&pasted.address),
            "header": headers,
            "body": body,
        },
        // It is sent with its body, whatever its method is.
        "protocolProfileBehavior": { "disableBodyPruning": true },
    })
}

/// For Postman, a part of a path that starts with `:` is a variable. Nobody else says so.
fn as_it_is(address: &str) -> String {
    let start = address.find("://").map_or(0, |at| at + 3);
    let path = address[start..].find('/').map(|at| start + at);
    let Some(path) = path else {
        return address.to_owned();
    };
    let end = address[path..]
        .find(['?', '#'])
        .map_or(address.len(), |at| path + at);
    let own = address[path..end].replace("/:", "/%3A");
    format!("{}{own}{}", &address[..path], &address[end..])
}

fn rows(rows: &[Row]) -> Vec<Value> {
    let one = |row: &Row| json!({ "key": row.name, "value": row.value });
    rows.iter().map(one).collect()
}

fn of_a_text(content: &Content, language: &str, headers: &mut Vec<Value>) -> Value {
    match content {
        Content::Text { text, .. } => {
            json!({ "mode": "raw", "raw": text, "options": { "raw": { "language": language } } })
        }
        Content::File { file } => {
            let has_type = |row: &Value| {
                let name = row["key"].as_str().unwrap_or_default();
                name.eq_ignore_ascii_case("content-type")
            };
            if language != "text" && !headers.iter().any(has_type) {
                let kind = format!("application/{language}");
                headers.push(json!({ "key": "Content-Type", "value": kind }));
            }
            json!({ "mode": "file", "file": { "src": file } })
        }
    }
}

fn part(part: &Part) -> Value {
    match &part.file {
        Some(file) => json!({
            "key": part.name, "type": "file", "src": file, "contentType": part.content_type,
        }),
        None => json!({
            "key": part.name, "value": part.value, "contentType": part.content_type,
        }),
    }
}

/// The name of a request that has none: the path of its address, or its server.
pub(crate) fn title_of(address: &str) -> String {
    let whole = address.split(['?', '#']).next().unwrap_or_default();
    let after = whole.split_once("://").map_or(whole, |(_, after)| after);
    let after = after.rsplit_once('@').map_or(after, |(_, after)| after);
    let path = after.find('/').map_or("", |at| &after[at..]);
    let name = if path.trim_matches('/').is_empty() {
        after.trim_end_matches('/')
    } else {
        path
    };
    // What a variable is worth is not known, and a name is for people.
    let mut shown = String::new();
    let mut from = name;
    while let Some((before, after)) = from.split_once("{{") {
        shown.push_str(before);
        shown.push('…');
        from = after.split_once("}}").map_or("", |(_, after)| after);
    }
    shown.push_str(from);
    if shown.chars().count() > LONGEST {
        let start: String = shown.chars().take(LONGEST).collect();
        return format!("{start}…");
    }
    shown
}

const LONGEST: usize = 100;
