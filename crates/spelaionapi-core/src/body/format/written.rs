//! A body that a person is writing: laid out when they ask, and where its JSON is wrong. Its
//! variables stay as they are and are never what is wrong, with quotes or without: what one is
//! worth goes in the body as it is (ADR-002).

use super::super::Writer;
use super::json::Json;
use super::xml::Xml;
use super::{Format, Layout, NotFormatted, Out};
use crate::collections::{Piece, pieces};

/// The most that one may weigh laid out: it goes back to an editor.
const MOST: u64 = 64 * 1024 * 1024;

/// What is wrong in a JSON text, by what should be there instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrongJson {
    /// A value should be there.
    Value,
    /// A name between double quotes.
    Name,
    /// A `:`, after a name.
    Colon,
    /// A `,`, or the end of what is open.
    CommaOrEnd,
    /// It is no number, `true`, `false` or `null`.
    Word,
    /// A text has a line end, or a `\` that says nothing.
    Text,
    /// A comma with nothing after it.
    LastComma,
    /// JSON has no comments, and one would be sent.
    Comment,
    /// It ends with something open.
    NotEnded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrongPlace {
    /// In UTF-16 code units from the start, as an editor counts.
    pub at: usize,
    pub what: WrongJson,
}

/// `text` as `layout` reads it, with its variables apart when it has any (`variables`).
fn read(
    text: &str,
    variables: bool,
    layout: &mut impl Layout,
    to: &mut Out,
) -> Result<(), NotFormatted> {
    if !variables {
        return layout.read(text.as_bytes(), to);
    }
    for piece in pieces(text) {
        match piece {
            Piece::Text(text) => layout.read(text.as_bytes(), to)?,
            Piece::Variable(name) | Piece::MadeUp(name) => {
                layout.variable(format!("{{{{{name}}}}}").as_bytes(), to)?
            }
            Piece::Mistyped => layout.read(b"{{", to)?,
        }
    }
    Ok(())
}

/// `text` laid out. Only the space between things changes.
pub fn lay_out_written(
    text: &str,
    format: Format,
    variables: bool,
) -> Result<String, NotFormatted> {
    // What is being written may be secret: it never goes to a file.
    let mut to = Out::new(Writer::with(&std::env::temp_dir(), usize::MAX), MOST);
    match format {
        Format::Json => lay_out(text, variables, Json::new(), &mut to)?,
        Format::Xml => lay_out(text, variables, Xml::new(), &mut to)?,
    }
    let made = to.finish()?;
    let bytes = made.bytes(0, usize::try_from(made.len()).unwrap_or(usize::MAX))?;
    String::from_utf8(bytes).map_err(|_| NotFormatted::NotOne)
}

fn lay_out(
    text: &str,
    variables: bool,
    mut layout: impl Layout,
    to: &mut Out,
) -> Result<(), NotFormatted> {
    read(text, variables, &mut layout, to)?;
    layout.end(to)
}

/// Where `text` stops being JSON; `None` when it is, or has nothing written.
pub fn wrong_json(text: &str, variables: bool) -> Option<WrongPlace> {
    if text.trim().is_empty() {
        return None;
    }
    let mut to = Out::new(Writer::new(), MOST);
    to.only_checks = true;
    let mut json = Json::new();
    let (at, what) = if read(text, variables, &mut json, &mut to).is_err() {
        let (at, _) = json.wrong(None);
        json.wrong(text.as_bytes().get(at).copied())
    } else if json.end(&mut to).is_err() {
        match json.wrong(None) {
            // Where what is written ends, and not the lines after it.
            (_, WrongJson::NotEnded) => (text.trim_end().len(), WrongJson::NotEnded),
            word => word,
        }
    } else {
        return None;
    };
    let before = text.get(..at).unwrap_or(text);
    Some(WrongPlace {
        at: before.encode_utf16().count(),
        what,
    })
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn json(text: &str) -> String {
        lay_out_written(text, Format::Json, true).unwrap()
    }

    /// `text` with where it is wrong marked with a `¿`.
    fn marked(text: &str, variables: bool) -> Option<(String, WrongJson)> {
        let WrongPlace { at, what } = wrong_json(text, variables)?;
        let units: Vec<u16> = text.encode_utf16().collect();
        let part = |units: &[u16]| String::from_utf16(units).unwrap();
        Some((
            format!("{}¿{}", part(&units[..at]), part(&units[at..])),
            what,
        ))
    }

    #[test]
    fn variables_are_kept_with_quotes_and_without() {
        let text = r#"{"id":{{id}},"of":"{{ name }} {{a-b.c}}","n":[1{{zeros}},{{x}}{{y}}, -{{z}}],{{more}}}"#;
        let expected = r#"{
  "id": {{id}},
  "of": "{{ name }} {{a-b.c}}",
  "n": [
    1{{zeros}},
    {{x}}{{y}},
    -{{z}}
  ],
  {{more}}
}"#;
        assert_eq!(json(text), expected);
        assert_eq!(json(expected), expected, "again");
        assert_eq!(wrong_json(text, true), None);
    }

    #[test]
    fn a_variable_can_stand_for_anything() {
        for text in [
            "{{all}}",
            "{{a}} {{b}}",
            "{ {{members}} }",
            "{ {{name}}: 1, {{other}} : {{value}} }",
            "{\"a\": 1 {{rest}} }",
            "{\"a\": 1 {{comma}} \"b\": 2}",
            "[1 {{comma}} 2 {{rest}}]",
            "[{{a}}, {{b}}]",
            "{\"a\" {{colon}} : 2}",
            "[{{first}}{{second}}3]",
        ] {
            assert_eq!(wrong_json(text, true), None, "{text}");
            let made = json(text);
            assert_eq!(json(&made), made, "{text}, again");
            let without_spaces = |text: &str| text.split_whitespace().collect::<String>();
            assert_eq!(without_spaces(&made), without_spaces(text));
        }
        // What touches a variable may be the rest of the same thing.
        assert!(json("[1 {{more}}{{x}}2]").contains("{{more}}{{x}}2"));
    }

    #[test]
    fn numbers_and_the_order_of_the_keys_do_not_change() {
        let text = "{\"z\":12345678901234567890.10,\"a\":1E400,\"z\":-0.0}";
        assert_eq!(
            json(text),
            "{\n  \"z\": 12345678901234567890.10,\n  \"a\": 1E400,\n  \"z\": -0.0\n}"
        );
    }

    #[test]
    fn what_is_wrong_is_said_where_it_is() {
        use WrongJson::*;
        for (expected, what) in [
            ("{\"a\": ¿}", Value),
            ("{\"a\": ¿,}", Value),
            ("[¿,1]", Value),
            ("¿<a/>", Value),
            ("{¿a: 1}", Name),
            ("{¿'a': 1}", Name),
            ("{\"a\"¿, 1}", Colon),
            ("{\"a\": 1 ¿\"b\": 2}", CommaOrEnd),
            ("{\"a\": 1¿]", CommaOrEnd),
            ("{\"a\": 1}¿}", Value),
            ("{\"id\": {{id}} ¿\"b\": 2}", CommaOrEnd),
            ("[1, ¿01]", Word),
            ("[¿tru]", Word),
            ("[\"é😀\", ¿nul", Word),
            ("{\"a\": \"one¿\ntwo\"}", Text),
            ("[\"\\¿x\"]", Text),
            ("{\"a\": 1, ¿}", LastComma),
            ("[1, ¿]", LastComma),
            ("{ ¿// one\n}", Comment),
            ("[1, ¿/* two */ 2]", Comment),
            ("{\"a\": [1¿", NotEnded),
            ("{\"a\": 1¿\n\n", NotEnded),
            ("{\"a\": \"one¿", NotEnded),
            // A `{{` that is no variable is not one here either.
            ("{\"a\": {¿{ id }}}", Name),
        ] {
            let text = expected.replace('¿', "");
            assert_eq!(marked(&text, true), Some((expected.to_owned(), what)));
        }
        for text in ["", " \n", "{}", "3", "\"a\"", "{\"a\": 1}\n{\"a\": 2}"] {
            assert_eq!(wrong_json(text, true), None, "{text}");
        }
    }

    #[test]
    fn a_body_that_has_no_variables_has_braces() {
        let text = "{\"id\": {{id}}}";
        assert_eq!(
            marked(text, false),
            Some(("{\"id\": {¿{id}}}".to_owned(), WrongJson::Name))
        );
        assert_eq!(
            lay_out_written(text, Format::Json, false),
            Err(NotFormatted::Malformed)
        );
        assert_eq!(json_without_variables("[\"{{id}}\"]"), "[\n  \"{{id}}\"\n]");
    }

    fn json_without_variables(text: &str) -> String {
        lay_out_written(text, Format::Json, false).unwrap()
    }

    #[test]
    fn xml_keeps_its_variables() {
        assert_eq!(
            lay_out_written(
                "<a id=\"{{id}}\"><b>{{name}}</b><c/></a>",
                Format::Xml,
                true
            )
            .unwrap(),
            "<a id=\"{{id}}\">\n  <b>{{name}}</b>\n  <c/>\n</a>"
        );
        assert_eq!(
            lay_out_written("<a>", Format::Xml, true),
            Err(NotFormatted::Malformed)
        );
    }

    #[test]
    fn a_body_of_1_mb_is_laid_out_whole_and_soon() {
        let row = "{\"id\":{{id}},\"n\":12345678901234567890,\"text\":\"one, two {three}\"}";
        let rows = 1024 * 1024 / row.len() + 1;
        let text = format!("[{}]", vec![row; rows].join(","));
        assert!(text.len() > 1024 * 1024);
        let started = Instant::now();
        assert_eq!(wrong_json(&text, true), None);
        let made = json(&text);
        let took = started.elapsed();
        assert_eq!(made.lines().count(), 2 + rows * 5);
        assert_eq!(made.matches("{{id}}").count(), rows);
        assert_eq!(made.matches("12345678901234567890").count(), rows);
        // At its last byte.
        let cut = &text[..text.len() - 1];
        assert_eq!(
            wrong_json(cut, true),
            Some(WrongPlace {
                at: cut.len(),
                what: WrongJson::NotEnded
            })
        );
        // Far over what it takes, in a build that is not optimized, on a busy computer.
        assert!(took < Duration::from_secs(5), "it took {took:?}");

        let xml = format!("<a>{}</a>", "<b c=\"{{id}}\">1</b>".repeat(60_000));
        assert!(xml.len() > 1024 * 1024);
        let made = lay_out_written(&xml, Format::Xml, true).unwrap();
        assert_eq!(made.lines().count(), 60_002);
    }
}
