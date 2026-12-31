//! A collection of Hoppscotch's, which is what a folder is too, and a request.

use serde_json::Value;

use super::environments::Environments;
use super::{form, templates};
use crate::importing::{Body, Common, Folder, Key, Part, Request, Row, Who, Wins, Written};
use crate::postman::{
    NotPostman, Sensitive, What, for_people, is_true, list, sensitive_in, sensitive_of, text_of,
};

fn text(says: &Value, field: &str) -> String {
    says.get(field).map(text_of).unwrap_or_default()
}

/// A collection, with all that is in it. No JSON that is read is deeper than a stack.
pub(super) fn folder(says: &Value, environments: &Environments) -> Result<Folder, NotPostman> {
    let mut common = common(says, who(says));
    common.variables = environments.of_collection(list(says, "variables"))?;
    // Each list is as people see it there.
    let folders = list(says, "folders").iter().zip(places());
    let requests = list(says, "requests").iter().zip(places());
    Ok(Folder {
        name: text(says, "name"),
        description: text(says, "description"),
        says: common,
        folders: folders
            .map(|(says, key)| {
                let inside = folder(says, environments)?;
                Ok(Folder { key, ..inside })
            })
            .collect::<Result<_, _>>()?,
        requests: requests
            .map(|(says, key)| {
                let one = request(says, environments)?;
                Ok(Request { key, ..one })
            })
            .collect::<Result<_, _>>()?,
        ..Folder::default()
    })
}

/// The place of each one of a list.
fn places() -> impl Iterator<Item = Option<Key>> {
    (1..).map(f64::from).map(|number| {
        Some(Key {
            number,
            ..Key::default()
        })
    })
}

fn common(says: &Value, auth: Option<Who>) -> Common {
    let mut left_out = Vec::new();
    let scripts = ["preRequestScript", "testScript"];
    if scripts.iter().any(|field| is_a_script(&text(says, field))) {
        left_out.push(What::Script);
    }
    let headers: Vec<Row> = list(says, "headers").iter().map(row).collect();
    Common {
        sensitive: sensitive(says, &headers),
        headers,
        auth,
        left_out,
        ..Common::default()
    }
}

/// All that it has in the place of a credential, sent or not.
fn sensitive(says: &Value, headers: &[Row]) -> Vec<Sensitive> {
    let mut found = sensitive_in(says.get("auth").unwrap_or(&Value::Null));
    // As the first version of a request says it.
    let fields = ["httpUser", "httpPassword", "bearerToken"];
    let fields = fields.map(|field| (field.to_owned(), text(says, field)));
    found.extend(sensitive_of(fields.into()));
    found.extend(headers.iter().map(Row::sensitive));
    found
}

fn is_graphql(request: &Value) -> bool {
    request.get("endpoint").is_none() && request.get("query").is_some_and(Value::is_string)
}

/// Whether there is something in it: its editor writes the start of one by itself.
fn is_a_script(text: &str) -> bool {
    let text = text.trim();
    let own = text.strip_prefix("export {}").unwrap_or(text);
    !own.trim_start_matches(';').trim().is_empty()
}

fn row(says: &Value) -> Row {
    Row {
        name: text(says, "key"),
        value: text(says, "value"),
        enabled: says.get("active").and_then(Value::as_bool) != Some(false),
        description: text(says, "description"),
    }
}

/// Who sends it. `None` when it is what it is in that says it: a folder does so also when that is
/// off.
fn who(says: &Value) -> Option<Who> {
    let own = says.get("auth")?;
    if let Some(kind) = own.as_str() {
        // As the first version of a request says it.
        return Some(match kind {
            "Basic Auth" => Who::Basic {
                username: text(says, "httpUser"),
                password: text(says, "httpPassword"),
            },
            "Bearer Token" => Who::Bearer(text(says, "bearerToken")),
            _ => Who::Nobody,
        });
    }
    let kind = text(own, "authType");
    if kind.is_empty() || kind == "inherit" {
        return None;
    }
    if kind == "none" || own.get("authActive").and_then(Value::as_bool) == Some(false) {
        return Some(Who::Nobody);
    }
    Some(match kind.as_str() {
        "basic" => Who::Basic {
            username: text(own, "username"),
            password: text(own, "password"),
        },
        "bearer" => Who::Bearer(text(own, "token")),
        "api-key" => Who::Key {
            name: text(own, "key"),
            value: text(own, "value"),
            // It was `Query params` before.
            is_in_query: text(own, "addTo").to_lowercase().starts_with("query"),
        },
        _ => Who::Other(kind),
    })
}

fn request(says: &Value, environments: &Environments) -> Result<Request, NotPostman> {
    // One that is off sends none, also when it is the one of its folder.
    let is_off = says["auth"]["authActive"].as_bool() == Some(false);
    let mut common = common(says, who(says).or_else(|| is_off.then_some(Who::Nobody)));
    let own = list(says, "requestVariables");
    common.variables = environments.of_request(own)?;
    let is_off = |one: &&Value| one.get("active").and_then(Value::as_bool) == Some(false);
    let off = own.iter().filter(is_off);
    let off = off.map(|one| What::VariableOff(for_people(&text(one, "key"))));
    common.left_out.extend(off);
    let answers = says.get("responses").and_then(Value::as_object);
    if let Some(answers) = answers.filter(|answers| !answers.is_empty()) {
        common.left_out.push(What::Examples(answers.len()));
    }
    let (method, body) = if is_graphql(says) {
        let body = Body::Graphql {
            query: text(says, "query"),
            variables: text(says, "variables"),
            operation: String::new(),
        };
        ("POST".to_owned(), body)
    } else {
        let body = body(says, &mut common.left_out);
        (text(says, "method"), body)
    };
    // The first version has it in two parts.
    let url = says.get("endpoint").map_or_else(
        || format!("{}{}", text(says, "url"), text(says, "path")),
        text_of,
    );
    Ok(Request {
        name: text(says, "name"),
        description: text(says, "description"),
        says: common,
        // One of GraphQL can be beside any other, in the same folder.
        wins: is_graphql(says).then_some(Wins::OfTheRequest),
        method,
        url: with_its_scheme(url.trim()),
        query: list(says, "params").iter().map(row).collect(),
        written: Written::ApartOnce,
        body,
        ..Request::default()
    })
}

/// It writes the scheme itself when nobody does: `http://` for what has a number, and for this
/// computer.
fn with_its_scheme(url: &str) -> String {
    if url.is_empty() || url.contains("://") || url.starts_with("<<") {
        return url.to_owned();
    }
    let host = url.split(['/', ':', '#', '?']).next().unwrap_or_default();
    let is_near = host == "localhost" || host.contains(|c: char| c.is_ascii_digit());
    let scheme = if is_near { "http" } else { "https" };
    format!("{scheme}://{url}")
}

fn body(says: &Value, left_out: &mut Vec<What>) -> Body {
    let own = says.get("body").unwrap_or(&Value::Null);
    if !own.is_object() {
        // The first version sends only a JSON.
        let media = text(says, "contentType");
        return if media == "application/json" {
            Body::Text {
                text: templates::json(&text(says, "rawParams")),
                media,
            }
        } else {
            Body::None
        };
    }
    let media = text(own, "contentType");
    let written = own.get("body").unwrap_or(&Value::Null);
    match (media.as_str(), written) {
        ("", _) => Body::None,
        ("multipart/form-data", _) => {
            let parts = list(own, "body").iter();
            Body::Parts(parts.map(part).collect())
        }
        // The file is not in what is exported, and nor is its name.
        ("application/octet-stream", _) => Body::File {
            name: String::new(),
            media: String::new(),
        },
        ("application/x-www-form-urlencoded", Value::String(text)) => Body::Form(form::rows(text)),
        (_, Value::String(text)) => Body::Text {
            text: if media == "application/json" || media.ends_with("+json") {
                templates::json(text)
            } else {
                text.clone()
            },
            media,
        },
        (_, Value::Null) => Body::None,
        (_, Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_)) => {
            left_out.push(What::BodyKind(for_people(&media)));
            Body::None
        }
    }
}

fn part(says: &Value) -> Part {
    let mut row = row(says);
    let is_file = is_true(says, "isFile");
    if is_file {
        row.value = String::new();
    }
    Part {
        row,
        is_file,
        media: text(says, "contentType"),
    }
}
