//! A request's body as its types write it (ADR-002): a text, a form, parts or a file.

use std::hash::{BuildHasher, Hasher, RandomState};

use hyper::header::HeaderValue;
use url::form_urlencoded;

use super::draft::DraftProblem;
use super::outgoing::OutgoingProblem;
use super::payload::{OpenedFile, Payload, SeenFile};
use crate::collections::{
    Beside, Body, BodyFileProblem, Content, GraphQl, GraphQlDocument, Part, Row, Unreplaced,
    encoded_in_path, open_body_file, replaced, see_body_file, to_be_sent,
};
use crate::graphql::{Besides, GraphQlProblem, IN_A_FILE, LARGEST_DOCUMENT, goes_in_address};
use crate::made_up;

/// What is sent, and what it says it is.
#[derive(Default)]
pub(super) struct Written {
    pub payload: Payload,
    /// `None`: it does not say.
    pub content_type: Option<String>,
    /// What goes in the query of the address, encoded, and not here.
    pub in_address: String,
}

/// The values of `body` where a variable is replaced, and the names of files among them, which
/// are said apart. What a file has is not one of them.
#[derive(Default)]
pub(super) struct BodyValues<'a> {
    pub texts: Vec<&'a String>,
    pub files: Vec<&'a String>,
}

pub(super) fn values_of(body: &Body) -> BodyValues<'_> {
    let mut found = BodyValues::default();
    match body {
        Body::Json(content) | Body::Xml(content) | Body::Text(content) => match content {
            Content::Text { text, variables } => found.texts.extend(variables.then_some(text)),
            Content::File { file } => found.files.push(file),
        },
        Body::Form { fields } => {
            let values = sent(fields).filter_map(|row| row.value.as_ref());
            found.texts.extend(values);
        }
        Body::Multipart { parts } => {
            for part in sent_parts(parts) {
                found.texts.extend(&part.value);
                found.texts.extend(&part.content_type);
                found.files.extend(&part.file);
            }
        }
        Body::File { file } => found.files.push(file),
        Body::Graphql(GraphQl {
            document,
            query_variables,
            operation: _,
            variables,
        }) => {
            match document {
                GraphQlDocument::Query { query } => found.texts.extend(variables.then_some(query)),
                GraphQlDocument::File { file } => found.files.push(file),
            }
            found
                .texts
                .extend(query_variables.iter().filter(|_| *variables));
        }
    }
    found
}

/// The names of the files that `body` sends.
pub(crate) fn files_of(body: &Body) -> Vec<&String> {
    values_of(body).files
}

/// The names of the fields and the parts that are sent, and of the operation that runs.
fn names_of(body: &Body) -> Vec<&String> {
    match body {
        Body::Json(_) | Body::Xml(_) | Body::Text(_) | Body::File { .. } => Vec::new(),
        Body::Form { fields } => sent(fields).map(|row| &row.name).collect(),
        Body::Multipart { parts } => sent_parts(parts).map(|part| &part.name).collect(),
        Body::Graphql(says) => says.operation.iter().collect(),
    }
}

/// `body` with its variables replaced. A name has none, as in a file (ADR-002).
pub(super) fn with_values(
    body: &Body,
    worth: impl Fn(&str) -> Option<String>,
) -> Result<Body, DraftProblem> {
    let is_with_one = |name: &&String| name.contains("{{");
    if let Some(name) = names_of(body).into_iter().find(is_with_one) {
        return Err(DraftProblem::VariableInName { name: name.clone() });
    }
    let value = |text: &String| replaced(text, &worth);
    let maybe = |text: &Option<String>| text.as_ref().map(value).transpose();
    let content = |content: &Content| {
        Ok::<_, Unreplaced>(match content {
            Content::Text { text, variables } => Content::Text {
                text: if *variables {
                    value(text)?
                } else {
                    text.clone()
                },
                variables: false,
            },
            Content::File { file } => Content::File { file: value(file)? },
        })
    };
    Ok(match body {
        Body::Json(written) => Body::Json(content(written)?),
        Body::Xml(written) => Body::Xml(content(written)?),
        Body::Text(written) => Body::Text(content(written)?),
        Body::Form { fields } => {
            let one = |row: &Row| {
                Ok(Row {
                    value: maybe(&row.value)?,
                    ..row.clone()
                })
            };
            let fields: Result<_, Unreplaced> = sent(fields).map(one).collect();
            Body::Form { fields: fields? }
        }
        Body::Multipart { parts } => {
            let one = |part: &Part| {
                Ok(Part {
                    value: maybe(&part.value)?,
                    file: maybe(&part.file)?,
                    content_type: maybe(&part.content_type)?,
                    ..part.clone()
                })
            };
            let parts: Result<_, Unreplaced> = sent_parts(parts).map(one).collect();
            Body::Multipart { parts: parts? }
        }
        Body::File { file } => Body::File { file: value(file)? },
        Body::Graphql(says) => {
            let text = |text: &String| match says.variables {
                true => value(text),
                false => Ok(text.clone()),
            };
            Body::Graphql(GraphQl {
                document: match &says.document {
                    GraphQlDocument::Query { query } => GraphQlDocument::Query {
                        query: text(query)?,
                    },
                    GraphQlDocument::File { file } => GraphQlDocument::File { file: value(file)? },
                },
                query_variables: says.query_variables.as_ref().map(text).transpose()?,
                operation: says.operation.clone(),
                variables: false,
            })
        }
    })
}

impl From<Unreplaced> for DraftProblem {
    fn from(left: Unreplaced) -> Self {
        match left {
            Unreplaced::Variable(name) => Self::Variable { name },
            // Where one can be, it was made up before.
            Unreplaced::MadeUp(name) if made_up::is_one(&name) => Self::MadeUpHere { name },
            Unreplaced::MadeUp(name) => Self::NotMadeUp { name },
            Unreplaced::Mistyped => Self::Mistyped,
        }
    }
}

/// The first `{{` of `texts` that `worth` does not replace.
pub(super) fn check_variables<'a>(
    texts: impl IntoIterator<Item = &'a String>,
    worth: impl Fn(&str) -> Option<String>,
) -> Result<(), DraftProblem> {
    for text in texts {
        // A name that is worth nothing is told, whatever comes after it.
        if text.contains("{{") {
            replaced(text, &worth)?;
        }
    }
    Ok(())
}

/// Without the ones that are turned off, or have nothing written.
fn sent(rows: &[Row]) -> impl Iterator<Item = &Row> {
    let has_something =
        |row: &&Row| !row.name.is_empty() || row.value.as_ref().is_some_and(|v| !v.is_empty());
    rows.iter().filter(|row| row.enabled).filter(has_something)
}

pub(crate) fn sent_parts(parts: &[Part]) -> impl Iterator<Item = &Part> {
    let has_something = |part: &&Part| {
        !part.name.is_empty()
            || part.file.is_some()
            || part.value.as_ref().is_some_and(|v| !v.is_empty())
    };
    parts
        .iter()
        .filter(|part| part.enabled)
        .filter(has_something)
}

/// What a request is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum For {
    /// The files of its body are opened, and a team's is compared with what is trusted.
    Sending,
    /// They are neither opened nor read, and one of another machine is not asked for.
    Seeing,
}

/// `body` as it is sent, with its files open: one that is not there is found out before anything
/// is connected. `given_type` is the `Content-Type` that a header says.
pub(super) fn write(
    body: &Body,
    method: &str,
    beside: Option<&Beside>,
    given_type: Option<&str>,
    made_for: For,
) -> Result<Written, DraftProblem> {
    let of = |content, content_type| write_content(content, content_type, beside, made_for);
    match body {
        Body::Json(content) => of(content, "application/json"),
        Body::Xml(content) => of(content, "application/xml"),
        Body::Text(content) => of(content, "text/plain; charset=utf-8"),
        Body::Form { fields } => {
            let form = written_form(fields, |value| {
                form_urlencoded::byte_serialize(value.as_bytes()).collect()
            });
            Ok(form.map_or_else(Written::default, |form| Written {
                payload: form.into(),
                content_type: Some("application/x-www-form-urlencoded".into()),
                ..Written::default()
            }))
        }
        Body::Multipart { parts } => write_parts(parts, beside, given_type, made_for),
        Body::File { file } => Ok(Written {
            payload: of_file(file, beside, made_for)?,
            ..Written::default()
        }),
        Body::Graphql(says) => write_graphql(says, method, beside, made_for),
    }
}

/// `name=value&…`, each half as `encode` writes it. `None`: there is none to send.
pub(crate) fn written_form(fields: &[Row], encode: impl Fn(&str) -> String) -> Option<String> {
    let one = |row: &Row| {
        let value = row.value.as_deref().unwrap_or_default();
        format!("{}={}", encode(&row.name), encode(value))
    };
    let fields: Vec<String> = sent(fields).map(one).collect();
    (!fields.is_empty()).then(|| fields.join("&"))
}

fn of_file(file: &str, beside: Option<&Beside>, made_for: For) -> Result<Payload, DraftProblem> {
    let mut payload = Payload::default();
    match made_for {
        For::Sending => payload.push_file(open(file, beside)?),
        For::Seeing => {
            let (path, len) = see_body_file(file, beside).map_err(not_opened(file))?;
            payload.push_seen(SeenFile { path, len });
        }
    }
    Ok(payload)
}

fn not_opened(file: &str) -> impl Fn(BodyFileProblem) -> DraftProblem + '_ {
    |problem| DraftProblem::BodyFile {
        file: file.to_owned(),
        problem,
    }
}

fn open(file: &str, beside: Option<&Beside>) -> Result<OpenedFile, DraftProblem> {
    let not_opened = not_opened(file);
    let (path, opened) = open_body_file(file, beside).map_err(&not_opened)?;
    let opened = to_be_sent(file, opened, beside)
        .map_err(|error| not_opened((&error).into()))?
        .map_err(DraftProblem::FileNotTrusted)?;
    OpenedFile::new(path, opened).map_err(|error| not_opened((&error).into()))
}

fn write_content(
    content: &Content,
    content_type: &str,
    beside: Option<&Beside>,
    made_for: For,
) -> Result<Written, DraftProblem> {
    let payload = match content {
        Content::Text { text, .. } if text.is_empty() => return Ok(Written::default()),
        // With LF line ends, whatever the editor or the clipboard have.
        Content::Text { text, .. } => text.replace("\r\n", "\n").into(),
        Content::File { file } => of_file(file, beside, made_for)?,
    };
    Ok(Written {
        payload,
        content_type: Some(content_type.to_owned()),
        ..Written::default()
    })
}

/// As JSON or, by a method that has no body, in the address. The document of a file is read whole
/// and written in it, once it is what is trusted: only then is it known what it asks for.
fn write_graphql(
    says: &GraphQl,
    method: &str,
    beside: Option<&Beside>,
    made_for: For,
) -> Result<Written, DraftProblem> {
    let besides = Besides::of(says);
    match made_for {
        For::Sending => besides.check()?,
        For::Seeing => besides.check_unsent()?,
    }
    let mut seen = Payload::default();
    let document = match &says.document {
        GraphQlDocument::Query { query } if query.trim().is_empty() && besides.is_empty() => {
            return Ok(Written::default());
        }
        GraphQlDocument::Query { query } => Some(query.replace("\r\n", "\n")),
        GraphQlDocument::File { file } => match made_for {
            For::Sending => Some(document_of(file, beside)?),
            For::Seeing => {
                seen = of_file(file, beside, made_for)?;
                None
            }
        },
    };
    if let Some(document) = &document {
        besides.check_operation(document)?;
    }
    if goes_in_address(method) {
        let document = document.as_deref().unwrap_or(IN_A_FILE);
        return Ok(Written {
            in_address: besides.in_address(document, encoded_in_path)?,
            ..Written::default()
        });
    }
    let mut payload = Payload::default();
    match document {
        Some(document) => payload.push(besides.as_json(&document)),
        None => {
            payload.push("{\"query\":\"");
            payload.append(seen);
            payload.push(format!("\"{}", besides.after_document()));
        }
    }
    Ok(Written {
        payload,
        content_type: Some("application/json".to_owned()),
        ..Written::default()
    })
}

/// The GraphQL document that is in `file`.
fn document_of(file: &str, beside: Option<&Beside>) -> Result<String, DraftProblem> {
    let named = || file.to_owned();
    let opened = open(file, beside)?;
    if opened.len() > LARGEST_DOCUMENT {
        return Err(GraphQlProblem::TooLarge { file: named() }.into());
    }
    let bytes = opened
        .read()
        .map_err(|error| not_opened(file)((&error).into()))?;
    let text = String::from_utf8(bytes);
    text.map_err(|_| GraphQlProblem::NotText { file: named() }.into())
}

fn write_parts(
    parts: &[Part],
    beside: Option<&Beside>,
    given_type: Option<&str>,
    made_for: For,
) -> Result<Written, DraftProblem> {
    let parts: Vec<&Part> = sent_parts(parts).collect();
    if parts.is_empty() {
        return Ok(Written::default());
    }
    let boundary = boundary();
    let mut payload = Payload::default();
    let mut between = String::new();
    for part in parts {
        let Part {
            name,
            value,
            file,
            content_type,
            ..
        } = part;
        between.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"",
            quoted(name)
        ));
        let of_file = |file: &String| of_file(file, beside, made_for);
        let opened = file.as_ref().map(of_file).transpose()?;
        if let Some(file) = file {
            let own = file.rsplit(['/', '\\']).next().unwrap_or(file);
            between.push_str(&format!("; filename=\"{}\"", quoted(own)));
        }
        let usual = opened.is_some().then_some("application/octet-stream");
        let written = content_type
            .as_deref()
            .filter(|written| !written.is_empty());
        if let Some(says) = written.or(usual) {
            if HeaderValue::from_str(says).is_err() {
                let name = "Content-Type".to_owned();
                return Err(OutgoingProblem::NotHeaderValue { name }.into());
            }
            between.push_str(&format!("\r\nContent-Type: {says}"));
        }
        between.push_str("\r\n\r\n");
        match opened {
            Some(opened) => {
                payload.push(std::mem::take(&mut between));
                payload.append(opened);
            }
            None => between.push_str(value.as_deref().unwrap_or_default()),
        }
        between.push_str("\r\n");
    }
    between.push_str(&format!("--{boundary}--\r\n"));
    payload.push(between);
    let content_type = match given_type.map(str::trim) {
        None => format!("multipart/form-data; boundary={boundary}"),
        // Another `multipart`, or this one said again: only what separates the parts is missing.
        Some(given) => {
            let lower = given.to_ascii_lowercase();
            if !lower.starts_with("multipart/") || lower.contains("boundary") {
                return Err(DraftProblem::TypeOfParts);
            }
            format!(
                "{}; boundary={boundary}",
                given.trim_end_matches([';', ' '])
            )
        }
    };
    Ok(Written {
        payload,
        content_type: Some(content_type),
        ..Written::default()
    })
}

/// A name between quotes, as a browser writes it: it can neither end them nor start a line.
fn quoted(name: &str) -> String {
    name.replace('"', "%22")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// What separates the parts. Nobody can put it in a value, or in a file, before it is made.
pub(crate) fn boundary() -> String {
    // Its keys are the system's, at random, and each is another.
    let random = || RandomState::new().build_hasher().finish();
    format!("----SpelaionAPI{:016x}{:016x}", random(), random())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(written: &Written) -> String {
        String::from_utf8(written.payload.read()).unwrap()
    }

    fn part(name: &str, value: &str) -> Part {
        Part {
            name: name.into(),
            value: Some(value.into()),
            file: None,
            content_type: None,
            enabled: true,
            description: None,
        }
    }

    fn off<T>(mut one: T, turn: impl FnOnce(&mut T)) -> T {
        turn(&mut one);
        one
    }

    #[test]
    fn a_form_encodes_what_would_mean_something_else() {
        let fields = vec![
            Row::new("a b", "1&2=3"),
            Row::new("ñ", "+%\r\n"),
            Row::new("a b", ""),
            off(Row::new("off", "{{x}}"), |row| row.enabled = false),
            Row::new("", ""),
            Row {
                value: None,
                ..Row::new("none", "")
            },
        ];
        let body = Body::Form { fields };
        let written = write(&body, "POST", None, None, For::Sending).unwrap();
        assert_eq!(
            text(&written),
            "a+b=1%262%3D3&%C3%B1=%2B%25%0D%0A&a+b=&none="
        );
        assert_eq!(
            written.content_type.as_deref(),
            Some("application/x-www-form-urlencoded")
        );
        assert!(
            !values_of(&body)
                .texts
                .iter()
                .any(|value| value.contains("{{"))
        );
        let nothing = write(
            &Body::Form { fields: vec![] },
            "POST",
            None,
            None,
            For::Sending,
        )
        .unwrap();
        assert_eq!((nothing.payload.len(), nothing.content_type), (0, None));
    }

    #[test]
    fn parts_go_with_their_names_and_their_types() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a \"b\".bin");
        // Windows has no quotes in a name.
        let file = if std::fs::write(&file, [0, 159, 1]).is_ok() {
            file
        } else {
            let file = dir.path().join("ab.bin");
            std::fs::write(&file, [0, 159, 1]).unwrap();
            file
        };
        let path = file.to_str().unwrap().to_owned();
        let of_file = |content_type: Option<&str>| Part {
            value: None,
            file: Some(path.clone()),
            content_type: content_type.map(str::to_owned),
            ..part("f", "")
        };
        let parts = vec![
            part("one", "two\r\nlines"),
            off(part("off", "x"), |part| part.enabled = false),
            part("", ""),
            off(part("typed", "{}"), |part| {
                part.content_type = Some("application/json".into());
            }),
            of_file(None),
            of_file(Some("image/png")),
        ];
        let written = write(&Body::Multipart { parts }, "POST", None, None, For::Sending).unwrap();
        let said = written.content_type.unwrap();
        let boundary = said.strip_prefix("multipart/form-data; boundary=").unwrap();
        let name = file.file_name().unwrap().to_str().unwrap();
        let name = name.replace('"', "%22");
        let bytes = String::from_utf8_lossy(&[0, 159, 1]).into_owned();
        let expected = [
            "\r\nContent-Disposition: form-data; name=\"one\"\r\n\r\ntwo\r\nlines\r\n".to_owned(),
            "\r\nContent-Disposition: form-data; name=\"typed\"\r\nContent-Type: application/json\r\n\r\n{}\r\n".to_owned(),
            format!("\r\nContent-Disposition: form-data; name=\"f\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n{bytes}\r\n"),
            format!("\r\nContent-Disposition: form-data; name=\"f\"; filename=\"{name}\"\r\nContent-Type: image/png\r\n\r\n{bytes}\r\n"),
            "--\r\n".to_owned(),
        ]
        .map(|part| format!("--{boundary}{part}"))
        .concat();
        let sent = String::from_utf8_lossy(&written.payload.read()).into_owned();
        assert_eq!(sent, expected);
    }

    fn graphql(document: GraphQlDocument, query_variables: Option<&str>) -> Body {
        Body::Graphql(GraphQl {
            document,
            query_variables: query_variables.map(str::to_owned),
            operation: None,
            variables: true,
        })
    }

    #[test]
    fn a_graphql_document_goes_in_the_body_or_in_the_address() {
        let query = "query A($a: Int) {\r\n  a(b: \"é&\", c: $a)\r\n}".to_owned();
        let body = graphql(GraphQlDocument::Query { query }, Some("{\"a\": 1}"));
        for method in ["POST", "PUT", "DELETE", "get"] {
            let written = write(&body, method, None, None, For::Sending).unwrap();
            assert_eq!(
                text(&written),
                r#"{"query":"query A($a: Int) {\n  a(b: \"é&\", c: $a)\n}","variables":{"a": 1}}"#
            );
            assert_eq!(written.content_type.as_deref(), Some("application/json"));
            assert_eq!(written.in_address, "");
        }
        for method in ["GET", "HEAD"] {
            let written = write(&body, method, None, None, For::Sending).unwrap();
            assert_eq!((written.payload.len(), written.content_type), (0, None));
            let read: Vec<(String, String)> =
                url::form_urlencoded::parse(written.in_address.as_bytes())
                    .into_owned()
                    .collect();
            let expected = [
                ("query", "query A($a: Int) {\n  a(b: \"é&\", c: $a)\n}"),
                ("variables", "{\"a\": 1}"),
            ];
            assert_eq!(read, expected.map(|(a, b)| (a.to_owned(), b.to_owned())));
        }
        // Nothing written is no body.
        let query = " \n".to_owned();
        let nothing = graphql(GraphQlDocument::Query { query }, None);
        for method in ["GET", "POST"] {
            let written = write(&nothing, method, None, None, For::Sending).unwrap();
            assert_eq!((written.payload.len(), written.content_type), (0, None));
            assert_eq!(written.in_address, "");
        }
    }

    #[test]
    fn a_graphql_document_of_a_file_is_written_as_one_that_is_here() {
        let dir = tempfile::tempdir().unwrap();
        let named = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
        let of = |file: &str| graphql(GraphQlDocument::File { file: file.into() }, None);
        // What it has is no variable of an environment.
        std::fs::write(named("a.graphql"), "{ a(b: \"{{c}}\") }\r\n").unwrap();
        let body = of(&named("a.graphql"));
        let written = write(&body, "POST", None, None, For::Sending).unwrap();
        assert_eq!(text(&written), r#"{"query":"{ a(b: \"{{c}}\") }\r\n"}"#);
        let written = write(&body, "GET", None, None, For::Sending).unwrap();
        assert!(written.in_address.starts_with("query=%7B%20a"));
        // To see it, it is not read.
        let seen = write(&body, "GET", None, None, For::Seeing).unwrap();
        assert_eq!(seen.in_address, format!("query={IN_A_FILE}"));
        let seen = write(&body, "POST", None, None, For::Seeing).unwrap();
        assert_eq!(seen.payload.written(), br#"{"query":""}"#);

        std::fs::write(named("b.graphql"), [0xff, 0xfe, 0]).unwrap();
        let file = named("b.graphql");
        let refused = write(&of(&file), "POST", None, None, For::Sending);
        assert_eq!(
            refused.map(|_| ()).unwrap_err(),
            DraftProblem::GraphQl(GraphQlProblem::NotText { file })
        );
        let file = named("c.graphql");
        let long = std::fs::File::create(&file).unwrap();
        long.set_len(LARGEST_DOCUMENT + 1).unwrap();
        for method in ["GET", "POST"] {
            let refused = write(&of(&file), method, None, None, For::Sending);
            let file = file.clone();
            assert_eq!(
                refused.map(|_| ()).unwrap_err(),
                DraftProblem::GraphQl(GraphQlProblem::TooLarge { file })
            );
        }
    }

    #[test]
    fn a_part_cannot_write_another_one() {
        let parts = vec![part("a\"\r\nX-Injected: 1\r\n\r\nx", "v")];
        let written = write(&Body::Multipart { parts }, "POST", None, None, For::Sending).unwrap();
        assert!(!text(&written).contains("\r\nX-Injected"));
        let typed = off(part("a", "v"), |part| {
            part.content_type = Some("a/b\r\nX-Injected: 1".into());
        });
        let refused = write(
            &Body::Multipart { parts: vec![typed] },
            "POST",
            None,
            None,
            For::Sending,
        );
        let name = "Content-Type".to_owned();
        assert_eq!(
            refused.map(|_| ()).unwrap_err(),
            DraftProblem::Outgoing(OutgoingProblem::NotHeaderValue { name })
        );
        assert_ne!(boundary(), boundary(), "nobody can know the next one");
    }

    #[test]
    fn a_header_says_the_type_of_the_parts_but_not_what_separates_them() {
        let body = Body::Multipart {
            parts: vec![part("a", "1")],
        };
        let said = |given: &str| {
            write(&body, "POST", None, Some(given), For::Sending).map(|w| w.content_type.unwrap())
        };
        for given in ["multipart/form-data", "Multipart/Related; type=\"a/b\"; "] {
            let said = said(given).unwrap();
            let start = given.trim_end_matches([';', ' ']);
            assert!(
                said.starts_with(&format!("{start}; boundary=----")),
                "{said}"
            );
        }
        for given in ["application/json", "multipart/form-data; boundary=x", ""] {
            assert_eq!(said(given).unwrap_err(), DraftProblem::TypeOfParts);
        }
    }
}
