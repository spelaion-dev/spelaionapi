//! A tab to be copied for somebody else to send, as a command (`curl`) or as code (`code`): what
//! would be sent, with its variables as they are written and what may be secret hidden, unless it
//! is asked for. What is hidden is `crate::secrets`'s.

use std::collections::BTreeMap;

use url::{Url, form_urlencoded};

use crate::collections::{
    ApiKeyPlace, Auth, Beside, Body, Content, GraphQl, GraphQlDocument, Inherited, Row,
    around_variables, encoded_in_path, fill_path, is_same_server, variables_in,
};
use crate::graphql::{Besides, GraphQlProblem, goes_in_address};
use crate::secrets::Hiding;
use crate::send::{
    Draft, DraftProblem, OutgoingProblem, as_it_reads, read_header, read_method, sent_parts,
};

/// Whether a copy has what may be secret in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secrets {
    Hidden,
    /// The person asked for them.
    Shown,
}

/// A command to be copied. It may have a secret, if it was asked for: it has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Copied {
    pub text: String,
    /// What is not in it, by its name: `HIDDEN` is in its place.
    pub hidden: Vec<String>,
}

/// In the place of a secret. It means nothing to a shell, to an address nor to a JSON.
pub(crate) const HIDDEN: &str = "HIDDEN";

/// What is copied of a tab, however it is written then. It may have a secret: it has no `Debug`.
pub(crate) struct Resolved {
    pub address: String,
    /// The user and the password that it is sent with.
    pub user: Option<(String, String)>,
    pub headers: Vec<Row>,
    pub body: Option<Body>,
    /// Where the files of the body are named from.
    pub beside: Option<Beside>,
    pub hidden: Vec<String>,
}

/// `draft` with what its folders give. It opens nothing and sends nothing.
pub(crate) fn resolve(
    draft: &Draft,
    given: Option<Inherited>,
    secrets: Secrets,
) -> Result<Resolved, DraftProblem> {
    let whole = draft.whole(given, |_| false)?;
    let mut address = whole.address();
    let given = whole.given;
    if secrets == Secrets::Shown {
        // The one that a send would stop is not written to go there either.
        for credential in &given.credentials {
            let own = credential.folder.base_url.as_deref();
            let goes_after_it =
                draft.address.trim().starts_with('/') && own == given.base_url.as_deref();
            if !(goes_after_it || is_same_server(&address, own)) || !credential.is_for_its_host() {
                return Err(DraftProblem::CredentialElsewhere {
                    name: credential.name.clone(),
                    file: credential.folder.file.clone(),
                });
            }
        }
    }

    check(draft, &address, &given.headers)?;
    let mut hiding = Hiding::new(HIDDEN);
    let mut headers = given.headers;
    let mut path = draft.path.clone();
    if secrets == Secrets::Hidden {
        // Before it is encoded: with a `%20` before it, a key has another shape.
        address = hiding.address(&address);
        // By its name: once it is in the address it has none.
        path.retain(|name, _| address.contains(&format!("{{{name}}}")));
        for (name, value) in &mut path {
            *value = hiding.value(name, value);
        }
    }
    address = with_path(&address, &path)?;
    let mut user = None;
    let mut is_signed = false;
    match given.auth {
        Auth::None => {}
        Auth::Basic { username, password } => user = Some((username, password)),
        Auth::Bearer { token } => {
            headers.push(Row::new("Authorization", format!("Bearer {token}")))
        }
        Auth::ApiKey { name, value, place } => {
            // Whatever it is called, it is a secret.
            let value = match secrets {
                Secrets::Hidden => hiding.key(&name, &value),
                Secrets::Shown => value,
            };
            match place {
                ApiKeyPlace::Header => headers.push(Row::new(name, value)),
                ApiKeyPlace::Query => {
                    let sign = if address.contains('?') { '&' } else { '?' };
                    address = format!("{address}{sign}{}={}", encoded(&name), encoded(&value));
                }
            }
        }
        Auth::Aws { .. } => is_signed = true,
    }
    let mut body = draft.body.clone();
    if secrets == Secrets::Hidden {
        address = hiding.address(&address);
        hiding.rows(&mut headers);
        user = user.map(|(name, password)| {
            let name = if password.is_empty() {
                // Some services have their key as the user.
                hiding.key("username", &name)
            } else {
                hiding.name(&name, &name)
            };
            (name, hiding.value("password", &password))
        });
        if let Some(body) = &mut body {
            hiding.body(body);
        }
    }
    if is_signed {
        // A signature is made as it is sent, and lasts for some minutes. Neither it nor its keys
        // are ever copied, whatever was asked for: a command would sign nothing with them.
        let name = "Authorization".to_owned();
        headers.push(Row::new(&*name, format!("AWS4-HMAC-SHA256 {HIDDEN}")));
        hiding.hidden.push(name);
    }
    if let Some(Body::Graphql(says)) = &body {
        body = match graphql(says, &draft.method)? {
            GraphQlSent::Nothing => None,
            GraphQlSent::InAddress(parameters) => {
                let sign = if address.contains('?') { '&' } else { '?' };
                address = format!("{address}{sign}{parameters}");
                if secrets == Secrets::Hidden {
                    // As in any other parameter: one that has a secret inside is hidden whole.
                    address = hiding.address(&address);
                }
                None
            }
            GraphQlSent::AsJson(text) => Some(Body::Json(Content::Text {
                text,
                variables: says.variables,
            })),
        };
    }
    Ok(Resolved {
        address,
        user,
        headers,
        body,
        beside: given.beside,
        hidden: hiding.hidden,
    })
}

enum GraphQlSent {
    Nothing,
    InAddress(String),
    AsJson(String),
}

/// What a server is asked as it is sent by `method`, with its variables as they are written.
fn graphql(says: &GraphQl, method: &str) -> Result<GraphQlSent, DraftProblem> {
    let besides = Besides::of(says);
    let document = match &says.document {
        GraphQlDocument::Query { query } => query.replace("\r\n", "\n"),
        GraphQlDocument::File { file } => {
            let file = file.clone();
            return Err(GraphQlProblem::CopiedFromFile { file }.into());
        }
    };
    if document.trim().is_empty() && besides.is_empty() {
        return Ok(GraphQlSent::Nothing);
    }
    // One of its variables can have a whole operation, or a fragment.
    if !says.variables || variables_in(&document).0 == 0 {
        besides.check_operation(&document)?;
    }
    Ok(if goes_in_address(method) {
        // One that is replaced is encoded then.
        let encode = |value: &str| match says.variables {
            true => around_variables(value, encoded_in_path),
            false => encoded_in_path(value),
        };
        GraphQlSent::InAddress(besides.in_address(&document, encode)?)
    } else {
        GraphQlSent::AsJson(besides.as_json(&document))
    })
}

/// Refuses what a send would refuse and that would be something else in a copy: a header or a
/// method that go on in another line, or an address that a command would read as an option.
fn check(draft: &Draft, address: &str, headers: &[Row]) -> Result<(), DraftProblem> {
    read_method(&draft.method)?;
    if address.starts_with('-') {
        return Err(OutgoingProblem::NotAddress.into());
    }
    for row in headers {
        read_header(&row.name, row.value.as_deref().unwrap_or_default())?;
    }
    // As it is written: a word that hides a number would not be one.
    if let Some(Body::Graphql(says)) = &draft.body {
        Besides::of(says).check_unsent()?;
    }
    if let Some(Body::Multipart { parts }) = &draft.body {
        for says in sent_parts(parts).filter_map(|part| part.content_type.as_ref()) {
            read_header("Content-Type", says)?;
        }
    }
    Ok(())
}

/// A value as a query or a form has it. A variable is encoded once it is replaced.
pub(crate) fn encoded(value: &str) -> String {
    around_variables(value, |text| {
        form_urlencoded::byte_serialize(text.as_bytes()).collect()
    })
}

/// `address` as it is sent, with the values that its path has. One that is not there yet stays
/// as `{name}`.
fn with_path(address: &str, values: &BTreeMap<String, String>) -> Result<String, DraftProblem> {
    let address = &address[..address.find('#').unwrap_or(address.len())];
    let (path, query) = address.split_at(address.find('?').unwrap_or(address.len()));
    let mut path = path.to_owned();
    let is_known = |value: &String| !value.is_empty() && variables_in(value).0 == 0;
    if variables_in(&path).0 == 0 && values.values().all(is_known) {
        path = fill_path(&path, values).or_else(|problem| match problem {
            crate::collections::PathProblem::NoValue { .. } => Ok(path),
            problem => Err(problem),
        })?;
    } else {
        for (name, value) in values.iter().filter(|(_, value)| !value.is_empty()) {
            // One of the path is not one of the environment: `{id}` is in `{{id}}` too.
            let (from, marked) = (format!("{{{name}}}"), format!("\0{name}\0"));
            path = path
                .replace(&format!("{{{from}}}"), &marked)
                .replace(&from, value)
                .replace(&marked, &format!("{{{from}}}"));
        }
    }
    let whole = path + &as_it_reads(query);
    Ok(match Url::parse(&whole) {
        // `{` would be encoded in a path.
        Ok(url) if !whole.contains(['{', '}']) => url.into(),
        // Whoever reads an address takes these out of it.
        Ok(_) | Err(_) => whole.replace(['\t', '\n', '\r'], "").replace(' ', "%20"),
    })
}

/// A file of a body, by its whole path: who runs the command may be anywhere.
pub(crate) fn whole_path(file: &str, beside: Option<&Beside>) -> String {
    beside.map_or_else(|| file.to_owned(), |b| b.at(file).display().to_string())
}
