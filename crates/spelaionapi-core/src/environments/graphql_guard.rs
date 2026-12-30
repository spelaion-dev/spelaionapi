//! The GraphQL mutations of what is about to be sent, with nothing left to replace: a variable, a
//! file or the name of a request cannot hide one. Kept apart so that a change here needs a person
//! (`.github/CODEOWNERS`).

use std::collections::BTreeSet;
use std::fmt;

use serde::Deserialize;
use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use url::form_urlencoded;

use crate::graphql::{may_have_mutation, operations};
use crate::send::{BodyShown, Outgoing};

/// The documents that `outgoing` asks a server to run and that have a mutation, or may have one:
/// in its address, in a form or in a JSON, whatever its method is.
pub(super) fn mutations(outgoing: &Outgoing) -> BTreeSet<String> {
    // What a file has is not here: a GraphQL document that was in one is.
    let mut body = String::new();
    for piece in outgoing.body().shown() {
        match piece {
            BodyShown::Text(text) => body.push_str(&text),
            BodyShown::File { .. } => {}
        }
    }
    let kinds = outgoing
        .sent_headers()
        .filter(|(name, _)| name == "content-type");
    let kind: String = kinds
        .map(|(_, value)| value.to_ascii_lowercase() + " ")
        .collect();

    let address = outgoing.address();
    let query = address.split_once('?').map_or("", |(_, query)| query);
    let mut documents = documents_in(query);
    if kind.contains("application/x-www-form-urlencoded") {
        documents.extend(documents_in(&body));
    }
    let asked = serde_json::from_str::<Asked>(body.trim_start_matches('\u{feff}'));
    let is_read = asked.is_ok() && !has_other_letters(&kind);
    documents.extend(asked.map(|asked| asked.0).unwrap_or_default());
    if kind.contains("graphql") {
        documents.push(body.clone());
    }
    documents.retain(|document| may_have_mutation(document));
    if !is_read && may_hide_mutation(&body, &kind) {
        documents.push(body);
    }
    documents.into_iter().collect()
}

/// The documents of the parameters `list`: what is after the `?` of an address, or a form.
fn documents_in(list: &str) -> Vec<String> {
    let read = |list: &str| {
        let all = form_urlencoded::parse(list.as_bytes()).into_owned();
        let documents = all.filter(|(name, _)| name.trim().eq_ignore_ascii_case("query"));
        documents.map(|(_, value)| value).collect::<Vec<_>>()
    };
    let mut documents = read(list);
    // For some servers, a parameter ends there too.
    if list.contains(';') {
        documents.extend(read(&list.replace(';', "&")));
    }
    documents
}

/// Whether `body`, which is of `kind` and is not read here as a JSON, could ask for a mutation:
/// it is in parts, whatever they are called, or it is almost a JSON. There are servers that read
/// what this does not, such as a comma before the end.
fn may_hide_mutation(body: &str, kind: &str) -> bool {
    let start = body.trim_start_matches(|c: char| c == '\u{feff}' || c.is_whitespace());
    let has_documents = start.starts_with(['{', '[', '/']) || kind.contains("multipart/");
    // A letter can be written as its number.
    let may_say = body.contains("mutation") || body.contains("\\u");
    (has_documents && may_say) || (has_other_letters(kind) && !start.is_empty())
}

/// Whether a server is told to read the letters of a body in another way than they are written:
/// what it says then is not known.
fn has_other_letters(kind: &str) -> bool {
    /// In all of them, what a document is written with is the same.
    const KNOWN: [&str; 7] = [
        "utf-8",
        "utf8",
        "us-ascii",
        "ascii",
        "iso-8859-1",
        "latin1",
        "windows-1252",
    ];
    kind.split("charset").skip(1).any(|says| {
        let says = says.trim_start_matches([' ', '\t', '=', '"', '\'']);
        let end = says.find([' ', '\t', ';', ',', '"', '\'']);
        !KNOWN.contains(&&says[..end.unwrap_or(says.len())])
    })
}

/// Whether one of `documents` has a mutation for sure.
pub(super) fn has_mutation(documents: &BTreeSet<String>) -> bool {
    let has_one = |document: &String| operations(document).is_some_and(|all| all.has_mutation);
    documents.iter().any(has_one)
}

/// Every `query` of a JSON or of a list of them. Of a name that is there twice, both: which one a
/// server takes is not known.
struct Asked(Vec<String>);

impl<'de> Deserialize<'de> for Asked {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(Queries)
    }
}

struct Queries;

impl<'de> Visitor<'de> for Queries {
    type Value = Asked;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an object, or a list of them")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Asked, A::Error> {
        let mut found = Vec::new();
        while let Some(name) = map.next_key::<String>()? {
            if name.eq_ignore_ascii_case("query") {
                let value: serde_json::Value = map.next_value()?;
                found.extend(value.as_str().map(str::to_owned));
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(Asked(found))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut all: A) -> Result<Asked, A::Error> {
        let mut found = Vec::new();
        while let Some(Asked(one)) = all.next_element()? {
            found.extend(one);
        }
        Ok(Asked(found))
    }

    fn visit_bool<E>(self, _: bool) -> Result<Asked, E> {
        Ok(Asked(Vec::new()))
    }

    fn visit_i64<E>(self, _: i64) -> Result<Asked, E> {
        Ok(Asked(Vec::new()))
    }

    fn visit_u64<E>(self, _: u64) -> Result<Asked, E> {
        Ok(Asked(Vec::new()))
    }

    fn visit_f64<E>(self, _: f64) -> Result<Asked, E> {
        Ok(Asked(Vec::new()))
    }

    fn visit_str<E>(self, _: &str) -> Result<Asked, E> {
        Ok(Asked(Vec::new()))
    }

    fn visit_unit<E>(self) -> Result<Asked, E> {
        Ok(Asked(Vec::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(method: &str, address: &str, kind: &str, body: &str) -> Outgoing {
        let headers = [("Content-Type".to_owned(), kind.to_owned())];
        Outgoing::new(method, address, &headers, body.to_owned()).unwrap()
    }

    #[test]
    fn a_mutation_is_found_wherever_a_server_looks_for_a_document() {
        const FORM: &str = "application/x-www-form-urlencoded";
        for (address, kind, body) in [
            ("http://a/?query=mutation%20%7B%20a%20%7D", "", ""),
            ("http://a/?query=mutation+{a}", "", ""),
            ("http://a/?query=%6Dutation{a}", "", ""),
            ("http://a/?%71uery=mutation{a}", "", ""),
            ("http://a/?query={a}&query=mutation{a}", "", ""),
            ("http://a/?query=mutation{a}&query={a}", "", ""),
            ("http://a/?Query=mutation{a}", "", ""),
            ("http://a/?a=1;query=mutation{a}", "", ""),
            (
                "http://a/?query=query A{a} mutation B{b}&operationName=A",
                "",
                "",
            ),
            ("http://a/", FORM, "query=mutation%7Ba%7D"),
            (
                "http://a/",
                "application/json",
                r#"{"query": "mutation { a }"}"#,
            ),
            ("http://a/", "text/plain", r#"{"query": "mutation { a }"}"#),
            (
                "http://a/",
                "application/json",
                r#"{"query": "\u006dutation { a }"}"#,
            ),
            (
                "http://a/",
                "application/json",
                r#"{"qu\u0065ry": "mutation { a }"}"#,
            ),
            (
                "http://a/",
                "application/json",
                r#"{"query": "{a}", "query": "mutation { a }"}"#,
            ),
            (
                "http://a/",
                "application/json",
                r#"{"query": "mutation { a }", "query": "{a}"}"#,
            ),
            (
                "http://a/",
                "application/json",
                r#"[{"query": "{a}"}, {"query": "mutation { a }"}]"#,
            ),
            (
                "http://a/",
                "application/json",
                "\u{feff}{\"query\": \"mutation { a }\"}",
            ),
            ("http://a/", "application/graphql", "mutation { a }"),
            (
                "http://a/",
                "Application/GraphQL; charset=utf-8",
                "mutation { a }",
            ),
        ] {
            for method in ["GET", "POST"] {
                let found = mutations(&sent(method, address, kind, body));
                assert_eq!(found.len(), 1, "{method} {address} {body}");
                assert!(has_mutation(&found), "{method} {address} {body}");
            }
        }
    }

    /// Whatever line of a part it is in, and in the one that says the files of a document.
    #[test]
    fn a_mutation_is_found_in_a_body_in_parts() {
        let long = format!("{}mutation {{ a }}", " ".repeat(100));
        for (name, value, is_one) in [
            ("query", "mutation { a }", true),
            ("query", "# x\nmutation { a }", true),
            (
                "query",
                "mutation Del(\n $id: ID!\n) {\n a(id: $id) }",
                true,
            ),
            ("query", &long, true),
            (
                "operations",
                r#"{"query": "mutation { a }", "variables": {}}"#,
                true,
            ),
            ("operations", r#"{"query": "\u006dutation { a }"}"#, true),
            ("query", "{ a }", false),
            ("operations", r#"{"query": "{ a }"}"#, false),
        ] {
            let body = format!(
                "--x\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n--x--\r\n"
            );
            let kind = "Multipart/form-data; boundary=x";
            let found = mutations(&sent("GET", "http://a/", kind, &body));
            assert_eq!(!found.is_empty(), is_one, "{name} {value}");
        }
    }

    /// Not every server reads a JSON as strictly as this does.
    #[test]
    fn a_json_that_is_not_read_may_hide_a_mutation() {
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        for body in [
            r#"{"query": "mutation { a }",}"#,
            r#"{"query": "mutation { a }"} {}"#,
            "{'query': 'mutation { a }'}",
            "{query: \"mutation { a }\"}",
            "// a comment\n{\"query\": \"mutation { a }\"}",
            r#"{"query": "\u006dutation { a }",}"#,
            r#"{"\ud800": 1, "query": "mutation { a }"}"#,
            &format!(r#"{{"query": {deep}, "query": "mutation {{ a }}"}}"#),
            "\n [{\"query\": \"mutation { a }\"},]",
        ] {
            for kind in ["application/json", "application/graphql+json", ""] {
                let found = mutations(&sent("GET", "http://a/", kind, body));
                assert_eq!(found.len(), 1, "{kind} {body}");
            }
        }
        // In other letters, this is not what it says.
        for (kind, is_known) in [
            ("application/json; charset=utf-7", false),
            ("application/json; charset=\"UTF-16LE\"", false),
            ("application/json;charset=utf-8;charset=utf-7", false),
            ("application/json; charset = utf-7", false),
            ("application/json; charset=utf-8", true),
            ("application/json;charset=\"UTF-8\"; a=b", true),
        ] {
            let body = r#"{"query": "+AG0-utation { a }"}"#;
            let found = mutations(&sent("GET", "http://a/", kind, body));
            assert_eq!(found.is_empty(), is_known, "{kind}");
            assert!(
                mutations(&sent("GET", "http://a/", kind, "")).is_empty(),
                "{kind}"
            );
        }
        for body in [
            "",
            "{",
            "{'query': '{ a }'}",
            "a mutation { a }",
            "<mutation/>",
        ] {
            let found = mutations(&sent("GET", "http://a/", "application/json", body));
            assert_eq!(found.len(), 0, "{body}");
        }
    }

    #[test]
    fn what_is_no_mutation_is_not_told_as_one() {
        for (address, kind, body) in [
            ("http://a/mutation{a}", "", ""),
            ("http://a/?query=mutation testing&page=2", "", ""),
            ("http://a/?query={mutation}", "", ""),
            ("http://a/?q=mutation{a}", "", ""),
            (
                "http://a/",
                "application/json",
                r#"{"variables": {"query": "mutation { a }"}}"#,
            ),
            (
                "http://a/",
                "application/json",
                r#"{"query": {"match": "mutation { a }"}}"#,
            ),
            (
                "http://a/",
                "application/json",
                r#"["mutation { a }", 1, null, true, 1.5]"#,
            ),
            ("http://a/", "text/plain", "mutation { a }"),
        ] {
            let found = mutations(&sent("GET", address, kind, body));
            assert_eq!(found.len(), 0, "{address} {body}");
        }
    }
}
