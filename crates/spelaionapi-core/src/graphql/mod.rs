//! GraphQL over HTTP: how what is asked is written to be sent.

mod document_guard;

/// With an argument in each line and no commas, where the secret one is not the last.
#[cfg(test)]
pub(crate) const LOGIN: &str = "mutation Login($email: String!, $password: String!) {\n  login(\n    password: $password\n    email: $email\n  ) { id }\n}";

pub(crate) use document_guard::{
    may_have_mutation, operations, starts_mutation, starts_mutation_in_parts,
};

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use crate::collections::{GraphQl, variables_in};

/// The largest document that is read of a file, in bytes: it is written in what is sent, and not
/// sent as it is read.
pub(crate) const LARGEST_DOCUMENT: u64 = 5 * 1024 * 1024;

/// The longest that goes in an address, which has room for no more than 64 KiB.
const LONGEST_IN_ADDRESS: usize = 60 * 1024;

/// In an address that is only seen, in the place of a document that is in a file.
pub(crate) const IN_A_FILE: &str = "zzdocumentinafilezz";

/// Why what a GraphQL server is asked cannot be sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GraphQlProblem {
    #[error("the variables of a GraphQL query are one JSON object, `{{ … }}`, and nothing else")]
    VariablesNotObject,
    #[error("the GraphQL document has several operations, and which one to run is not said")]
    NoOperation,
    #[error("the GraphQL document has no operation `{name}`")]
    NoSuchOperation { name: String },
    #[error("the file {file} is not text: a GraphQL document is")]
    NotText {
        /// As the request names it.
        file: String,
    },
    #[error("the file {file} is too large for a GraphQL document")]
    TooLarge { file: String },
    #[error("the GraphQL document is too long to go in an address: send it by POST")]
    TooLongForAddress,
    #[error("the GraphQL document is in the file {file}, and a copy cannot have what is in it")]
    CopiedFromFile { file: String },
}

/// Whether, by `method`, what is asked goes in the address: it goes with no body.
pub(crate) fn goes_in_address(method: &str) -> bool {
    matches!(method, "GET" | "HEAD")
}

/// Whether `text` can be the name of an operation.
pub(crate) fn is_name(text: &str) -> bool {
    let letters = |c: char| c.is_ascii_alphanumeric() || c == '_';
    !text.is_empty() && text.chars().all(letters) && !text.starts_with(|c: char| c.is_ascii_digit())
}

/// What is said to a server besides the document. What is blank is not said.
#[derive(Clone, Copy)]
pub(crate) struct Besides<'a> {
    variables: Option<&'a str>,
    operation: Option<&'a str>,
}

impl<'a> Besides<'a> {
    pub fn of(says: &'a GraphQl) -> Self {
        let written = |text: &'a Option<String>| {
            let text = text.as_deref().map(str::trim);
            text.filter(|text| !text.is_empty())
        };
        Self {
            variables: written(&says.query_variables),
            operation: written(&says.operation),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.variables.is_none() && self.operation.is_none()
    }

    /// Refuses the variables that are not one object. They go in what is sent as they are written,
    /// so that a number keeps all of its digits: what is after one could be another document.
    pub fn check(&self) -> Result<(), GraphQlProblem> {
        match self.variables {
            Some(text) if serde_json::from_str::<Map<String, Value>>(text).is_err() => {
                Err(GraphQlProblem::VariablesNotObject)
            }
            Some(_) | None => Ok(()),
        }
    }

    /// The same, of a request that is not sent: a word is in the place of each secret, or a
    /// variable that is not replaced. What that one is worth is not known, nor what is wrong then.
    pub fn check_unsent(&self) -> Result<(), GraphQlProblem> {
        static WORDS: LazyLock<Regex> =
            LazyLock::new(|| Regex::new("zz[0-9a-z]+?zz").expect("a regular expression"));
        let Some(text) = self.variables else {
            return Ok(());
        };
        if variables_in(text).0 > 0 || WORDS.is_match(text) {
            return Ok(());
        }
        self.check()
    }

    /// Refuses an operation that `document` does not have. Of one that is not read, the server
    /// says it.
    pub fn check_operation(&self, document: &str) -> Result<(), GraphQlProblem> {
        let Some(found) = operations(document) else {
            return Ok(());
        };
        match self.operation {
            None if found.names.len() > 1 => Err(GraphQlProblem::NoOperation),
            Some(name) if !found.names.iter().any(|one| one.as_deref() == Some(name)) => {
                let name = name.to_owned();
                Err(GraphQlProblem::NoSuchOperation { name })
            }
            Some(_) | None => Ok(()),
        }
    }

    /// The body that asks for `document`.
    pub fn as_json(&self, document: &str) -> String {
        format!("{{\"query\":{}{}", in_json(document), self.after_document())
    }

    /// What a body has once its document is written.
    pub fn after_document(&self) -> String {
        let mut after = String::new();
        if let Some(variables) = self.variables {
            after.push_str(&format!(",\"variables\":{variables}"));
        }
        if let Some(operation) = self.operation {
            after.push_str(&format!(",\"operationName\":{}", in_json(operation)));
        }
        after + "}"
    }

    /// The parameters of an address that asks for `document`, each value as `encode` writes it.
    pub fn in_address(
        &self,
        document: &str,
        encode: impl Fn(&str) -> String,
    ) -> Result<String, GraphQlProblem> {
        let all = [
            ("query", Some(document)),
            ("variables", self.variables),
            ("operationName", self.operation),
        ];
        let said = all.into_iter().filter_map(|(name, value)| {
            let value = encode(value?);
            Some(format!("{name}={value}"))
        });
        let parameters = said.collect::<Vec<_>>().join("&");
        if parameters.len() > LONGEST_IN_ADDRESS {
            return Err(GraphQlProblem::TooLongForAddress);
        }
        Ok(parameters)
    }
}

/// `text` as a string of a JSON, with its quotes.
fn in_json(text: &str) -> String {
    Value::from(text).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collections::GraphQlDocument;

    fn asked(variables: Option<&str>, operation: Option<&str>) -> GraphQl {
        GraphQl {
            document: GraphQlDocument::Query {
                query: "{ a }".into(),
            },
            query_variables: variables.map(str::to_owned),
            operation: operation.map(str::to_owned),
            variables: true,
        }
    }

    #[test]
    fn what_is_asked_is_the_json_that_servers_take() {
        for (variables, operation, sent) in [
            (None, None, r#"{"query":"a \"b\"\n"}"#),
            (Some("  \n"), Some(" "), r#"{"query":"a \"b\"\n"}"#),
            (
                Some(" { \"n\": 12345678901234567890.10 }\n"),
                Some("A"),
                r#"{"query":"a \"b\"\n","variables":{ "n": 12345678901234567890.10 },"operationName":"A"}"#,
            ),
        ] {
            let says = asked(variables, operation);
            let besides = Besides::of(&says);
            assert_eq!(besides.check(), Ok(()));
            assert_eq!(besides.as_json("a \"b\"\n"), sent);
        }
    }

    /// With what is after them in its place, they would say another document.
    #[test]
    fn the_variables_are_one_object_and_nothing_else() {
        for wrong in [
            "[]",
            "null",
            "1",
            "\"{}\"",
            "{",
            "{} {}",
            "{},\"query\":\"mutation { a }\"",
            "{}}",
            "{'a': 1}",
            "{\"a\": zz0variablezz}",
        ] {
            let says = asked(Some(wrong), None);
            let problem = Err(GraphQlProblem::VariablesNotObject);
            assert_eq!(Besides::of(&says).check(), problem, "{wrong}");
        }
        for (unsent, is_right) in [
            ("{\"a\": zz0variablezz, \"b\": \"zzhiddenzz\"}", true),
            ("{\"a\": {{a}}}", true),
            ("{\"a\": 1}", true),
            // It can be worth an object, or a piece of one.
            ("zz0variablezz", true),
            ("{ zz0variablezz }", true),
            ("[1]", false),
            ("{\"a\": 1", false),
        ] {
            let says = asked(Some(unsent), None);
            let checked = Besides::of(&says).check_unsent();
            assert_eq!(checked.is_ok(), is_right, "{unsent}");
        }
    }

    #[test]
    fn which_operation_runs_is_said_when_there_are_several() {
        let two = "query A { a } query B { b }";
        let no_such = |name: &str| {
            let name = name.to_owned();
            Err(GraphQlProblem::NoSuchOperation { name })
        };
        for (document, operation, checked) in [
            (two, Some("B"), Ok(())),
            (two, None, Err(GraphQlProblem::NoOperation)),
            (two, Some("C"), no_such("C")),
            ("{ a }", None, Ok(())),
            ("{ a }", Some("A"), no_such("A")),
            // The server says what is wrong with it.
            ("query A { a", Some("B"), Ok(())),
        ] {
            let says = asked(None, operation);
            assert_eq!(Besides::of(&says).check_operation(document), checked);
        }
    }

    #[test]
    fn in_an_address_each_value_is_encoded_and_has_an_end() {
        let says = asked(Some("{\"a\": \"&\"}"), Some("A"));
        let encode = crate::collections::encoded_in_path;
        let written = Besides::of(&says).in_address("{ a }", encode).unwrap();
        assert_eq!(
            written,
            "query=%7B%20a%20%7D&variables=%7B%22a%22%3A%20%22%26%22%7D&operationName=A"
        );
        let long = "a".repeat(LONGEST_IN_ADDRESS);
        let refused = Besides::of(&says).in_address(&long, encode);
        assert_eq!(refused, Err(GraphQlProblem::TooLongForAddress));
    }
}
