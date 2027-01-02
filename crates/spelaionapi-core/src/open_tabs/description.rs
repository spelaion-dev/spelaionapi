//! The documentation that is written in a tab, as it is kept: without what may be secret, as the
//! rest of it.

use serde::{Deserialize, Serialize};

use crate::collections::Request;
use crate::secrets::Hiding;

#[derive(Serialize, Deserialize)]
pub(super) struct KeptDescription {
    /// Empty for none.
    says: String,
    /// What is hidden in it, by its names, when the file says the same.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    in_file: Vec<String>,
}

/// `request` with nothing in its documentation that may be secret.
pub(super) fn with_description_hidden(request: &Request) -> Request {
    let hide = |text: &String| Hiding::new("").whole_body(text);
    Request {
        description: request.description.as_ref().map(hide),
        ..request.clone()
    }
}

impl KeptDescription {
    /// What is kept of `says`. What it loses, which `file` does not have either, goes to `lost`.
    pub fn of(says: Option<&str>, file: Option<&Request>, lost: &mut Vec<String>) -> Self {
        let says = says.unwrap_or_default();
        let mut hiding = Hiding::new("");
        let hidden = hiding.whole_body(says);
        let mut in_file = hiding.hidden;
        if file.and_then(|file| file.description.as_deref()) != Some(says) {
            for name in in_file.drain(..) {
                if !lost.contains(&name) {
                    lost.push(name);
                }
            }
        }
        Self {
            says: hidden,
            in_file,
        }
    }

    /// What the tab had. `file` is the one that it was kept with: with another one, what was in it
    /// goes to `missing`.
    pub fn read(self, file: Option<&Request>, missing: &mut Vec<String>) -> Option<String> {
        if !self.in_file.is_empty() {
            if let Some(file) = file {
                return file.description.clone();
            }
            for name in self.in_file {
                if !missing.contains(&name) {
                    missing.push(name);
                }
            }
        }
        Some(self.says).filter(|says| !says.is_empty())
    }
}
