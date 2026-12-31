//! What the two formats of Bruno's say with the same names.

use std::borrow::Cow;
use std::collections::BTreeSet;

use serde_json::Value;

use crate::collections::MOST_REDIRECTS;
use crate::importing::{Body, Flat, Key, Request, Row, Who, Written, without_comments};
use crate::postman::{NotPostman, Sensitive, What, for_people};

/// What a file of a request, or an item, is.
pub(super) enum Item {
    Request(Box<Request>),
    /// It has no place here: its name, and why. With what it has in the place of a credential.
    Other(String, What, Vec<Sensitive>),
}

/// The place of something, by its `seq`.
pub(super) fn key(seq: &str) -> Option<Key> {
    let number: f64 = seq.trim().parse().ok()?;
    number.is_finite().then(|| Key {
        number,
        ..Key::default()
    })
}

/// So many are followed when nobody changes it.
const REDIRECTS: &str = "5";

/// Who sends a request. `None` when it is what it is in that says it.
pub(super) fn who(kind: &str, says: impl Fn(&str) -> String) -> Option<Who> {
    Some(match kind.trim() {
        "inherit" => return None,
        "" | "none" => Who::Nobody,
        "basic" => Who::Basic {
            username: says("username"),
            password: says("password"),
        },
        "bearer" => Who::Bearer(says("token")),
        "apikey" => Who::Key {
            name: says("key"),
            value: says("value"),
            is_in_query: says("placement").starts_with("query"),
        },
        other => Who::Other(for_people(other)),
    })
}

/// A folder that says nobody leaves it to what it is in.
pub(super) fn who_of_folder(who: Option<Who>) -> Option<Who> {
    who.filter(|who| !who.is_nobody())
}

/// What a kind of request that is not here is called.
pub(super) fn other_kind(kind: &str) -> Option<What> {
    let shown = match kind.trim() {
        "" | "http" | "graphql" => return None,
        "grpc" => "gRPC",
        "ws" | "websocket" => "WebSocket",
        other => other,
    };
    Some(What::RequestKind(for_people(shown)))
}

/// The body that is one text.
pub(super) fn text_body(kind: &str, text: &str) -> Option<Body> {
    let (text, media) = match kind {
        "json" => (without_comments(text), "application/json"),
        "text" => (text.to_owned(), "text/plain"),
        "xml" => (text.to_owned(), "application/xml"),
        "sparql" => (text.to_owned(), "application/sparql-query"),
        _ => return None,
    };
    Some(Body::Text {
        text,
        media: media.to_owned(),
    })
}

pub(super) fn graphql(query: &str, variables: &str) -> Body {
    Body::Graphql {
        query: query.to_owned(),
        variables: without_comments(variables),
        operation: String::new(),
    }
}

/// One of the files is the body: the first that is chosen.
pub(super) fn file_body(files: Vec<(String, String, bool)>, left_out: &mut Vec<What>) -> Body {
    if files.iter().any(|(.., is_chosen)| !is_chosen) {
        left_out.push(What::BodyOff);
    }
    let chosen = files.into_iter().find(|(.., is_chosen)| *is_chosen);
    chosen.map_or(Body::None, |(name, media, _)| Body::File {
        name,
        media: if media.is_empty() {
            "application/octet-stream".to_owned()
        } else {
            media
        },
    })
}

/// Its parameters, which its address has too: what the address says is what is sent, and the
/// others are the ones that are off.
pub(super) fn parameters(request: &mut Request, mut rows: Vec<Row>) {
    let (whole, fragment) = match request.url.split_once('#') {
        Some((whole, fragment)) => (whole, format!("#{fragment}")),
        None => (request.url.as_str(), String::new()),
    };
    let on: Vec<&Row> = rows.iter().filter(|row| row.enabled).collect();
    // One with a `&` is two in the address.
    let is_one = |row: &&Row| !row.name.contains(['&', '=']) && !row.value.contains('&');
    let is_the_same = !on.is_empty() && on.iter().all(is_one);
    let on: Vec<String> = on
        .iter()
        .map(|row| format!("{}={}", row.name, row.value))
        .collect();
    if is_the_same
        && let Some(address) = whole.strip_suffix(&on.join("&"))
        && let Some(address) = address.strip_suffix('?')
    {
        request.url = format!("{address}{fragment}");
    } else {
        // One that the address does not have is not sent: it is here, and off.
        let own = whole.split_once('?').map_or("", |(_, own)| own);
        let written = own.split('&').filter_map(|part| part.split('=').next());
        let written: BTreeSet<&str> = written.collect();
        let read = url::form_urlencoded::parse(own.as_bytes()).map(|(name, _)| name);
        let read: BTreeSet<Cow<'_, str>> = read.collect();
        let is_there = |name: &str| written.contains(name) || read.contains(name);
        rows.retain(|row| !row.enabled || !is_there(&row.name));
        for row in &mut rows {
            row.enabled = false;
        }
    }
    request.query = rows;
}

/// How it is sent. `encodes` when nothing says whether its address is written as it is sent.
pub(super) fn settings(
    request: &mut Request,
    all: impl Iterator<Item = (String, String)>,
    encodes: bool,
) {
    let mut encodes = encodes;
    let mut redirects = String::new();
    for (name, value) in all {
        match name.as_str() {
            "encodeUrl" => {
                encodes = value == "true";
                request.encodes_nothing = value == "false";
            }
            "followRedirects" => request.follow_redirects = Some(value == "true"),
            // In milliseconds, and 0 is none.
            "timeout" => {
                let own = value.parse::<u64>().ok().filter(|own| *own > 0);
                request.timeout = own.map(|own| own.div_ceil(1000));
            }
            "maxRedirects" if value == REDIRECTS || value.is_empty() => {}
            "maxRedirects" => redirects = value,
            // Here no credential goes to another server, whatever it says.
            "forwardAuthorizationHeader" => {}
            other => {
                let what = What::Setting(for_people(other));
                request.says.left_out.push(what);
            }
        }
    }
    match redirects.parse() {
        Ok(0) => request.follow_redirects = Some(false),
        Ok(most) if most <= MOST_REDIRECTS => request.max_redirects = Some(most),
        // How many says nothing where none is followed.
        Ok(_) | Err(_) if redirects.is_empty() || request.follow_redirects == Some(false) => {}
        Ok(_) | Err(_) => {
            let what = What::Setting("maxRedirects".to_owned());
            request.says.left_out.push(what);
        }
    }
    request.written = if encodes {
        Written::Plain
    } else {
        Written::AsSent
    };
}

/// The variables of something, which can be objects.
pub(super) fn flat() -> Flat {
    Flat::new('.', str::to_owned, true)
}

/// Adds one, of the kind that it says.
pub(super) fn add(to: &mut Flat, name: &str, value: String, kind: &str) -> Result<(), NotPostman> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Ok(());
    }
    if kind == "object"
        && let Ok(says @ (Value::Object(_) | Value::Array(_))) = serde_json::from_str(&value)
    {
        return to.flatten(name, &says);
    }
    to.add(name, value)
}

/// What a collection's own file has that is not in its folders.
pub(super) fn of_the_collection(config: &Value, left_out: &mut Vec<What>) {
    let has_any = |value: Option<&Value>| match value {
        Some(Value::Array(all)) => !all.is_empty(),
        Some(Value::Object(all)) => !all.is_empty(),
        Some(_) | None => false,
    };
    let proxy = config.get("proxy").unwrap_or(&Value::Null);
    let hosts = ["/hostname", "/config/hostname"].map(|at| proxy.pointer(at));
    let is_text = |host: &Value| host.as_str().is_some_and(|host| !host.is_empty());
    if hosts.into_iter().flatten().any(is_text) {
        left_out.push(What::Proxy);
    }
    let certificates = config.get("clientCertificates");
    let is_list = certificates.is_some_and(Value::is_array);
    let certificates = certificates.filter(|_| is_list);
    let certificates = certificates.or(config.pointer("/clientCertificates/certs"));
    if has_any(certificates) {
        left_out.push(What::Certificate);
    }
    let files = ["/protobuf/protoFiles", "/protobuf/importPaths"];
    if files.into_iter().any(|at| has_any(config.pointer(at))) {
        left_out.push(What::Part("protobuf".to_owned()));
    }
}
