//! A folder and a request of Insomnia's, as the format 4 says them.

use serde_json::Value;

use super::environments::variables;
use crate::importing::{Body, Common, Folder, Key, Part, Request, Row, Variables, Who, Written};
use crate::postman::{
    NotPostman, Sensitive, What, for_people, is_true, list, sensitive_in, text_of,
};

fn text(says: &Value, field: &str) -> String {
    says.get(field).map(text_of).unwrap_or_default()
}

pub(super) fn name(says: &Value) -> String {
    text(says, "name")
}

fn key(says: &Value) -> Option<Key> {
    Some(Key {
        number: says.get("metaSortKey")?.as_f64()?,
        id: text(says, "_id"),
    })
}

/// What a folder, or a whole workspace, says of itself.
pub(super) fn folder(says: &Value) -> Result<Folder, NotPostman> {
    let mut common = common(says);
    let own = says.get("environment").is_some_and(Value::is_object)
        || !list(says, "kvPairData").is_empty();
    if own {
        common.variables = variables(says, &mut common.left_out)?;
    }
    Ok(Folder {
        name: name(says),
        description: text(says, "description"),
        says: common,
        key: key(says),
        ..Folder::default()
    })
}

fn common(says: &Value) -> Common {
    let mut left_out = Vec::new();
    let has_script = ["preRequestScript", "afterResponseScript"]
        .into_iter()
        .any(|field| !text(says, field).trim().is_empty());
    if has_script {
        left_out.push(What::Script);
    }
    Common {
        headers: list(says, "headers").iter().map(row).collect(),
        auth: who(says.get("authentication"), &mut left_out),
        variables: Variables::default(),
        sensitive: sensitive(says),
        left_out,
    }
}

/// The same as `sensitive`, of a request that has no place here: with what its address has.
pub(super) fn sensitive_of_other(says: &Value) -> Vec<Sensitive> {
    let mut found = sensitive(says);
    found.push(Sensitive::address(text(says, "url")));
    found
}

/// All that `says` has in the place of a credential, sent or not.
fn sensitive(says: &Value) -> Vec<Sensitive> {
    let mut found = sensitive_in(says.get("authentication").unwrap_or(&Value::Null));
    for field in ["headers", "metadata", "parameters", "pathParameters"] {
        found.extend(list(says, field).iter().map(|one| row(one).sensitive()));
    }
    found
}

fn row(says: &Value) -> Row {
    Row {
        name: name(says),
        value: text(says, "value"),
        enabled: !is_true(says, "disabled"),
        description: text(says, "description"),
    }
}

fn who(says: Option<&Value>, left_out: &mut Vec<What>) -> Option<Who> {
    let says = says.filter(|says| says.is_object())?;
    let kind = text(says, "type");
    if kind.is_empty() {
        return None;
    }
    if kind == "none" {
        return Some(Who::Nobody);
    }
    if is_true(says, "disabled") {
        left_out.push(What::Part("authentication".to_owned()));
        return None;
    }
    if is_true(says, "useISO88591") {
        left_out.push(What::Setting("useISO88591".to_owned()));
    }
    Some(match (kind.as_str(), text(says, "addTo").as_str()) {
        ("basic", _) => Who::Basic {
            username: text(says, "username"),
            password: text(says, "password"),
        },
        ("bearer", _) => {
            let (prefix, token) = (text(says, "prefix"), text(says, "token"));
            let prefix = prefix.trim();
            if prefix.is_empty() || prefix.eq_ignore_ascii_case("bearer") {
                Who::Bearer(token)
            } else {
                Who::Key {
                    name: "Authorization".to_owned(),
                    value: format!("{prefix} {token}"),
                    is_in_query: false,
                }
            }
        }
        ("apikey", "" | "header" | "queryParams") => Who::Key {
            name: text(says, "key"),
            value: text(says, "value"),
            is_in_query: text(says, "addTo") == "queryParams",
        },
        _ => Who::Other(kind),
    })
}

pub(super) fn request(says: &Value) -> Request {
    let mut common = common(says);
    let answers = list(says, "examples").len();
    if answers > 0 {
        common.left_out.push(What::Examples(answers));
    }
    // What is not as it is when nobody touches it.
    for (field, usual, shown) in [
        ("settingRebuildPath", true, "rebuildPath"),
        (
            "settingDisableRenderRequestBody",
            false,
            "renderRequestBody",
        ),
    ] {
        let own = says.get(field).and_then(Value::as_bool);
        if own.is_some_and(|own| own != usual) {
            common.left_out.push(What::Setting(shown.to_owned()));
        }
    }
    let is_off = |field: &str| says.get(field).and_then(Value::as_bool) == Some(false);
    let encodes_nothing = is_off("settingEncodeUrl");
    let path = list(says, "pathParameters").iter();
    Request {
        name: name(says),
        description: text(says, "description"),
        says: common,
        key: key(says),
        wins: None,
        method: text(says, "method"),
        url: text(says, "url"),
        query: list(says, "parameters").iter().map(row).collect(),
        written: match encodes_nothing {
            true => Written::WithNoSign,
            false => Written::WithPlus,
        },
        encodes_nothing,
        path: path.map(|one| (name(one), text(one, "value"))).collect(),
        body: body(says.get("body").unwrap_or(&Value::Null)),
        follow_redirects: match text(says, "settingFollowRedirects").as_str() {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        },
        max_redirects: None,
        http_version: None,
        send_cookies: is_off("settingSendCookies").then_some(false),
        accept_cookies: is_off("settingStoreCookies").then_some(false),
        timeout: None,
    }
}

fn body(says: &Value) -> Body {
    let media = text(says, "mimeType");
    let kind = media.split(';').next().unwrap_or_default().trim();
    let file = text(says, "fileName");
    match kind.to_lowercase().as_str() {
        "application/x-www-form-urlencoded" if says.get("params").is_some() => {
            Body::Form(list(says, "params").iter().map(row).collect())
        }
        "multipart/form-data" if says.get("params").is_some() => {
            let part = |says: &Value| {
                let is_file = text(says, "type") == "file";
                let mut row = row(says);
                if is_file {
                    row.value = text(says, "fileName");
                }
                let media = says.get("multiline").and_then(Value::as_str);
                Part {
                    row,
                    is_file,
                    media: media.unwrap_or_default().to_owned(),
                }
            };
            Body::Parts(list(says, "params").iter().map(part).collect())
        }
        _ if !file.is_empty() => Body::File { name: file, media },
        // Its text is all that is sent: a JSON with the query and its variables.
        "application/graphql" => Body::Text {
            text: text(says, "text"),
            media: "application/json".to_owned(),
        },
        _ => Body::Text {
            text: text(says, "text"),
            media,
        },
    }
}

/// What a request of another kind is called, by its `_type` in the format 4.
pub(super) fn other_kind(kind: &str) -> Option<What> {
    let shown = match kind {
        "grpc_request" => "gRPC",
        "websocket_request" => "WebSocket",
        "socketio_request" => "Socket.IO",
        "mcp_request" => "MCP",
        _ => return None,
    };
    Some(What::RequestKind(shown.to_owned()))
}

/// A part of a workspace that is not here, as people read it.
pub(super) fn part(kind: &str) -> What {
    What::Part(for_people(&kind.replace('_', " ")))
}
