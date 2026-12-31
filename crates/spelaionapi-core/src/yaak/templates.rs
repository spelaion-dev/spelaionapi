//! What is written between `${[` and `]}` in a text of Yaak's: a variable, a text, or a function
//! that is worked out when it is sent.

use base64::Engine as _;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use serde::de::IgnoredAny;

use crate::importing::{Piece, Used, without_comments, without_last_commas};
use crate::postman::for_people;
use crate::secrets::is_secret_name;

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

/// The stretches of a text, one at a time: all of them take much more than what they are of.
struct Parts<'a> {
    text: &'a str,
    /// Where what is not in a stretch yet starts, and where what is not read yet does.
    plain: usize,
    at: usize,
    /// The one that is after what was given last.
    next: Option<Part<'a>>,
}

fn parts(text: &str) -> Parts<'_> {
    Parts {
        text,
        plain: 0,
        at: 0,
        next: None,
    }
}

impl<'a> Iterator for Parts<'a> {
    type Item = Part<'a>;

    fn next(&mut self) -> Option<Part<'a>> {
        if let Some(next) = self.next.take() {
            return Some(next);
        }
        let text = self.text;
        while let Some(len) = text[self.at..].find(['\\', '$']) {
            self.at += len;
            let rest = &text[self.at..];
            let (part, len) = if rest.starts_with("\\\\") {
                // The second one is not before a `${[`.
                self.at += 2;
                continue;
            } else if rest.starts_with("\\${[") {
                (Part::Escaped, 1 + START.len())
            } else if let Some(after) = rest.strip_prefix(START)
                && let Some((value, len)) = tag(after, None)
            {
                let inside = &after[..len];
                let whole = START.len() + len + END.len();
                (Part::Tag { inside, value }, whole)
            } else {
                self.at += 1;
                continue;
            };
            let plain = &text[self.plain..self.at];
            self.at += len;
            self.plain = self.at;
            if plain.is_empty() {
                return Some(part);
            }
            self.next = Some(part);
            return Some(Part::Plain(plain));
        }
        let plain = &text[self.plain..];
        self.at = text.len();
        self.plain = self.at;
        (!plain.is_empty()).then_some(Part::Plain(plain))
    }
}

/// What `text`, which is after a `${[`, says until its `]}`, and where that is. `None` when it is
/// no tag: then it is text.
///
/// A function can have others in it, and no depth of them is too much: they are only gone over.
///
/// `given` gets each value that a function in it is given, and whether it is as a secret.
fn tag<'a>(text: &'a str, mut given: Given<'_, 'a>) -> Option<(Value<'a>, usize)> {
    let mut first = None;
    let mut rest = text;
    // The functions that are not closed, each with whether what it gives is a secret.
    let mut open: Vec<bool> = Vec::new();
    let mut is_secret = false;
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
                open.push(is_secret);
                let name;
                (name, rest) = argument(rest)?;
                is_secret |= given.is_some() && is_secret_name(name);
                continue;
            }
        } else if let Some((says, after)) = string(rest) {
            if first.is_none() {
                first = Some(Value::Text(says?));
            } else if let (Some(given), Some(says)) = (&mut given, says) {
                given(Value::Text(says), is_secret);
            }
            rest = after;
        } else {
            let name = identifier(rest)?;
            let value = match name {
                "true" | "false" => Value::Text(name.to_owned()),
                "null" => Value::Text(String::new()),
                _ => Value::Name(name),
            };
            if first.is_none() {
                first = Some(value);
            } else if let Some(given) = &mut given {
                given(value, is_secret);
            }
            rest = &rest[name.len()..];
        }
        // What is after it.
        loop {
            rest = rest.trim_start();
            let Some(of_function) = open.last().copied() else {
                return rest
                    .starts_with(END)
                    .then(|| first.map(|value| (value, text.len() - rest.len())))?;
            };
            if let Some(after) = rest.strip_prefix(')') {
                open.pop();
                rest = after;
            } else {
                let name;
                (name, rest) = argument(rest.strip_prefix(',')?)?;
                is_secret = of_function || given.is_some() && is_secret_name(name);
                break;
            }
        }
    }
}

/// Who is told of each value that a function is given.
type Given<'f, 'a> = Option<&'f mut dyn FnMut(Value<'a>, bool)>;

/// The variables that the function `inside`, which is all of a tag, is given, also in its texts.
fn uses(inside: &str) -> Vec<Used> {
    let whole = format!("{inside}{END}");
    let mut found = Vec::new();
    let mut add = |value: Value<'_>, is_secret: bool| match value {
        Value::Name(name) => found.push(Used {
            name: name.to_owned(),
            is_secret,
        }),
        // Each text that is in another is shorter.
        Value::Text(says) => found.extend(pieces(&says).into_iter().flat_map(|piece| {
            let uses = match piece {
                Piece::Name(name) => vec![Used { name, is_secret }],
                Piece::Worked { uses, .. } | Piece::Kept { uses, .. } => uses,
                Piece::Text(_) | Piece::MadeUp { .. } | Piece::Braces => Vec::new(),
            };
            uses.into_iter().map(move |one| Used {
                is_secret: one.is_secret || is_secret,
                ..one
            })
        })),
        Value::Function(_) => {}
    };
    tag(&whole, Some(&mut add));
    found
}

/// The name of an argument, and what is after it.
fn argument(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start();
    let name = identifier(text)?;
    let after = text[name.len()..].trim_start();
    Some((name, after.strip_prefix('=').unwrap_or(after)))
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
                    let uses = uses(inside);
                    self.pieces.push(if KEPT.contains(&name) {
                        Piece::Kept {
                            called,
                            shown,
                            whole,
                            uses,
                        }
                    } else {
                        Piece::Worked {
                            called,
                            shown,
                            whole,
                            uses,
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

/// Whether all that `text` is worth is a secret that is not here. It is asked before anything is
/// counted, so it keeps nothing of what it reads.
pub(super) fn is_kept(text: &str) -> bool {
    only_kept(parts(text.trim())) == Some(1)
}

/// How many secrets that are not here `parts` are. `None` as soon as there is anything else, or
/// more than one.
fn only_kept<'a>(parts: impl Iterator<Item = Part<'a>>) -> Option<usize> {
    let mut found = 0;
    for part in parts {
        found += match part {
            Part::Tag {
                value: Value::Function(name),
                ..
            } if KEPT.contains(&name) => 1,
            // It can be nothing, or have one in it.
            Part::Tag {
                value: Value::Text(says),
                ..
            } => only_kept(self::parts(&says))?,
            Part::Tag {
                value: Value::Function(_) | Value::Name(_),
                ..
            }
            | Part::Escaped
            | Part::Plain(_) => return None,
        };
        if found > 1 {
            return None;
        }
    }
    Some(found)
}

/// What is in the place of a tag while a JSON or an address is read. Nobody writes it.
const MARK: char = '\u{e000}';

/// `text` as much as it is known before it is sent: with its own texts, and with what each
/// variable and each function is between two marks. None of those has in it what an address is
/// split at, so one can be split.
pub(super) fn known(text: &str) -> String {
    let mut now = String::with_capacity(text.len());
    add_known(text, &mut now);
    now
}

fn add_known(text: &str, now: &mut String) {
    for part in parts(text) {
        let inside = match part {
            Part::Plain(text) => {
                now.push_str(text);
                continue;
            }
            Part::Escaped => {
                now.push_str(START);
                continue;
            }
            Part::Tag {
                value: Value::Text(says),
                ..
            } => {
                add_known(&says, now);
                continue;
            }
            Part::Tag { inside, .. } => inside.trim(),
        };
        let splits = |c: char| matches!(c, '/' | '?' | '#' | '&' | '=' | ':' | '+' | '%');
        now.push(MARK);
        now.extend(inside.chars().map(|c| if splits(c) { '_' } else { c }));
        now.push(MARK);
    }
}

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

    /// It is asked of each variable before anything of it is counted.
    #[test]
    fn what_is_kept_is_known_from_its_start() {
        for (written, expected) in [
            ("", false),
            ("a", false),
            ("${[ a ]}", false),
            ("\\${[", false),
            ("${[ secure() ]}", true),
            ("${[ '' ]}${[ secure() ]}${[ null ]}", true),
            ("${[ '${[ secure() ]}' ]}", true),
            ("${[ secure() ]} ", true),
            ("${[ secure() ]} a", false),
            ("${[ secure() ]}${[ secure() ]}", false),
            ("${[ secure() ]}${[ uuid.v4() ]}", false),
            ("${[ '${[ secure() ]}' ]}${[ secure() ]}", false),
        ] {
            assert_eq!(is_kept(written), expected, "{written}");
            let all = pieces(written.trim());
            let is_one = matches!(all.as_slice(), [Piece::Kept { .. }]);
            assert_eq!(is_one, expected, "{written}");
        }
        for one in ["{{a", "${[ a ]}", "\\${[", "${[ secure() ]}", "${[ f() ]}"] {
            let text = one.repeat(100_000);
            let mut read = 0;
            let is_kept = only_kept(parts(&text).inspect(|_| read += 1));
            assert_eq!(is_kept, None, "{one}");
            assert!(read <= 2, "{one}: {read}");
        }
    }

    #[test]
    fn an_address_is_known_with_nothing_that_it_is_not_split_at() {
        for (written, expected) in [
            ("http://a/?b=${[ 'c&d' ]}", "http://a/?b=c&d"),
            ("${[ a.b ]}/x", "\u{e000}a.b\u{e000}/x"),
            ("${[ '${[a]}' ]}${[ null ]}", "\u{e000}a\u{e000}"),
            ("${[ f(a='?b=1') ]}", "\u{e000}f(a_'_b_1')\u{e000}"),
            ("\\${[ a ]}", "${[ a ]}"),
        ] {
            assert_eq!(known(written), expected, "{written}");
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
