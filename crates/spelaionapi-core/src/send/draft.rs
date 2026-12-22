//! A request as it is typed in a tab, with no file and no environment behind it.

use std::collections::BTreeMap;
use std::fmt;

use super::outgoing::{Outgoing, OutgoingProblem};
use crate::collections::{PathProblem, Row, Unreplaced, fill_path, unreplaced};

/// What a tab has. It may hold a secret that the person typed: `Debug` shows only its method.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub method: String,
    /// As typed, its query with it: what the address says is what is sent.
    pub address: String,
    /// The value of each `{name}` in the address's path. One that is not there is not used.
    pub path: BTreeMap<String, String>,
    /// In order. A row that is turned off is not sent, and neither is one with nothing written.
    pub headers: Vec<Row>,
    pub body: Option<DraftBody>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct DraftBody {
    pub kind: TextKind,
    /// Empty: there is no body.
    pub text: String,
}

/// What a body written in a tab is. It gives the `Content-Type`, unless a header does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Json,
    Xml,
    Text,
}

impl TextKind {
    fn content_type(self) -> &'static str {
        match self {
            Self::Json => "application/json",
            Self::Xml => "application/xml",
            Self::Text => "text/plain; charset=utf-8",
        }
    }
}

impl fmt::Debug for Draft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Draft")
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

/// Why a draft cannot be sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DraftProblem {
    #[error(transparent)]
    Outgoing(#[from] OutgoingProblem),
    #[error(transparent)]
    Path(#[from] PathProblem),
    /// `{{name}}` is never sent as text, and here nothing gives it a value.
    #[error("the variable `{name}` has no value")]
    Variable { name: String },
    #[error("a `{{{{` starts no variable")]
    Mistyped,
}

impl Draft {
    pub fn outgoing(&self) -> Result<Outgoing, DraftProblem> {
        let headers: Vec<(String, String)> = self
            .headers
            .iter()
            .filter(|row| row.enabled)
            .map(|row| {
                let value = row.value.clone().unwrap_or_default();
                (row.name.trim().to_owned(), value)
            })
            .filter(|(name, value)| !name.is_empty() || !value.is_empty())
            .collect();
        let body = self.body.as_ref().filter(|body| !body.text.is_empty());

        let texts = [&self.address]
            .into_iter()
            .chain(self.path.values())
            .chain(headers.iter().map(|(_, value)| value))
            .chain(body.map(|body| &body.text));
        for text in texts {
            match unreplaced(text) {
                None => {}
                Some(Unreplaced::Variable(name)) => return Err(DraftProblem::Variable { name }),
                Some(Unreplaced::Mistyped) => return Err(DraftProblem::Mistyped),
            }
        }

        // A brace after the path is a character as any other.
        let address = self.address.trim();
        let (path, query) = address.split_at(address.find(['?', '#']).unwrap_or(address.len()));
        let address = fill_path(path, &self.path)? + &as_it_reads(query);

        let has_type = |(name, _): &(String, String)| name.eq_ignore_ascii_case("content-type");
        let own_type = body
            .filter(|_| !headers.iter().any(has_type))
            .map(|body| ("Content-Type".to_owned(), body.kind.content_type().into()));
        let headers: Vec<_> = own_type.into_iter().chain(headers).collect();
        // With LF line ends, whatever the editor or the clipboard have (ADR-002).
        let body = body.map_or_else(String::new, |body| body.text.replace("\r\n", "\n"));
        Ok(Outgoing::new(&self.method, &address, &headers, body)?)
    }
}

/// `query` with what would not arrive as it reads encoded: a `%` that encodes nothing, which a
/// server may refuse, and the characters that whoever reads an address takes out of it.
fn as_it_reads(query: &str) -> String {
    let encodes = |after: &str| {
        let digits = after.as_bytes().get(..2);
        digits.is_some_and(|two| two.iter().all(u8::is_ascii_hexdigit))
    };
    let mut whole = String::with_capacity(query.len());
    for (at, letter) in query.char_indices() {
        match letter {
            '%' if !encodes(&query[at + 1..]) => whole.push_str("%25"),
            '\t' => whole.push_str("%09"),
            '\n' => whole.push_str("%0A"),
            '\r' => whole.push_str("%0D"),
            letter => whole.push(letter),
        }
    }
    whole
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(address: &str) -> Draft {
        Draft {
            method: "POST".into(),
            address: address.into(),
            ..Draft::default()
        }
    }

    fn with_body(kind: TextKind, text: &str) -> Draft {
        let text = text.to_owned();
        Draft {
            body: Some(DraftBody { kind, text }),
            ..draft("http://a")
        }
    }

    fn off(name: &str, value: &str) -> Row {
        Row {
            enabled: false,
            ..Row::new(name, value)
        }
    }

    fn refused(draft: &Draft) -> DraftProblem {
        draft.outgoing().map(|_| ()).unwrap_err()
    }

    #[test]
    fn a_body_says_what_it_is_unless_a_header_does() {
        for (kind, said) in [
            (TextKind::Json, "application/json"),
            (TextKind::Xml, "application/xml"),
            (TextKind::Text, "text/plain; charset=utf-8"),
        ] {
            let sent = with_body(kind, "a\r\nb").outgoing().unwrap();
            assert_eq!(sent.headers["content-type"], said);
            assert_eq!(sent.body, "a\nb");
            // Nothing written is no body, of any type.
            let sent = with_body(kind, "").outgoing().unwrap();
            assert!(!sent.headers.contains_key("content-type"));
        }
        let mut own = with_body(TextKind::Json, "{}");
        own.headers = vec![Row::new("content-TYPE", "application/vnd.a+json")];
        let sent = own.outgoing().unwrap();
        let types = sent.headers.get_all("content-type");
        assert_eq!(
            types.iter().collect::<Vec<_>>(),
            ["application/vnd.a+json"],
            "one, and the person's"
        );
        own.headers = vec![off("Content-Type", "text/csv")];
        let sent = own.outgoing().unwrap();
        assert_eq!(sent.headers["content-type"], "application/json");
    }

    #[test]
    fn a_row_that_is_turned_off_is_not_sent_nor_read() {
        let mut draft = draft("http://a");
        draft.headers = vec![
            Row::new("X-A", "1"),
            off("X-A", "2"),
            Row::new(" X-A ", "3"),
            Row::new("", ""),
            off("not a name", "{{token}}"),
        ];
        let sent = draft.outgoing().unwrap();
        let values = sent.headers.get_all("x-a");
        assert_eq!(values.iter().collect::<Vec<_>>(), ["1", "3"]);

        draft.headers.push(Row::new("", "a value for nobody"));
        let name = String::new();
        let problem = OutgoingProblem::NotHeaderName { name };
        assert_eq!(refused(&draft), DraftProblem::Outgoing(problem));
    }

    #[test]
    fn a_variable_is_never_sent_as_text() {
        let variable = |name: &str| DraftProblem::Variable { name: name.into() };
        for (address, expected) in [
            ("https://{{host}}/a", variable("host")),
            ("https://a/{{id}}?k={{key}}", variable("id")),
            ("https://a/{id}?k={{key}}", variable("key")),
            ("https://a/{{ id }}", DraftProblem::Mistyped),
            (
                "localhost:3000",
                DraftProblem::Outgoing(OutgoingProblem::NotAddress),
            ),
        ] {
            assert_eq!(refused(&draft(address)), expected);
        }
        let body = with_body(TextKind::Text, "{\"token\": \"{{token}}\"}");
        assert_eq!(refused(&body), variable("token"));
        let mut header = draft("https://a");
        header.headers = vec![Row::new("Authorization", "Bearer {{token}}")];
        assert_eq!(refused(&header), variable("token"));
        let mut path = draft("https://a/{id}");
        path.path = BTreeMap::from([("id".into(), "{{id}}".into())]);
        assert_eq!(refused(&path), variable("id"));
    }

    #[test]
    fn what_a_draft_holds_is_not_shown_to_debug() {
        let mut draft = draft("http://a/hunter2");
        draft.headers = vec![Row::new("Authorization", "hunter2")];
        assert!(!format!("{draft:?}").contains("hunter2"));
    }

    /// The page reads the same file, and shows these rows for these addresses
    /// (`apps/desktop/scripts/address.test.mjs`).
    #[test]
    fn what_is_sent_is_what_the_rows_of_the_address_say() {
        #[derive(serde::Deserialize)]
        struct Case {
            typed: String,
            query: Vec<(String, Option<String>)>,
            #[serde(default)]
            path: BTreeMap<String, String>,
            /// The address as the page writes it when every row is written again.
            written: String,
            /// The path and the query, as they go.
            sent: String,
        }
        let cases = include_str!("../../tests/fixtures/addresses.json");
        let cases: Vec<Case> = serde_json::from_str(cases).unwrap();
        assert!(cases.len() > 15);
        for case in cases {
            for (address, exact) in [(&case.typed, true), (&case.written, false)] {
                let mut draft = draft(address);
                draft.path = case.path.clone();
                let sent = draft.outgoing().unwrap().target;
                if exact {
                    assert_eq!(sent, case.sent.as_str(), "{address}");
                }
                // Read as servers do, which take `name` for `name=`.
                let query = sent.query().unwrap_or_default();
                let read: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
                    .into_owned()
                    .collect();
                let rows: Vec<(String, String)> = case
                    .query
                    .iter()
                    .map(|(name, value)| (name.clone(), value.clone().unwrap_or_default()))
                    .collect();
                assert_eq!(read, rows, "{address}");
            }
        }
    }
}
