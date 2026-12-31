//! A collection made from an OpenAPI 3.0, 3.1 (API-32) or 3.2 (API-168): a folder for each tag or for each part
//! of the paths, a request for each operation, with an example of its body, and an environment
//! for each server. As in what is brought from Postman (`postman`), it is shown before anything
//! is written, with all that has no place here.
//!
//! The document is somebody else's. What it describes has a limit, however short it is; nothing
//! that it names is read without a yes; and a secret that it has is not kept, not even in the
//! keychain: it is only an example, and what the person has to say is a variable with no value.
//!
//! - `node`: what a JSON or a YAML says, in its order.
//! - `looks`: how much of it is looked at.
//! - `documents`: the places that a reference leads to, and the files that can be read.
//! - `samples`: an example of what a schema describes.
//! - `reader`: what is known while it is read: its limit, its secrets and what is left out.
//! - `security`: who sends each request.
//! - `servers`: an environment for each server.
//! - `parameters` and `bodies`: what a request sends.
//! - `tags`: the folder of each tag.
//! - `operations`: the requests, and their folders.

mod bodies;
mod documents;
mod looks;
mod node;
mod operations;
mod parameters;
mod reader;
mod samples;
mod security;
mod servers;
mod tags;
#[cfg(test)]
mod tests;

use std::path::Path;

use serde_json::Value;

pub(crate) use documents::parsed;

use crate::postman::{Import, NotPostman};
use documents::Documents;
use node::Node;
use reader::Reader;

/// How the person wants what is described.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    pub folders: FoldersBy,
    pub names: NamedBy,
    /// The other files of the document that can be read, as `Described` says them.
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FoldersBy {
    /// The first one of each operation.
    #[default]
    Tag,
    Path,
}

/// What a request is called. With none of it, by its method and its path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NamedBy {
    #[default]
    Summary,
    OperationId,
    Address,
}

/// What there is to ask of the documents that were read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Described {
    /// The other files that they name, in their folders, and that were not read.
    pub files: Vec<String>,
}

/// Whether `says` is an OpenAPI, of any version.
pub(crate) fn is_one(says: &Value) -> bool {
    ["openapi", "swagger"]
        .iter()
        .any(|field| matches!(says.get(field), Some(Value::String(_) | Value::Number(_))))
}

/// Reads the OpenAPI `says`, of the file `path`. Nothing is written.
pub(crate) fn read(
    says: Node,
    path: Option<&Path>,
    choices: &Choices,
) -> Result<(Import, Described), NotPostman> {
    let version = says.get("openapi").map(Node::plain);
    let version = version.ok_or(NotPostman::Swagger)?;
    let is = |known: &str| version == known || version.starts_with(&format!("{known}."));
    if !["3.0", "3.1", "3.2"].into_iter().any(is) {
        let version = version.chars().take(20).collect();
        return Err(NotPostman::OpenapiVersion { version });
    }
    let mut documents = Documents::new(says, path, &choices.files);
    let described = Described {
        files: std::mem::take(&mut documents.can_ask),
    };
    Ok((import_of(&documents, choices)?, described))
}

fn import_of(documents: &Documents, choices: &Choices) -> Result<Import, NotPostman> {
    let import = Reader::new(documents, choices).import();
    // Then what was read is not all that it says, nor all that it says that is a secret.
    if documents.looks.is_over() {
        return Err(NotPostman::SaysTooMuch);
    }
    import.map_err(|reader::TooMuch| NotPostman::SaysTooMuch)
}
