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
    /// Where it goes among the folders and the requests beside it, the lowest first. What has none
    /// goes after them, by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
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
            order: None,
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

    /// Whether both say the same, wherever each one goes among the others.
    pub fn says_but_order(&self, other: &Self) -> bool {
        let order = other.order;
        let here = Self {
            order,
            ..self.clone()
        };
        here == *other
    }
}

impl FolderDefaults {
    /// Whether it says nothing of what is sent: only what people see, and where it goes.
    pub(crate) fn gives_nothing(&self) -> bool {
        let for_people = Self {
            schema_version: self.schema_version,
            name: self.name.clone(),
            description: self.description.clone(),
            order: self.order,
            ..Self::default()
        };
        *self == for_people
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
    /// Where it goes among the folders and the requests beside it, the lowest first. What has none
    /// goes after them, by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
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
            order: None,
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

/// How a request says who sends it. A `token`, a `password`, an API key's `value` and the keys that
/// it is signed with hold a variable: the secret itself is written only in an environment.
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
    /// Signature Version 4 of AWS, made over what is sent, when it is.
    Aws {
        /// Holds a variable, such as `{{aws_access_key}}`.
        #[schemars(regex(pattern = VARIABLE))]
        access_key: String,
        /// Holds a variable, such as `{{aws_secret_key}}`. It signs, and is never sent.
        #[schemars(regex(pattern = VARIABLE))]
        secret_key: String,
        /// Of keys that last for a while. Holds a variable, such as `{{aws_session_token}}`: one
        /// that is worth nothing sends none.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[schemars(regex(pattern = VARIABLE))]
        session_token: Option<String>,
        /// Such as `eu-west-1`.
        region: String,
        /// As AWS calls it to sign: `s3`, or `execute-api` for an API Gateway.
        service: String,
    },
    /// A JSON Web Token (RFC 7519), signed when it is sent.
    Jwt {
        algorithm: JwtAlgorithm,
        /// Holds a variable, such as `{{reports_key}}`: a text for HS, and a private key in PEM for
        /// the others. It signs, and is never sent.
        #[schemars(regex(pattern = VARIABLE))]
        key: String,
        /// A JSON object, as text: `{ "iss": "shop", "sub": "{{api_user}}" }`.
        claims: String,
        /// What its header has besides `alg` and `typ`, as a JSON object too.
        #[serde(skip_serializing_if = "Option::is_none")]
        header: Option<String>,
        /// In seconds, from 1: it is sent with its `iat` and its `exp`, from that moment. Without
        /// it, it has the times that its claims say, or none.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[schemars(range(min = 1))]
        expires_in: Option<u32>,
        /// Where it goes: in a header, if it does not say it.
        #[serde(rename = "in", skip_serializing_if = "Option::is_none")]
        place: Option<ApiKeyPlace>,
        /// Of the header or of the parameter: `Authorization` or `access_token`, if it does not say
        /// it.
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// What goes before it, and a space. In a header, `Bearer` if it does not say it.
        #[serde(skip_serializing_if = "Option::is_none")]
        prefix: Option<String>,
    },
}

/// The algorithms of a token, as RFC 7518 calls them. `none`, which signs nothing, is not one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "UPPERCASE")]
pub enum JwtAlgorithm {
    Hs256,
    Hs384,
    Hs512,
    Rs256,
    Rs384,
    Rs512,
    Ps256,
    Ps384,
    Ps512,
    Es256,
    Es384,
    Es512,
}

impl JwtAlgorithm {
    pub fn name(self) -> &'static str {
        match self {
            Self::Hs256 => "HS256",
            Self::Hs384 => "HS384",
            Self::Hs512 => "HS512",
            Self::Rs256 => "RS256",
            Self::Rs384 => "RS384",
            Self::Rs512 => "RS512",
            Self::Ps256 => "PS256",
            Self::Ps384 => "PS384",
            Self::Ps512 => "PS512",
            Self::Es256 => "ES256",
            Self::Es384 => "ES384",
            Self::Es512 => "ES512",
        }
    }
}

/// What the header or the parameter of a token is called.
fn name_of_token(place: Option<ApiKeyPlace>, name: Option<&String>) -> &str {
    match (name, place) {
        (Some(name), _) => name.trim(),
        (None, None | Some(ApiKeyPlace::Header)) => "Authorization",
        // As RFC 6750 calls it.
        (None, Some(ApiKeyPlace::Query)) => "access_token",
    }
}

/// What a signature for AWS is sent with, besides `Authorization` and the session's token.
const WITH_THE_SIGNATURE: [&str; 2] = ["x-amz-date", "x-amz-content-sha256"];

impl Auth {
    /// The header that it is sent in; `None` when it is in none.
    pub fn header(&self) -> Option<&str> {
        match self {
            Self::Basic { .. } | Self::Bearer { .. } | Self::Aws { .. } => Some("Authorization"),
            Self::ApiKey {
                name,
                place: ApiKeyPlace::Header,
                ..
            } => Some(name.trim()),
            Self::Jwt { place, name, .. } => match place {
                None | Some(ApiKeyPlace::Header) => Some(name_of_token(*place, name.as_ref())),
                Some(ApiKeyPlace::Query) => None,
            },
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
            Self::Basic { .. } | Self::Bearer { .. } | Self::Aws { .. } => self.header(),
            Self::ApiKey { name, .. } => Some(name),
            Self::Jwt { place, name, .. } => Some(name_of_token(*place, name.as_ref())),
        }
    }

    /// Whether `header` says who sends the request too: only one of the two can.
    pub fn is_said_by(&self, header: &str) -> bool {
        let own = self.header();
        let is = |name: &str| name.eq_ignore_ascii_case(header);
        let goes_with_it = match self {
            Self::None
            | Self::Basic { .. }
            | Self::Bearer { .. }
            | Self::ApiKey { .. }
            | Self::Jwt { .. } => false,
            Self::Aws { session_token, .. } => {
                WITH_THE_SIGNATURE.into_iter().any(is)
                    || (session_token.is_some() && is("x-amz-security-token"))
            }
        };
        *self != Self::None && (is("authorization") || own.is_some_and(is) || goes_with_it)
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
