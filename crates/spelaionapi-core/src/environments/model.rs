//! What an environment's file can say (ADR-002). This type writes the file and its JSON Schema;
//! `reading` reads it, so that every error has its line.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The `schema_version` of an environment: what this version writes, and the newest it reads.
pub const ENVIRONMENT_SCHEMA_VERSION: u32 = 1;

/// Where requests go, and what their variables are worth there:
/// `.spelaion/environments/<name>.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Environment {
    /// Format version of this file.
    #[schemars(extend("const" = ENVIRONMENT_SCHEMA_VERSION))]
    pub schema_version: u32,
    /// The name people see. By default, the file's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// An environment type, by its id: its badge, and what asks before a send. `dev`, `test`,
    /// `prod`, or one of `connection-types.toml`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
    /// The network profile to go through. Without one, a direct connection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunnel: Option<String>,
    /// Where its secrets may go: `host`, `host:port` or `*.domain`, at any depth and without the
    /// domain itself. With no port, any port. Without this field there is no limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hosts: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tls: Option<Tls>,
    /// What each `{{name}}` of a request is worth.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variables: BTreeMap<String, Value>,
}

impl Environment {
    /// Whether what is sent in it goes to servers that are not verified.
    pub fn is_unverified(&self) -> bool {
        self.tls.as_ref().is_some_and(Tls::is_unverified)
    }
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            schema_version: ENVIRONMENT_SCHEMA_VERSION,
            name: None,
            description: None,
            env: None,
            tunnel: None,
            hosts: None,
            tls: None,
            variables: BTreeMap::new(),
        }
    }
}

/// How its servers are verified, and who this side is for them. A file is named by its whole path
/// or from the environment's, and has PEM.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    /// The files of the authorities that are trusted besides the system's. A team's are beside
    /// the environment's file, or below.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authorities: Vec<String>,
    /// The file of the client certificate, for a server that asks for one: only to one of
    /// `hosts`, if there are. `${user.<name>}` and `${env:<NAME>}` are replaced in it; in a
    /// team's file it is one of them, since each person has their own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_certificate: Option<String>,
    /// The file of its private key, without a password. It can be the same one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_key: Option<String>,
    /// `false`: anybody can be the server. Only in the person's own file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verify: Option<bool>,
}

impl Tls {
    pub fn is_unverified(&self) -> bool {
        self.verify == Some(false)
    }
}

/// What a variable is worth: a text, or where its secret is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Value {
    /// `${user.<name>}` and `${env:<NAME>}` are replaced in it, and `$$` is a `$`.
    Text(String),
    Secret(SecretAt),
    KeyFile(KeyFile),
}

/// Where a secret is, never the secret itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SecretAt {
    /// `keychain`, `keychain:<name>`, `prompt` or `env:<VAR>`; in the person's own file,
    /// `op://…` and `cmd:<command>` too.
    pub secret: String,
}

/// The file of a private key, whose text is a secret as the others. It goes only in the `key` of
/// an `[auth]`: a key signs, and is never sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyFile {
    /// Its whole path, or from the environment's file. `${user.<name>}` and `${env:<NAME>}` are
    /// replaced in it; in a team's file it is one of them, since each person has their own.
    pub secret_file: String,
}
