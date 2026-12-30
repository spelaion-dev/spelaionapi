//! What is written between `${[` and `]}` in a text of Yaak's: a variable, a text, or a function
//! that is worked out when it is sent.

use base64::Engine as _;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use serde::de::IgnoredAny;

use crate::importing::{Piece, without_comments, without_last_commas};
use crate::postman::for_people;

const START: &str = "${[";
const END: &str = "]}";

/// The functions that give a secret that is not in the file, or that somebody is asked for.
const KEPT: [&str; 5] = [
    "secure",
    "keychain",
    "keyring",
    "1password.item",
    "prompt.text",
];

/// A stretch of a text.
#[derive(Debug, PartialEq, Eq)]
enum Part<'a> {
    /// As it is written.
    Plain(&'a str),
    /// A `${[` that starts nothing, which is written `\${[`.
    Escaped,
    /// With all that is between its ends.
    Tag { inside: &'a str, value: Value<'a> },
}

#[derive(Debug, PartialEq, Eq)]
enum Value<'a> {
    Text(String),
    Name(&'a str),
    Function(&'a str),
}

fn parts(text: &str) -> Vec<Part<'_>> {
    let mut found = Vec::new();
    let mut plain = 0;
    let mut at = 0;
    while let Some(len) = text[at..].find(['\\', '$']) {
        at += len;
        let rest = &text[at..];
        let (part, len) = if rest.starts_with("\\\\") {
            // The second one is not before a `${[`.
            at += 2;
            continue;
        } else if rest.starts_with("\\${[") {
            (Part::Escaped, 1 + START.len())
        } else if let Some(after) = rest.strip_prefix(START)
            && let Some((value, len)) = tag(after)
        {
            let inside = &after[..len];
            let whole = START.len() + len + END.len();
            (Part::Tag { inside, value }, whole)
        } else {
            at += 1;
            continue;
        };
        if plain < at {
            found.push(Part::Plain(&text[plain..at]));
        }
        found.push(part);
        at += len;
        plain = at;
    }
    if plain < text.len() {
        found.push(Part::Plain(&text[plain..]));
    }
    found
}

/// What `text`, which is after a `${[`, says until its `]}`, and where that is. `None` when it is
/// no tag: then it is text.
///
/// A function can have others in it, and no depth of them is too much: they are only gone over.
fn tag(text: &str) -> Option<(Value<'_>, usize)> {
    let mut first = None;
    let mut rest = text;
    let mut open = 0_usize;
    loop {
        rest = rest.trim_start();
        // A value.
        let name = word(rest, |c| matches!(c, '_' | '.'));
        let inside = rest[name.len()..]
            .strip_prefix('(')
            .filter(|_| !name.is_empty());
        if let Some(inside) = inside {
            first.get_or_insert(Value::Function(name));
            rest = inside.trim_start();
            if let Some(after) = rest.strip_prefix(')') {
                rest = after;
            } else {
                open += 1;
                rest = argument(rest)?;
                continue;
            }
        } else if let Some((says, after)) = string(rest) {
            if first.is_none() {
                first = Some(Value::Text(says?));
            }
            rest = after;
        } else {
            let name = identifier(rest)?;
            first.get_or_insert_with(|| match name {
                "true" | "false" => Value::Text(name.to_owned()),
                "null" => Value::Text(String::new()),
                _ => Value::Name(name),
            });
            rest = &rest[name.len()..];
        }
        // What is after it.
        loop {
            rest = rest.trim_start();
            if open == 0 {
                return rest
                    .starts_with(END)
                    .then(|| first.map(|value| (value, text.len() - rest.len())))?;
            }
            if let Some(after) = rest.strip_prefix(')') {
                open -= 1;
                rest = after;
            } else {
                rest = argument(rest.strip_prefix(',')?)?;
                break;
            }
        }
    }
}

/// What is after the name of an argument.
fn argument(text: &str) -> Option<&str> {
    let text = text.trim_start();
    let after = text[identifier(text)?.len()..].trim_start();
    Some(after.strip_prefix('=').unwrap_or(after))
}

fn word(text: &str, others: impl Fn(char) -> bool) -> &str {
    let is_out = |c: char| !c.is_alphanumeric() && !others(c);
    &text[..text.find(is_out).unwrap_or(text.len())]
}

fn identifier(text: &str) -> Option<&str> {
    let name = word(text, |c| matches!(c, '_' | '-' | '.'));
    (!name.is_empty() && !name.starts_with(['-', '.'])).then_some(name)
}

/// The string that `text` starts with, and what is after it. It says nothing when it is not one
/// that can be read.
fn string(text: &str) -> Option<(Option<String>, &str)> {
    let encoded = text.strip_prefix("b64'");
    let inside = encoded.or_else(|| text.strip_prefix('\''))?;
    let mut says = String::new();
    let mut letters = inside.char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '\'' => {
                let says = if encoded.is_some() {
                    let bytes = BASE64_URL_SAFE_NO_PAD.decode(&says).ok();
                    bytes.and_then(|bytes| String::from_utf8(bytes).ok())
                } else {
                    Some(says)
                };
                return Some((says, &inside[at + 1..]));
            }
            '\\' => says.push(letters.next()?.1),
            _ => says.push(letter),
        }
    }
    None
}

pub(super) fn pieces(text: &str) -> Vec<Piece> {
    let mut found = Found::default();
    found.read(text);
    found.say();
    found.pieces
}

#[derive(Default)]
struct Found {
    pieces: Vec<Piece>,
    /// What is text, until something that is not.
    plain: String,
}

impl Found {
    fn read(&mut self, text: &str) {
        for part in parts(text) {
            match part {
                Part::Plain(text) => self.plain.push_str(text),
                Part::Escaped => self.plain.push_str(START),
                // It can have variables too. Each one that is in another is shorter.
                Part::Tag {
                    value: Value::Text(says),
                    ..
                } => self.read(&says),
                Part::Tag {
                    value: Value::Name(name),
                    ..
                } => {
                    self.say();
                    self.pieces.push(Piece::Name(name.to_owned()));
                }
                Part::Tag {
                    inside,
                    value: Value::Function(name),
                } => {
                    self.say();
                    let short: String = name.chars().take(30).collect();
                    // Only its name is told: what it is given can be a secret.
                    let shown = for_people(&format!("{START} {short}(…) {END}"));
                    let (called, whole) = (short, inside.trim().to_owned());
                    self.pieces.push(if KEPT.contains(&name) {
                        Piece::Kept {
                            called,
                            shown,
                            whole,
                        }
                    } else {
                        Piece::Worked {
                            called,
                            shown,
                            whole,
                        }
                    });
                }
            }
        }
    }

    fn say(&mut self) {
        let plain = std::mem::take(&mut self.plain);
        self.pieces.extend(Piece::of_text(&plain));
    }
}

/// Whether all that `text` is worth is a secret that is not here.
pub(super) fn is_kept(text: &str) -> bool {
    matches!(pieces(text.trim()).as_slice(), [Piece::Kept { .. }])
}

/// What is in the place of a tag while a JSON is read. Nobody writes it.
const MARK: char = '\u{e000}';

/// A JSON as it is sent: with neither its comments nor its last commas, unless it is none
/// without them.
pub(super) fn json(text: &str) -> String {
    if text.contains(MARK) {
        return text.to_owned();
    }
    let mut tags = Vec::new();
    let mut marked = String::with_capacity(text.len());
    for part in parts(text) {
        match part {
            Part::Plain(text) => marked.push_str(text),
            Part::Escaped => {
                tags.push(format!("\\{START}"));
                marked.push(MARK);
            }
            Part::Tag { inside, .. } => {
                tags.push(format!("{START}{inside}{END}"));
                marked.push(MARK);
            }
        }
    }
    // One that is in a comment goes with it.
    let mut kept = String::with_capacity(marked.len());
    for (n, between) in marked.split(MARK).enumerate() {
        if n > 0 {
            kept.push(MARK);
            kept.push_str(&(n - 1).to_string());
            kept.push(MARK);
        }
        kept.push_str(between);
    }
    let sent = without_last_commas(&without_comments(&kept));
    let mut now = String::with_capacity(text.len());
    let mut as_json = String::with_capacity(text.len());
    for (n, part) in sent.split(MARK).enumerate() {
        let tag = part.parse::<usize>().ok().and_then(|own| tags.get(own));
        match tag.filter(|_| n % 2 == 1) {
            Some(tag) => {
                now.push_str(tag);
                // A number is one there, and in a string too.
                as_json.push('1');
            }
            None => {
                now.push_str(part);
                as_json.push_str(part);
            }
        }
    }
    if serde_json::from_str::<IgnoredAny>(&as_json).is_ok() {
        now
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(says: &str) -> Piece {
        Piece::Text(says.to_owned())
    }

    fn name(says: &str) -> Piece {
        Piece::Name(says.to_owned())
    }

    #[test]
    fn a_text_is_its_variables_and_what_is_between_them() {
        for (written, expected) in [
            ("", vec![]),
            ("plain $ {[ a ]}", vec![text("plain $ {[ a ]}")]),
            ("${[ host ]}", vec![name("host")]),
            ("${[host]}/v1", vec![name("host"), text("/v1")]),
            ("${[ a.b-c ]}${[ _d ]}", vec![name("a.b-c"), name("_d")]),
            // What is a text is one, with the variables that it has.
            ("a${[ 'b c' ]}d", vec![text("ab cd")]),
            (
                "${[ 'it\\'s ]} ${[ a ]}' ]}",
                vec![text("it's ]} "), name("a")],
            ),
            ("${[ b64'aG9sYQ' ]}", vec![text("hola")]),
            ("${[ true ]}${[ null ]}", vec![text("true")]),
            // Neither of these starts a tag.
            ("\\${[ a ]}", vec![text("${[ a ]}")]),
            ("\\\\${[ a ]}", vec![text("\\\\"), name("a")]),
            ("${[ a", vec![text("${[ a")]),
            ("${[ -a ]}", vec![text("${[ -a ]}")]),
            ("${[ a b ]}", vec![text("${[ a b ]}")]),
            ("${[ 'a ]}", vec![text("${[ 'a ]}")]),
            ("${[ a(b=) ]}", vec![text("${[ a(b=) ]}")]),
            ("${[ b64'%' ]}", vec![text("${[ b64'%' ]}")]),
            // Two braces are text there, and here they would start a variable.
            ("{{a}}", vec![Piece::Braces, text("a}}")]),
            ("{${[ '{' ]}{", vec![Piece::Braces, text("{")]),
        ] {
            assert_eq!(pieces(written), expected, "{written}");
        }
    }

    #[test]
    fn what_is_worked_out_is_named_with_nothing_of_what_it_is_given() {
        for (written, called, is_kept) in [
            ("${[ uuid.v4() ]}", "uuid.v4", false),
            (
                "${[ hash.md5( input='hunter2 ]}', b = c ) ]}",
                "hash.md5",
                false,
            ),
            ("${[ a(b=c(d='hunter2'), e=true) ]}", "a", false),
            ("${[ secure(value='hunter2') ]}", "secure", true),
            ("${[ prompt.text(label='hunter2') ]}", "prompt.text", true),
        ] {
            let found = pieces(written);
            let [
                Piece::Worked {
                    called: is, shown, ..
                }
                | Piece::Kept {
                    called: is, shown, ..
                },
            ] = found.as_slice()
            else {
                panic!("{written}: {found:?}");
            };
            assert_eq!(is, called);
            assert_eq!(shown, &format!("${{[ {called}(…) ]}}"));
            assert_eq!(super::is_kept(written), is_kept);
        }
    }

    #[test]
    fn a_json_keeps_its_tags() {
        for (written, sent) in [
            ("{\"a\": ${[ a ]}, } // ${[ b ]}", "{\"a\": ${[ a ]} } "),
            (
                "{\"a\": \"//${[ f(x='//') ]}\", /* no */ \"b\": \"\\${[\",}",
                "{\"a\": \"//${[ f(x='//') ]}\",  \"b\": \"\\${[\"}",
            ),
            // It is none: it is sent as it is.
            ("see // this", "see // this"),
            ("{\"a\": 1,, // x\n}", "{\"a\": 1,, // x\n}"),
        ] {
            assert_eq!(json(written), sent);
        }
    }

    #[test]
    fn a_hostile_text_is_read_once() {
        let deep = format!(
            "${{[ {}'x'{} ]}}",
            "a(b=".repeat(200_000),
            ")".repeat(200_000)
        );
        assert_eq!(pieces(&deep).len(), 1);
        for one in [
            "${[ '",
            "${[ a(b='",
            "${[ a(b=",
            "${[ a(b='',",
            "${[ ",
            "\\${[",
            "\\",
            "$",
            ",b='${[a(b='",
            ",c='',b='${[a(b='',",
        ] {
            let started = std::time::Instant::now();
            let _ = pieces(&one.repeat(300_000));
            assert!(started.elapsed().as_secs() < 20, "{one}");
        }
    }
}
