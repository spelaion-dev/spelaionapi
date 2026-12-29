//! What a request's file and a folder's `_folder.toml` can say (ADR-002). These types write the
//! files and their JSON Schemas; `reading` reads them, so that every error has its line.

use std::collections::BTreeMap;

use schemars::{JsonSchema, Schema};
use serde::{Deserialize, Serialize};

/// The `schema_version` of requests and folders: what this version writes, and the newest it
/// reads.
pub const REQUEST_SCHEMA_VERSION: u32 = 1;

/// A request: `.spelaion/apis/<collection>/…/<request>.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Format version of this file.
    #[schemars(extend("const" = REQUEST_SCHEMA_VERSION))]
    pub schema_version: u32,
    /// The name people see. By default, the file's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// `GET`, `POST` or any other word. Never a variable.
    pub method: String,
    /// After the folder's `base_url` when it starts with `/`; otherwise, the whole address. It
    /// has no `?`: the query goes in `query`. Each `{name}` takes its value from `[path]`.
    pub url: String,
    /// The query, in order. A row with no `value` is sent as `name`, with no `=`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub query: Vec<Row>,
    /// Headers, in order. They replace the folders' rows of the same name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Row>,
    /// The value of each `{name}` in `url`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub path: BTreeMap<String, String>,
    /// Instead of the folders'. `type = "none"` sends with none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<Auth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<Body>,
    /// What it takes of its answer, by the variable that the requests after it read it from.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub capture: BTreeMap<String, Capture>,
    #[serde(default, skip_serializing_if = "Options::is_empty")]
    pub options: Options,
}

impl Request {
    pub fn new(method: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            schema_version: REQUEST_SCHEMA_VERSION,
            name: None,
            description: None,
            method: method.into(),
            url: url.into(),
            query: Vec::new(),
            headers: Vec::new(),
            path: BTreeMap::new(),
            auth: None,
            body: None,
            capture: BTreeMap::new(),
            options: Options::default(),
        }
    }
}

/// What a folder gives to everything below it: `_folder.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FolderDefaults {
    /// Format version of this file.
    #[schemars(extend("const" = REQUEST_SCHEMA_VERSION))]
    pub schema_version: u32,
    /// The name people see. By default, the folder's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The whole address that a request's `url` goes after. The nearest folder's wins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// Headers of every request below. A nearer row of the same name replaces them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Row>,
    /// The nearest folder's wins, whole.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<Auth>,
    #[serde(default, skip_serializing_if = "Options::is_empty")]
    pub options: Options,
}

impl Default for FolderDefaults {
    fn default() -> Self {
        Self {
            schema_version: REQUEST_SCHEMA_VERSION,
            name: None,
            description: None,
            base_url: None,
            headers: Vec::new(),
            auth: None,
            options: Options::default(),
        }
    }
}

/// A row of a query, of headers or of a form. Order and repeated names are kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub name: String,
    /// Written as it is, and encoded when it is sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// `false`: it is kept here and not sent.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Row {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: Some(value.into()),
            enabled: true,
            description: None,
        }
    }
}

/// A part of a multipart body: a `value` or a `file`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Relative to this file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// `false`: it is kept here and not sent.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

fn yes() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature.
fn is_yes(enabled: &bool) -> bool {
    *enabled
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature.
fn is_no(value: &bool) -> bool {
    !*value
}

/// A `{{name}}` somewhere in a value, for the schemas: what `has_variable` finds.
const VARIABLE: &str = r"\{\{[A-Za-z0-9_.-]+\}\}";

/// How a request says who sends it. A `token`, a `password`, a `client_secret` and an API key's
/// `value` hold a variable: the secret itself is written only in an environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Auth {
    /// With nothing, even if a folder says how.
    None,
    Basic {
        username: String,
        /// Holds a variable, such as `{{api_password}}`.
        #[schemars(regex(pattern = VARIABLE))]
        password: String,
    },
    Bearer {
        /// Holds a variable, such as `{{api_token}}`.
        #[schemars(regex(pattern = VARIABLE))]
        token: String,
    },
    ApiKey {
        /// Of the header or the query parameter.
        name: String,
        /// Holds a variable, such as `{{api_key}}`.
        #[schemars(regex(pattern = VARIABLE))]
        value: String,
        #[serde(rename = "in")]
        place: ApiKeyPlace,
    },
    /// With an OAuth 2.0 token, which is asked for when the request is sent and never written.
    Oauth2(Oauth2),
}

/// How the token is asked for (docs/oauth2.md).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "grant", rename_all = "snake_case")]
pub enum Oauth2 {
    /// The request is of a program, and no person is asked anything (RFC 6749, 4.4).
    ClientCredentials {
        /// The whole address that gives tokens: `https`, or `http` on this computer. It may have
        /// a query, and no variable of it is a secret.
        token_url: String,
        client_id: String,
        /// Holds a variable, such as `{{shop_secret}}`. It goes to `token_url` and nowhere else.
        #[schemars(regex(pattern = VARIABLE))]
        client_secret: String,
        /// Separated by spaces. By default, what the server gives to one that says none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<String>,
    },
    /// The person says yes in their browser (RFC 6749, 4.1), always with PKCE (RFC 7636).
    AuthorizationCode {
        /// The whole address that their browser opens: `https`, or `http` on this computer. It
        /// may have a query, and no variable of it is a secret.
        authorization_url: String,
        /// The same, of the one that gives tokens.
        token_url: String,
        client_id: String,
        /// Holds a variable, such as `{{shop_secret}}`. Without it the client is a public one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(regex(pattern = VARIABLE))]
        client_secret: Option<String>,
        /// Separated by spaces. By default, what the server gives to one that says none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<String>,
        /// Where the browser comes back to, on this computer: `http://127.0.0.1`, with a port
        /// or not, and a path. With no port, any that is free. By default,
        /// `http://127.0.0.1/callback`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(regex(pattern = REDIRECT))]
        redirect_url: Option<String>,
    },
}

/// Where the browser may come back to, for the schemas: what `RedirectUrl::read` takes.
const REDIRECT: &str = r"^http://127\.0\.0\.1(:[1-9][0-9]{0,4})?(/[A-Za-z0-9._~/-]*)?$";

impl Oauth2 {
    /// What is written in it, in the order of its fields.
    pub(crate) fn texts(&self) -> Vec<&String> {
        match self {
            Self::ClientCredentials {
                token_url,
                client_id,
                client_secret,
                scope,
            } => [token_url, client_id, client_secret]
                .into_iter()
                .chain(scope)
                .collect(),
            Self::AuthorizationCode {
                authorization_url,
                token_url,
                client_id,
                client_secret,
                scope,
                redirect_url,
            } => [authorization_url, token_url, client_id]
                .into_iter()
                .chain(client_secret)
                .chain(scope)
                .chain(redirect_url)
                .collect(),
        }
    }

    /// The same, to be changed.
    pub(crate) fn texts_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::ClientCredentials {
                token_url,
                client_id,
                client_secret,
                scope,
            } => [token_url, client_id, client_secret]
                .into_iter()
                .chain(scope)
                .collect(),
            Self::AuthorizationCode {
                authorization_url,
                token_url,
                client_id,
                client_secret,
                scope,
                redirect_url,
            } => [authorization_url, token_url, client_id]
                .into_iter()
                .chain(client_secret)
                .chain(scope)
                .chain(redirect_url)
                .collect(),
        }
    }

    /// The ones that something is sent to, or that the browser opens.
    pub(crate) fn addresses(&self) -> Vec<&str> {
        match self {
            Self::ClientCredentials { token_url, .. } => vec![token_url],
            Self::AuthorizationCode {
                authorization_url,
                token_url,
                ..
            } => vec![authorization_url, token_url],
        }
    }

    /// What may be secret of it is taken out of each: of an address, what it has of one; of the
    /// client's secret, all; and of the rest, only what has the shape of one.
    pub(crate) fn hide(
        &mut self,
        mut address: impl FnMut(&mut String),
        secret: impl FnOnce(&mut String),
        name: impl FnMut(&mut String),
    ) {
        match self {
            Self::ClientCredentials {
                token_url,
                client_id,
                client_secret,
                scope,
            } => {
                address(token_url);
                secret(client_secret);
                [client_id].into_iter().chain(scope).for_each(name);
            }
            Self::AuthorizationCode {
                authorization_url,
                token_url,
                client_id,
                client_secret,
                scope,
                redirect_url,
            } => {
                address(authorization_url);
                address(token_url);
                if let Some(client_secret) = client_secret {
                    secret(client_secret);
                }
                let others = [client_id].into_iter().chain(scope).chain(redirect_url);
                others.for_each(name);
            }
        }
    }

    pub fn token_url(&self) -> &str {
        match self {
            Self::ClientCredentials { token_url, .. }
            | Self::AuthorizationCode { token_url, .. } => token_url,
        }
    }

    pub fn client_id(&self) -> &str {
        match self {
            Self::ClientCredentials { client_id, .. }
            | Self::AuthorizationCode { client_id, .. } => client_id,
        }
    }

    pub fn client_secret(&self) -> Option<&str> {
        match self {
            Self::ClientCredentials { client_secret, .. } => Some(client_secret),
            Self::AuthorizationCode { client_secret, .. } => client_secret.as_deref(),
        }
    }

    pub fn scope(&self) -> Option<&str> {
        match self {
            Self::ClientCredentials { scope, .. } | Self::AuthorizationCode { scope, .. } => {
                scope.as_deref()
            }
        }
    }
}

impl Auth {
    /// The header that it is sent in; `None` when it is in none.
    pub fn header(&self) -> Option<&str> {
        match self {
            Self::Basic { .. } | Self::Bearer { .. } | Self::Oauth2(_) => Some("Authorization"),
            Self::ApiKey {
                name,
                place: ApiKeyPlace::Header,
                ..
            } => Some(name.trim()),
            Self::None
            | Self::ApiKey {
                place: ApiKeyPlace::Query,
                ..
            } => None,
        }
    }

    /// What its secret is called where it is sent; `None` when it sends none.
    pub(crate) fn credential_name(&self) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Basic { .. } | Self::Bearer { .. } | Self::Oauth2(_) => self.header(),
            Self::ApiKey { name, .. } => Some(name),
        }
    }

    /// Whether `header` says who sends the request too: only one of the two can.
    pub fn is_said_by(&self, header: &str) -> bool {
        let own = self.header();
        *self != Self::None
            && (header.eq_ignore_ascii_case("authorization")
                || own.is_some_and(|own| own.eq_ignore_ascii_case(header)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyPlace {
    Header,
    Query,
}

/// A request's body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
#[schemars(extend("unevaluatedProperties" = false))]
pub enum Body {
    Json(Content),
    Xml(Content),
    Text(Content),
    /// `application/x-www-form-urlencoded`.
    Form {
        fields: Vec<Row>,
    },
    /// `multipart/form-data`.
    Multipart {
        parts: Vec<Part>,
    },
    /// A file's bytes, as they are.
    File {
        /// Relative to this file.
        file: String,
    },
}

/// A body written here, or a file beside the request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[schemars(transform = one_of)]
pub enum Content {
    Text {
        /// Sent with LF line ends.
        text: String,
        /// `false`: `{{` in `text` is sent as it is.
        #[serde(default = "yes", skip_serializing_if = "is_yes")]
        variables: bool,
    },
    File {
        /// Relative to this file, and sent as it is.
        file: String,
    },
}

/// A `text` or a `file`, never both.
fn one_of(schema: &mut Schema) {
    if let Some(any) = schema.remove("anyOf") {
        schema.insert("oneOf".to_owned(), any);
    }
}

/// A value of an answer, for the requests that are sent after it (`docs/capture.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(extend("unevaluatedProperties" = false))]
pub struct Capture {
    #[serde(flatten)]
    pub from: CaptureFrom,
    /// A regular expression: of the value, only what its first group finds, or all that it finds
    /// when it has no group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matches: Option<String>,
    /// `true`: it is hidden, and it goes only where the environment's secrets may.
    #[serde(default, skip_serializing_if = "is_no")]
    pub secret: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Capture {
    pub fn new(from: CaptureFrom) -> Self {
        Self {
            from,
            matches: None,
            secret: false,
            description: None,
        }
    }
}

/// Where in an answer a value is. None of it has variables.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum CaptureFrom {
    /// In a body that is JSON.
    Json {
        /// A JSONPath (RFC 9535), such as `$.user.id`.
        at: String,
    },
    /// In a body that is XML.
    Xml {
        /// An XPath 1.0, such as `/order/@id`.
        at: String,
    },
    Header {
        /// Its name, in any case.
        at: String,
    },
    /// One that the answer sets.
    Cookie {
        /// Its name.
        at: String,
    },
    /// The whole body, as text.
    Body,
    /// The status: a number of three digits.
    Status,
}

/// How a request is sent. What a request leaves out, its nearest folder that has it gives.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Options {
    /// In seconds, from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub connect_timeout: Option<u32>,
    /// Of the whole send. In seconds, from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub timeout: Option<u32>,
    /// By default, `true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow_redirects: Option<bool>,
}

impl Options {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
