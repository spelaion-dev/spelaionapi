//! A request as it is typed in a tab, with no file and no environment behind it.

use super::outgoing::{Outgoing, OutgoingProblem};
use crate::collections::{Unreplaced, unreplaced};

/// What a tab has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub method: String,
    pub address: String,
    /// Empty: it has no body.
    pub json: String,
}

/// Why a draft cannot be sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DraftProblem {
    #[error(transparent)]
    Outgoing(#[from] OutgoingProblem),
    /// `{{name}}` is never sent as text, and here nothing gives it a value.
    #[error("the variable `{name}` has no value")]
    Variable { name: String },
    #[error("a `{{{{` starts no variable")]
    Mistyped,
}

impl Draft {
    pub fn outgoing(&self) -> Result<Outgoing, DraftProblem> {
        for value in [&self.address, &self.json] {
            match unreplaced(value) {
                None => {}
                Some(Unreplaced::Variable(name)) => return Err(DraftProblem::Variable { name }),
                Some(Unreplaced::Mistyped) => return Err(DraftProblem::Mistyped),
            }
        }
        let mut headers = Vec::new();
        if !self.json.is_empty() {
            headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        // With LF line ends, whatever the editor or the clipboard have (ADR-002).
        let body = self.json.replace("\r\n", "\n");
        Ok(Outgoing::new(&self.method, &self.address, &headers, body)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(address: &str, json: &str) -> Draft {
        Draft {
            method: "POST".into(),
            address: address.into(),
            json: json.into(),
        }
    }

    #[test]
    fn a_body_is_json_and_none_is_none() {
        let sent = draft("http://a", "{\r\n}").outgoing().unwrap();
        assert_eq!(sent.headers["content-type"], "application/json");
        assert_eq!(sent.body, "{\n}");
        let sent = draft("http://a", "").outgoing().unwrap();
        assert!(!sent.headers.contains_key("content-type"));
    }

    #[test]
    fn a_variable_is_never_sent_as_text() {
        let variable = |name: &str| {
            Err(DraftProblem::Variable {
                name: name.to_owned(),
            })
        };
        for (address, json, expected) in [
            ("https://{{host}}/a", "", variable("host")),
            ("https://a/{{id}}?k={{key}}", "", variable("id")),
            ("https://a", "{\"token\": \"{{token}}\"}", variable("token")),
            ("https://a/{{ id }}", "", Err(DraftProblem::Mistyped)),
            (
                "localhost:3000",
                "",
                Err(DraftProblem::Outgoing(OutgoingProblem::NotAddress)),
            ),
        ] {
            assert_eq!(draft(address, json).outgoing().map(|_| ()), expected);
        }
    }
}
