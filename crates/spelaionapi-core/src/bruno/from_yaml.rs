//! A folder, a request and an environment as a YAML says them, and a whole collection in one.

use serde_json::Value;

use super::environments::{Environment, whole};
use super::items::{self, Item};
use crate::importing::{Body, Common, DEEPEST, Folder, Part, Request, Row, Theirs, Variables, Who};
use crate::postman::{
    NotPostman, Sensitive, What, for_people, is_true, list, name_of, sensitive_in, text_of,
};

fn text(says: &Value, field: &str) -> String {
    says.get(field).map(text_of).unwrap_or_default()
}

fn at<'a>(says: &'a Value, field: &str) -> &'a Value {
    says.get(field).unwrap_or(&Value::Null)
}

/// `docs: text`, or `docs: { content: text }`.
fn prose(says: &Value, field: &str) -> String {
    match at(says, field) {
        own @ Value::Object(_) => text(own, "content"),
        own => text_of(own),
    }
}

/// The one that is chosen of `[{ title, selected, <field>: … }]`, or what is there.
fn chosen<'a>(own: &'a Value, field: &str) -> &'a Value {
    let Some(all) = own.as_array() else {
        return own;
    };
    let is_chosen = |one: &&Value| is_true(one, "selected");
    let one = all.iter().find(is_chosen).or(all.first());
    one.map_or(&Value::Null, |one| at(one, field))
}

/// The names in `says` that have something and are none of `known`.
fn others(says: &Value, known: &[&str]) -> Vec<What> {
    let own = says.as_object().into_iter().flatten();
    let has_any = |value: &Value| match value {
        Value::Null => false,
        Value::Array(all) => !all.is_empty(),
        Value::Object(all) => !all.is_empty(),
        Value::Bool(_) | Value::Number(_) | Value::String(_) => true,
    };
    let own = own.filter(|(name, value)| !known.contains(&name.as_str()) && has_any(value));
    own.map(|(name, _)| What::Part(for_people(name))).collect()
}

pub(crate) fn is_one(says: &Value) -> bool {
    let root = says.get("opencollection");
    root.is_some_and(|version| version.is_string() || version.is_number())
}

/// The kind of what a file or an item is, which it does not always say.
fn kind(says: &Value) -> String {
    let own = says.pointer("/info/type").and_then(Value::as_str);
    let own = own.map(str::to_owned);
    own.unwrap_or_else(|| {
        let known = ["http", "graphql", "grpc", "websocket", "script", "app"];
        let own = known.into_iter().find(|kind| says.get(kind).is_some());
        let own = own.or(says.get("items").map(|_| "folder"));
        own.unwrap_or_default().to_owned()
    })
}

fn row(says: &Value) -> Row {
    Row {
        name: text(says, "name"),
        value: text(says, "value"),
        enabled: !is_true(says, "disabled"),
        description: prose(says, "description"),
    }
}

fn who(says: &Value) -> Option<Who> {
    match says {
        Value::String(kind) => items::who(kind, |_| String::new()),
        // The older files have them inside the kind.
        own => {
            let kind = text(own, "type");
            let inside = at(own, &kind);
            items::who(&kind, |name| {
                let own = own.get(name).or(inside.get(name));
                own.map(text_of).unwrap_or_default()
            })
        }
    }
}

/// What a folder has in `request`, and a request in `runtime`. Its headers are apart.
fn common(says: &Value, headers: &Value) -> Result<Common, NotPostman> {
    let mut left_out = Vec::new();
    let mut scripts = list(says, "scripts").iter();
    if scripts.any(|script| !text(script, "code").trim().is_empty()) {
        left_out.push(What::Script);
    }
    let checks = list(says, "assertions").len();
    if checks > 0 {
        left_out.push(What::Checks(checks));
    }
    for action in list(says, "actions") {
        let name = action.pointer("/variable/name").map(text_of);
        let what = match name {
            Some(name) => What::TakenFromAnswer(for_people(&name)),
            None => What::Part(for_people(&text(action, "type"))),
        };
        left_out.push(what);
    }
    Ok(Common {
        headers: list(headers, "headers").iter().map(row).collect(),
        auth: None,
        variables: variables(list(says, "variables"), &mut left_out)?,
        sensitive: sensitive(says, headers),
        left_out,
    })
}

/// All that it has in the place of a credential, sent or not: what is in `runtime`, and in what
/// a request has of its kind.
fn sensitive(runtime: &Value, own: &Value) -> Vec<Sensitive> {
    let auth = [at(runtime, "auth"), at(own, "auth")];
    let mut found: Vec<Sensitive> = auth.into_iter().flat_map(sensitive_in).collect();
    for field in ["headers", "metadata", "params"] {
        found.extend(list(own, field).iter().map(|one| row(one).sensitive()));
    }
    found
}

fn variables(all: &[Value], left_out: &mut Vec<What>) -> Result<Variables, NotPostman> {
    let mut found = items::flat();
    for one in all {
        let name = text(one, "name");
        // Also where it is off: something else can give it a value.
        if is_true(one, "secret") {
            found.keep_secret(name.trim().to_owned())?;
        }
        let is_off = one.get("enabled").and_then(Value::as_bool) == Some(false);
        if is_off || is_true(one, "disabled") {
            left_out.push(What::VariableOff(for_people(&name)));
            continue;
        }
        let own = chosen(at(one, "value"), "value");
        let (kind, value) = match own.get("data") {
            Some(data) => (text(own, "type"), text_of(data)),
            None if own.is_object() => ("object".to_owned(), text_of(own)),
            None => (String::new(), text_of(own)),
        };
        items::add(&mut found, &name, value, &kind)?;
    }
    Ok(found.variables)
}

/// What a folder says of itself, or a whole collection.
pub(super) fn folder(says: &Value, name: &str) -> Result<Folder, NotPostman> {
    let own = at(says, "request");
    let mut common = common(own, own)?;
    common.auth = items::who_of_folder(who(at(own, "auth")));
    let info = at(says, "info");
    if !list(info, "tags").is_empty() {
        common.left_out.push(What::Part("tags".to_owned()));
    }
    let known = [
        "headers",
        "auth",
        "variables",
        "scripts",
        "actions",
        "assertions",
    ];
    common.left_out.extend(others(own, &known));
    let own_name = text(info, "name");
    let docs = prose(says, "docs");
    Ok(Folder {
        name: if own_name.is_empty() {
            name.to_owned()
        } else {
            own_name
        },
        description: if docs.is_empty() {
            prose(info, "description")
        } else {
            docs
        },
        says: common,
        key: items::key(&text(info, "seq")),
        ..Folder::default()
    })
}

/// A request, called as `name` when it does not say it.
pub(super) fn request(says: &Value, name: &str) -> Result<Item, NotPostman> {
    let info = at(says, "info");
    let own_name = text(info, "name");
    let name = if own_name.is_empty() {
        name.to_owned()
    } else {
        own_name
    };
    let kind = kind(says);
    let (own, runtime) = (at(says, &kind), at(says, "runtime"));
    let other = items::other_kind(&kind);
    let other = other.or_else(|| (!own.is_object()).then(|| What::NotRead(for_people(&name))));
    if let Some(what) = other {
        let mut sensitive = sensitive(runtime, own);
        sensitive.push(Sensitive::address(text(own, "url")));
        return Ok(Item::Other(name, what, sensitive));
    }
    let mut common = common(runtime, own)?;
    // It was there before.
    let auth = own.get("auth").or(runtime.get("auth"));
    common.auth = who(auth.unwrap_or(&Value::Null));
    if !list(info, "tags").is_empty() {
        common.left_out.push(What::Part("tags".to_owned()));
    }
    let answers = list(says, "examples").len();
    if answers > 0 {
        common.left_out.push(What::Examples(answers));
    }
    let known = ["method", "url", "params", "headers", "body", "auth"];
    common.left_out.extend(others(own, &known));
    let known = ["info", &kind, "runtime", "settings", "docs", "examples"];
    common.left_out.extend(others(says, &known));
    let known = ["variables", "scripts", "assertions", "actions", "auth"];
    common.left_out.extend(others(runtime, &known));
    let is_graphql = kind == "graphql";
    let body = body(at(own, "body"), is_graphql, &mut common.left_out);
    let method = text(own, "method").to_uppercase();
    let (path, query): (Vec<&Value>, Vec<&Value>) = list(own, "params")
        .iter()
        .partition(|one| text(one, "type") == "path");
    let docs = prose(says, "docs");
    let mut request = Request {
        name,
        description: if docs.is_empty() {
            prose(info, "description")
        } else {
            docs
        },
        says: common,
        method: match (method.is_empty(), is_graphql) {
            (true, true) => "POST".to_owned(),
            (true, false) => "GET".to_owned(),
            (false, _) => method,
        },
        url: text(own, "url"),
        path: path
            .into_iter()
            .map(|one| (text(one, "name"), text(one, "value")))
            .collect(),
        body,
        ..Request::default()
    };
    items::parameters(&mut request, query.into_iter().map(row).collect());
    let settings = at(says, "settings").as_object();
    let all = settings.into_iter().flatten();
    let all = all.map(|(name, value)| (name.clone(), text_of(value)));
    items::settings(&mut request, all, settings.is_some());
    request.key = items::key(&text(info, "seq"));
    Ok(Item::Request(Box::new(request)))
}

fn body(own: &Value, is_graphql: bool, left_out: &mut Vec<What>) -> Body {
    if own.as_array().is_some_and(|all| all.len() > 1) {
        left_out.push(What::BodyOff);
    }
    let own = chosen(own, "body");
    if is_graphql {
        return items::graphql(&text(own, "query"), &text(own, "variables"));
    }
    let kind = text(own, "type");
    let data = list(own, "data");
    match kind.as_str() {
        "" | "none" => Body::None,
        "form-urlencoded" => Body::Form(data.iter().map(row).collect()),
        "multipart-form" => Body::Parts(data.iter().flat_map(parts).collect()),
        "file" => {
            let file = |one: &Value| {
                let name = text(one, "filePath");
                (name, text(one, "contentType"), is_true(one, "selected"))
            };
            items::file_body(data.iter().map(file).collect(), left_out)
        }
        kind => items::text_body(kind, &text(own, "data")).unwrap_or_else(|| {
            left_out.push(What::BodyKind(for_people(kind)));
            Body::None
        }),
    }
}

/// A part of a body, or one for each of its files.
fn parts(says: &Value) -> Vec<Part> {
    let part = |value: String, is_file: bool| Part {
        row: Row { value, ..row(says) },
        is_file,
        media: text(says, "contentType"),
    };
    if text(says, "type") != "file" {
        return vec![part(text(says, "value"), false)];
    }
    match at(says, "value") {
        Value::Array(files) => files.iter().map(|file| part(text_of(file), true)).collect(),
        file => vec![part(text_of(file), true)],
    }
}

pub(super) fn environment(says: &Value, name: &str) -> Result<Environment, NotPostman> {
    let mut left_out = Vec::new();
    let own = variables(list(says, "variables"), &mut left_out)?;
    let known = ["name", "variables", "extends", "color", "description"];
    left_out.extend(others(says, &known));
    let extends = at(says, "extends");
    if extends.is_array() {
        left_out.push(What::Part("extends".to_owned()));
    }
    let own_name = text(says, "name");
    Ok(Environment {
        name: if own_name.is_empty() {
            name.to_owned()
        } else {
            own_name
        },
        own,
        extends: extends.as_str().map(str::to_owned),
        left_out,
    })
}

/// A collection that is all in its file.
pub(crate) fn read_whole(says: &Value) -> Result<Theirs, NotPostman> {
    let mut collection = root(says, "")?;
    fill(&mut collection, list(says, "items"), 1)?;
    together(collection, environments(says)?)
}

/// What the file of a collection says of all of it.
pub(super) fn root(says: &Value, name: &str) -> Result<Folder, NotPostman> {
    let mut found = folder(says, name)?;
    items::of_the_collection(at(says, "config"), &mut found.says.left_out);
    Ok(found)
}

/// The environments that are in the file of a collection.
pub(super) fn environments(says: &Value) -> Result<Vec<Environment>, NotPostman> {
    let all = list(at(says, "config"), "environments").iter();
    all.map(|one| environment(one, "")).collect()
}

pub(super) fn together(
    mut collection: Folder,
    environments: Vec<Environment>,
) -> Result<Theirs, NotPostman> {
    let (environments, left_out) = whole(environments)?;
    Ok(Theirs {
        base: std::mem::take(&mut collection.says.variables),
        collections: vec![collection],
        environments,
        left_out,
        ..Theirs::default()
    })
}

fn fill(to: &mut Folder, own: &[Value], depth: usize) -> Result<(), NotPostman> {
    for one in own {
        if kind(one) != "folder" {
            match request(one, "")? {
                Item::Request(request) => to.requests.push(*request),
                Item::Other(name, what, sensitive) => {
                    to.others.push((name, what));
                    to.says.sensitive.extend(sensitive);
                }
            }
            continue;
        }
        let mut next = folder(one, "")?;
        if depth > DEEPEST {
            let name = name_of(Some(&next.name.into()));
            to.says.left_out.push(What::NotRead(name));
            continue;
        }
        fill(&mut next, list(one, "items"), depth + 1)?;
        to.folders.push(next);
    }
    Ok(())
}
