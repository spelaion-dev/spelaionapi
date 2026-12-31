//! What is written between `<<` and `>>` in a text of Hoppscotch's: a variable, or something
//! that it makes up each time.

use serde::de::IgnoredAny;

use crate::importing::{Piece, without_comments, without_last_commas};
use crate::made_up;
use crate::postman::for_people;

/// A stretch of a text.
enum Part<'a> {
    Plain(&'a str),
    /// With its name.
    Variable(String),
}

fn parts(text: &str) -> Vec<Part<'_>> {
    let mut found = Vec::new();
    let mut plain = 0;
    let mut at = 0;
    while let Some(len) = text[at..].find("<<") {
        let start = at + len;
        let Some(len) = text[start..].find('>') else {
            break;
        };
        let end = start + len;
        if !text[end..].starts_with(">>") {
            // No other that starts before this one ends well.
            at = end + 1;
            continue;
        }
        at = end + 2;
        let name = text[start + 2..end].replace('<', "");
        if !is_a_name(&name) {
            continue;
        }
        if plain < start {
            found.push(Part::Plain(&text[plain..start]));
        }
        found.push(Part::Variable(name));
        plain = at;
    }
    if plain < text.len() {
        found.push(Part::Plain(&text[plain..]));
    }
    found
}

/// Whether a variable is called so. A body can have the two marks for something of its own, and
/// what is not a variable is sent as it is there.
fn is_a_name(name: &str) -> bool {
    !name.is_empty() && name.trim() == name && !name.contains(['{', '}', '"', '\n'])
}

pub(super) fn pieces(text: &str) -> Vec<Piece> {
    let one = |part: Part<'_>| match part {
        Part::Plain(text) => Piece::of_text(text),
        Part::Variable(name) => vec![match name.strip_prefix('$') {
            // The names are Postman's in both. Nothing has a label or options there.
            Some(_) if !name.contains(['.', ':']) && made_up::is_one(&name) => Piece::MadeUp {
                shown: for_people(&format!("<<{name}>>")),
                name,
            },
            Some(called) => Piece::Worked {
                called: called.to_owned(),
                shown: for_people(&format!("<<{name}>>")),
                whole: name,
                uses: Vec::new(),
            },
            None => Piece::Name(name),
        }],
    };
    parts(text).into_iter().flat_map(one).collect()
}

/// A JSON as it is sent: with no comments, and without its last commas when it is one so.
pub(super) fn json(text: &str) -> String {
    let own = without_comments(text);
    let sent = without_last_commas(&own);
    let as_json: String = parts(&sent)
        .into_iter()
        .map(|part| match part {
            Part::Plain(text) => text,
            // A number is one there, and in a string too.
            Part::Variable(_) => "1",
        })
        .collect();
    if serde_json::from_str::<IgnoredAny>(&as_json).is_ok() {
        sent
    } else {
        own
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_its_variables_and_what_is_between_them() {
        let text = |says: &str| Piece::Text(says.to_owned());
        let name = |says: &str| Piece::Name(says.to_owned());
        for (written, expected) in [
            ("", vec![]),
            ("a < b > c", vec![text("a < b > c")]),
            ("<<host>>/v1", vec![name("host"), text("/v1")]),
            ("<<a b>><<c.d-e>>", vec![name("a b"), name("c.d-e")]),
            ("<<<a>>>", vec![name("a"), text(">")]),
            ("<<a>b<<c>>", vec![text("<<a>b"), name("c")]),
            // None of these is a variable there, or nobody would call one so.
            ("<<>>", vec![text("<<>>")]),
            ("cat << EOF >> x", vec![text("cat << EOF >> x")]),
            ("<<a", vec![text("<<a")]),
            // Two braces are text there, and here they would start a variable.
            ("{{a}}", vec![Piece::Braces, text("a}}")]),
            (
                "<<$guid>>",
                vec![Piece::MadeUp {
                    name: "$guid".into(),
                    shown: "<<$guid>>".into(),
                }],
            ),
            (
                "<<$guid.a>>",
                vec![Piece::Worked {
                    called: "guid.a".into(),
                    shown: "<<$guid.a>>".into(),
                    whole: "$guid.a".into(),
                    uses: Vec::new(),
                }],
            ),
        ] {
            assert_eq!(pieces(written), expected, "{written}");
        }
    }

    #[test]
    fn a_json_is_sent_without_its_comments() {
        for (written, sent) in [
            ("{\"a\": <<a>>, } // <<b>>", "{\"a\": <<a>> } "),
            ("{\"a\": \"http://<<a>>\"}", "{\"a\": \"http://<<a>>\"}"),
            // It is none, and its commas are left.
            ("[1,,] // x", "[1,,] "),
        ] {
            assert_eq!(json(written), sent);
        }
    }

    #[test]
    fn a_hostile_text_is_read_once() {
        for one in ["<<", "<", "<<a>", "<<<>", ">", "<<a>>"] {
            let started = std::time::Instant::now();
            let _ = pieces(&one.repeat(1_000_000));
            assert!(started.elapsed().as_secs() < 20, "{one}");
        }
    }
}
