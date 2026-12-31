//! The GraphQL mutations of what is about to be sent, with nothing left to replace: a variable, a
//! file or the name of a request cannot hide one. Kept apart so that a change here needs a person
//! (`.github/CODEOWNERS`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;
use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use url::form_urlencoded;

use crate::graphql::{may_have_mutation, operations, starts_mutation, starts_mutation_in_parts};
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
    let is_known = !has_other_letters(&kind) && !body.contains('\0') && !is_encoded(outgoing);

    let address = outgoing.address();
    let query = address.split_once('?').map_or("", |(_, query)| query);
    let mut documents = documents_in(query);
    if kind.contains("application/x-www-form-urlencoded") {
        documents.extend(documents_in(&body));
    }
    // There can be several, one after another.
    let all = serde_json::Deserializer::from_str(body.trim_start_matches('\u{feff}'));
    let asked: Result<Vec<Asked>, _> = all.into_iter().collect();
    let is_read = asked.is_ok();
    documents.extend(asked.unwrap_or_default().into_iter().flat_map(|one| one.0));
    if kind.contains("graphql") {
        documents.push(body.clone());
    }
    documents.retain(|document| may_have_mutation(document));
    let may_hide_one = match is_known {
        true => !is_read && may_hide_mutation(&body, &kind),
        false => !body.trim().is_empty(),
    };
    if may_hide_one {
        documents.push(body);
    }
    documents.into_iter().collect()
}

/// Whether the body says that it is compressed, or written in another way: what it has is not
/// known.
fn is_encoded(outgoing: &Outgoing) -> bool {
    let mut headers = outgoing.sent_headers();
    headers.any(|(name, value)| {
        name == "content-encoding" && !value.trim().eq_ignore_ascii_case("identity")
    })
}

/// The documents of the parameters `list`: what is after the `?` of an address, or a form.
fn documents_in(list: &str) -> Vec<String> {
    // Not every server reads a name in the same way.
    let is_query = |name: &str| {
        let name = name.split('\0').next().unwrap_or_default().trim();
        name.trim_matches(['[', ']']).eq_ignore_ascii_case("query")
    };
    let read = |list: &str| {
        let all = form_urlencoded::parse(list.as_bytes()).into_owned();
        let mut documents = Vec::new();
        let mut called: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (name, value) in all.filter(|(name, _)| is_query(name)) {
            let same = called.entry(name.to_ascii_lowercase()).or_default();
            same.push(value.clone());
            documents.push(value);
        }
        // For some servers, those that are repeated are one: all of them, or the ones that are
        // called in the same way.
        if documents.len() > 1 {
            documents.push(documents.join(","));
            documents.extend(called.values().map(|same| same.join(",")));
        }
        documents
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
    let starts = if kind.contains("multipart/") {
        starts_mutation_in_parts
    } else if start.starts_with(['{', '[', '/']) {
        starts_mutation
    } else {
        return false;
    };
    starts(body) || starts(&unescaped(body))
}

/// `text` with what its strings say, for who reads them as JSON does or with less care.
fn unescaped(text: &str) -> String {
    let mut whole = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        whole.push_str(&rest[..at]);
        let mut letters = rest[at + 1..].chars();
        let sign = letters.next();
        rest = letters.as_str();
        match sign {
            Some(sign @ ('u' | 'x')) => {
                let len = if sign == 'u' { 4 } else { 2 };
                let number = rest.get(..len);
                match number.and_then(|number| u32::from_str_radix(number, 16).ok()) {
                    Some(number) => {
                        // Half of a letter is none of those of the word.
                        whole.push(char::from_u32(number).unwrap_or(char::REPLACEMENT_CHARACTER));
                        rest = &rest[len..];
                    }
                    None => whole.push(sign),
                }
            }
            Some('b' | 'f' | 'n' | 'r' | 't' | 'v' | '0') => whole.push(' '),
            // The string goes on in the next line.
            Some('\r') => rest = rest.strip_prefix('\n').unwrap_or(rest),
            Some('\n' | '\u{2028}' | '\u{2029}') | None => {}
            Some(letter) => whole.push(letter),
        }
    }
    whole + rest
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
            ("http://a/?query%00=mutation{a}", "", ""),
            ("http://a/?query%00a=mutation{a}", "", ""),
            ("http://a/?+query+%00=mutation{a}", "", ""),
            ("http://a/?[query]=mutation{a}", "", ""),
            ("http://a/?%5BQuery%5D%00=mutation{a}", "", ""),
            ("http://a/", FORM, "query%00=mutation%7Ba%7D"),
            ("http://a/", FORM, "%5Bquery%5D=mutation%7Ba%7D"),
            (
                "http://a/?query=query A{a} mutation B{b}&operationName=A",
                "",
                "",
            ),
            ("http://a/?query=mutation&query={a}", "", ""),
            ("http://a/?query=mutation&page=2&Query={a}", "", ""),
            ("http://a/?query=mutation M(&query=$a:Int){a}", "", ""),
            ("http://a/?query={a}&query=mutation&query={a}", "", ""),
            ("http://a/?query=mutation M;query={a}", "", ""),
            ("http://a/?query=mutation&[query]={a}", "", ""),
            ("http://a/?query=mutation M&[query]=\"&query={a}", "", ""),
            ("http://a/?query=mutation&[query]=\"&Query={a}", "", ""),
            ("http://a/", FORM, "query=mutation&query=%7Ba%7D"),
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
                r#"{"Query": "mutation { a }"}"#,
            ),
            (
                "http://a/",
                "application/json",
                r#"[{"query": "{a}"}, {"query": "mutation { a }"}]"#,
            ),
            (
                "http://a/",
                "application/json",
                "{\"query\": \"{a}\"}\n{\"query\": \"mutation { a }\"}\n",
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

    /// As in an address, some servers read as one the parts that are repeated.
    #[test]
    fn the_parts_of_a_body_are_looked_at_together_too() {
        const QUERY: &str = "name=\"query\"";
        for (parts, is_one) in [
            (&[(QUERY, "mutation"), (QUERY, "{ a }")][..], true),
            (&[(QUERY, "mutation M"), (QUERY, "{ a }")], true),
            (&[(QUERY, "mutation"), (QUERY, "M"), (QUERY, "{ a }")], true),
            (&[(QUERY, "mutation M("), (QUERY, "$a: Int) { a }")], true),
            (&[(QUERY, "mutation, \t\r\n "), (QUERY, "{ a }")], true),
            (
                &[(QUERY, "{ a }"), (QUERY, "mutation"), (QUERY, "{ a }")],
                true,
            ),
            (
                &[
                    (QUERY, "mutation"),
                    ("name=\"[query]\"", "\""),
                    ("name=Query", "{ a }"),
                ],
                true,
            ),
            (&[(QUERY, "query"), (QUERY, "{ a }")], false),
            (
                &[(QUERY, "query M("), (QUERY, "$a: Int) { mutation }")],
                false,
            ),
            (&[(QUERY, "{ a }"), (QUERY, "{ b }")], false),
            (&[(QUERY, "a mutation"), (QUERY, "page")], false),
            (&[(QUERY, "{ a }"), (QUERY, "mutation")], false),
        ] {
            for end in ["\r\n", "\n"] {
                let part = |(name, value): &(&str, &str)| {
                    format!("--x{end}Content-Disposition: form-data; {name}{end}{end}{value}{end}")
                };
                let body = parts.iter().map(part).collect::<String>() + "--x--" + end;
                let kind = "multipart/form-data; boundary=x";
                let found = mutations(&sent("GET", "http://a/", kind, &body));
                assert_eq!(!found.is_empty(), is_one, "{body}");
            }
        }
    }

    /// Not every server reads a JSON as strictly as this does.
    #[test]
    fn a_json_that_is_not_read_may_hide_a_mutation() {
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        for body in [
            r#"{"query": "mutation { a }",}"#,
            r#"{"query": "mutation { a }"} {},"#,
            r##"{"query": "# b\nmutation\n{ a }",}"##,
            r#"{"query": "mut\x61tion { a }",}"#,
            "{\"query\": \"mut\\\nation { a }\"}",
            "{\"query\": \"mut\\\r\nation { a }\"}",
            "{'query': 'mutation { a }'}",
            "{query: \"mutation { a }\"}",
            "// a comment\n{\"query\": \"mutation { a }\"}",
            r#"{"query": "\u006dutation { a }",}"#,
            r#"{"\ud800": 1, "query": "mutation { a }"}"#,
            &format!(r#"{{"query": {deep}, "query": "mutation {{ a }}"}}"#),
            "\n [{\"query\": \"mutation { a }\"},]",
            r#"{"query": "mutation A($b: Int) \u007b a \u007d",}"#,
            r#"{'query': 'mutation($b: Int) \x7b a \x7d'}"#,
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
            r"{\",
            r"{\u",
            "{'query': '\\u00f1 \\ud800 \\u{6d} { a }'}",
            "{'query': 'level{type=\"mutation\"}'}",
            "{'query': '{ a }'}",
            "a mutation { a }",
            "<mutation/>",
        ] {
            let found = mutations(&sent("GET", "http://a/", "application/json", body));
            assert_eq!(found.len(), 0, "{body}");
        }
    }

    /// A server is told to read in another way what is written here, or it can find it out.
    #[test]
    fn a_body_that_is_not_known_may_hide_a_mutation() {
        let spaced: String =
            r#"{"query": "mutation { a }"}"#.chars().flat_map(|letter| [letter, '\0']).collect();
        for (encoding, body, is_known) in [
            ("identity", spaced.as_str(), false),
            ("identity", "{\"a\": 1}\0", false),
            ("deflate", "anything", false),
            ("identity, gzip", "{}", false),
            ("", "{}", false),
            (" Identity ", "{}", true),
            ("deflate", "", true),
        ] {
            for method in ["GET", "POST"] {
                let headers = [("Content-Encoding".to_owned(), encoding.to_owned())];
                let sent = Outgoing::new(method, "http://a/", &headers, body.to_owned()).unwrap();
                let found = mutations(&sent);
                assert_eq!(found.is_empty(), is_known, "{encoding} {body:?}");
                assert!(!has_mutation(&found), "{encoding} {body:?}");
            }
        }
    }

    #[test]
    fn what_is_no_mutation_is_not_told_as_one() {
        for (address, kind, body) in [
            (
                "http://a/api/v1/query?query=graphql_mutation_seconds_count{env=\"prod\"}",
                "",
                "",
            ),
            (
                "http://a/loki/api/v1/query?query={app=\"api\"} |= \"mutation\"",
                "",
                "",
            ),
            (
                "http://a/sparql",
                "application/x-www-form-urlencoded",
                "query=SELECT ?m WHERE { ?g wdt:mutation ?m }",
            ),
            (
                "http://a/_msearch",
                "application/x-ndjson",
                "{}\n{\"query\": {\"match\": {\"a\": \"mutation a\\u00f1o\"}}}\n\
                 {\"index\": \"b\"}\n{\"query\": {\"match_all\": {}}}\n",
            ),
            (
                "http://a/",
                "application/json",
                r#"{"query": "level{type=\"mutation\"}"}"#,
            ),
            ("http://a/mutation{a}", "", ""),
            ("http://a/?query=mutation testing&page=2", "", ""),
            ("http://a/?query={mutation}", "", ""),
            ("http://a/?q=mutation{a}", "", ""),
            ("http://a/?query=query&query={a}", "", ""),
            ("http://a/?query=query M(&query=$a:Int){mutation}", "", ""),
            ("http://a/?query=mutation&q={a}", "", ""),
            ("http://a/?query=mutation testing&query=page", "", ""),
            (
                "http://a/?a%00query=mutation{a}&a[query]=mutation{a}",
                "",
                "",
            ),
            (
                "http://a/?query=SELECT mutation, count(*) FROM variants GROUP BY mutation",
                "",
                "",
            ),
            (
                "http://a/search?query=mutation AND (organism_id:9606)",
                "",
                "",
            ),
            (
                "http://a/loki/api/v1/query?query={app=\"api\"} |~ \"mutation (failed|timeout)\"",
                "",
                "",
            ),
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
