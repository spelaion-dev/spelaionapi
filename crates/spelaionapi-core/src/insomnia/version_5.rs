//! The format 5: a file for each collection, with its folders in folders. What each one says is
//! what the format 4 says, with other names.

use serde_json::{Map, Value, json};

use super::environments::variables;
use super::{Workspace, items};
use crate::importing::{DEEPEST, Folder};
use crate::postman::{NotPostman, What, list, name_of, text_of};

/// What a file is, by what is before its `/5.0`.
fn kind(says: &Value) -> Option<&str> {
    let kind = says.get("type")?.as_str()?;
    let (kind, version) = kind.split_once('/')?;
    let kind = kind
        .strip_suffix(".insomnia.rest")
        .or(kind.strip_suffix(".insomnia"))?;
    version.starts_with('5').then_some(kind)
}

pub(super) fn is_one(says: &Value) -> bool {
    kind(says).is_some()
}

pub(super) fn read(says: &Value) -> Result<Workspace, NotPostman> {
    let kind = kind(says).unwrap_or_default();
    let mut found = Workspace {
        collection: items::folder(&as_4(says))?,
        is_of_all: kind == "environment",
        is_left_out: !matches!(kind, "collection" | "spec" | "environment"),
        ..Workspace::default()
    };
    fill(&mut found.collection, list(says, "collection"), 1)?;
    let mut left_out = Vec::new();
    if let Some(base) = says.get("environments").filter(|base| base.is_object()) {
        found.base = variables(base, &mut left_out)?;
        for sub in list(base, "subEnvironments") {
            let own = variables(sub, &mut left_out)?;
            found.environments.push((items::name(sub), own));
        }
    }
    match kind {
        "mock" => left_out.push(What::Part("mock server".to_owned())),
        "mcpClient" => left_out.push(What::RequestKind("MCP".to_owned())),
        _ => {}
    }
    let jar = says.get("cookieJar").unwrap_or(&Value::Null);
    if !list(jar, "cookies").is_empty() {
        left_out.push(items::part("cookie_jar"));
    }
    let contents = says.pointer("/spec/contents");
    let has_any = match contents {
        Some(Value::Object(own)) => !own.is_empty(),
        Some(other) => !text_of(other).trim().is_empty(),
        None => says.pointer("/spec/file").is_some(),
    };
    if has_any {
        left_out.push(items::part("api_spec"));
    }
    if !list(says, "certificates").is_empty() {
        left_out.push(What::Certificate);
    }
    let suites = list(says, "testSuites").iter();
    let tests: usize = suites.map(|suite| list(suite, "tests").len()).sum();
    if tests > 0 {
        left_out.push(What::Checks(tests));
    }
    found.collection.says.left_out.extend(left_out);
    Ok(found)
}

fn fill(folder: &mut Folder, own: &[Value], depth: usize) -> Result<(), NotPostman> {
    for one in own {
        let name = items::name(one);
        if let Some(children) = one.get("children") {
            if depth > DEEPEST {
                let name = name_of(Some(&name.as_str().into()));
                folder.says.left_out.push(What::NotRead(name));
                continue;
            }
            let mut next = items::folder(&as_4(one))?;
            let children = children.as_array().map_or(&[][..], Vec::as_slice);
            fill(&mut next, children, depth + 1)?;
            folder.folders.push(next);
            continue;
        }
        match other_kind(one) {
            Some(what) => {
                folder.others.push((name, what));
                folder.says.sensitive.extend(items::sensitive_of_other(one));
            }
            None => folder.requests.push(items::request(&as_4(one))),
        }
    }
    Ok(())
}

/// The kind of a request that is not sent once and answered once.
fn other_kind(says: &Value) -> Option<What> {
    let id = says.pointer("/meta/id").and_then(Value::as_str);
    let id = id.unwrap_or_default();
    let kind = if id.starts_with("ws-req") {
        "websocket_request"
    } else if id.starts_with("socketio-req") || says.get("eventListeners").is_some() {
        "socketio_request"
    } else if id.starts_with("greq") || says.get("protoMethodName").is_some() {
        "grpc_request"
    } else if says.get("method").is_none() {
        // Each of the others has one, and only a WebSocket's starts so.
        let url = says.get("url").map(text_of).unwrap_or_default();
        if url.trim_start().starts_with("ws") {
            "websocket_request"
        } else {
            return None;
        }
    } else {
        return None;
    };
    items::other_kind(kind)
}

/// `says` with the names of the format 4.
fn as_4(says: &Value) -> Value {
    let mut now = Map::new();
    for field in [
        "name",
        "url",
        "method",
        "body",
        "parameters",
        "pathParameters",
        "headers",
        "authentication",
        "environment",
        "kvPairData",
        "confidentialKeys",
        "examples",
    ] {
        if let Some(value) = says.get(field) {
            now.insert(field.to_owned(), value.clone());
        }
    }
    for (from, to) in [
        ("/meta/description", "description"),
        ("/meta/id", "_id"),
        ("/meta/sortKey", "metaSortKey"),
        ("/scripts/preRequest", "preRequestScript"),
        ("/scripts/afterResponse", "afterResponseScript"),
        ("/settings/encodeUrl", "settingEncodeUrl"),
        ("/settings/rebuildPath", "settingRebuildPath"),
        ("/settings/followRedirects", "settingFollowRedirects"),
        ("/settings/cookies/send", "settingSendCookies"),
        ("/settings/cookies/store", "settingStoreCookies"),
    ] {
        if let Some(value) = says.pointer(from) {
            now.insert(to.to_owned(), value.clone());
        }
    }
    if says.pointer("/settings/renderRequestBody") == Some(&json!(false)) {
        now.insert("settingDisableRenderRequestBody".to_owned(), true.into());
    }
    Value::Object(now)
}
