//! What is written between braces in a text of Insomnia's: a variable (`{{ _.host }}`), or
//! something that is worked out when it is sent (`{% uuid %}`, `{{ a | upper }}`).

use crate::importing::{INSIDE, Piece, Used};

/// `name` as a part of a variable's: what separates two of them is in none.
pub(super) fn part_of_name(name: &str) -> String {
    name.replace(INSIDE, "_")
}

pub(super) fn pieces(text: &str) -> Vec<Piece> {
    let mut found = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    // A kind that ends nowhere starts nothing: it is not looked for again.
    let mut endless: Vec<&str> = Vec::new();
    // Nor is a quote that is never closed.
    let mut has_quotes = true;
    while let Some(at) = rest.find('{') {
        plain.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = match rest.as_bytes().get(1) {
            Some(b'{') => "}}",
            Some(b'%') => "%}",
            Some(b'#') => "#}",
            Some(_) | None => {
                plain.push('{');
                rest = &rest[1..];
                continue;
            }
        };
        let len = if endless.contains(&end) {
            None
        } else {
            end_of(&rest[2..], end, &mut has_quotes)
        };
        let Some(len) = len else {
            endless.push(end);
            plain.push('{');
            rest = &rest[1..];
            continue;
        };
        let inside = &rest[2..2 + len];
        rest = &rest[2 + len + 2..];
        let inside = inside.strip_prefix('-').unwrap_or(inside);
        let inside = inside.strip_suffix('-').unwrap_or(inside).trim();
        let piece = match end {
            "#}" => continue,
            "%}" => tag(inside),
            _ => variable(inside).map_or_else(
                || Piece::Worked {
                    called: "expression".to_owned(),
                    shown: "{{ … }}".to_owned(),
                    whole: inside.to_owned(),
                    uses: uses(inside),
                },
                Piece::Name,
            ),
        };
        if !plain.is_empty() {
            found.push(Piece::Text(std::mem::take(&mut plain)));
        }
        found.push(piece);
    }
    plain.push_str(rest);
    if !plain.is_empty() {
        found.push(Piece::Text(plain));
    }
    found
}

/// Where `end` is in `text`: not between quotes, unless they are never closed. Then `has_quotes`
/// is no more, or each one would be looked for until the end.
fn end_of(text: &str, end: &str, has_quotes: &mut bool) -> Option<usize> {
    if !*has_quotes {
        return text.find(end);
    }
    let mut quote = None;
    let mut is_escaped = false;
    for (at, letter) in text.char_indices() {
        match quote {
            Some(_) if is_escaped => is_escaped = false,
            Some(_) if letter == '\\' => is_escaped = true,
            Some(own) if letter == own => quote = None,
            Some(_) => {}
            None if text[at..].starts_with(end) => return Some(at),
            None if matches!(letter, '"' | '\'') && end != "#}" => quote = Some(letter),
            None => {}
        }
    }
    *has_quotes = quote.is_none();
    text.find(end)
}

/// What the tag `inside` is here, when it is made up in the same way.
fn made_up(inside: &str) -> Option<&'static str> {
    let is_space = |c: char| c.is_whitespace() || c == ',';
    let words: Vec<&str> = inside
        .split(is_space)
        .filter(|one| !one.is_empty())
        .collect();
    let (name, given) = words.split_first()?;
    // A format of its own is the second one, and is empty when there is none.
    let given: Vec<&str> = given
        .iter()
        .map(|one| one.trim_matches(['"', '\'']))
        .collect();
    match (*name, given.as_slice()) {
        ("uuid", [] | ["v4"]) => Some("$guid"),
        ("now", [] | ["iso-8601"] | ["iso-8601", ""]) => Some("$isoTimestamp"),
        ("now", ["unix"] | ["unix", ""]) => Some("$timestamp"),
        _ => None,
    }
}

/// Only its name is told: what a tag is given can be a secret.
fn tag(inside: &str) -> Piece {
    let is_of_a_name = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let name: String = inside.chars().take_while(is_of_a_name).take(30).collect();
    let shown = format!("{{% {name} … %}}");
    if let Some(name) = made_up(inside) {
        return Piece::MadeUp {
            name: name.to_owned(),
            shown,
        };
    }
    Piece::Worked {
        called: if name.is_empty() { "tag" } else { &name }.to_owned(),
        shown,
        whole: format!("% {inside}"),
        uses: uses(&inside[name.len()..]),
    }
}

/// The variables that are in `inside`, which is worked out, and in its texts. It can have the name
/// of something that is no variable: that one has no value.
fn uses(inside: &str) -> Vec<Used> {
    let mut found = Vec::new();
    let mut rest = inside;
    // A quote that ends nowhere starts nothing: it is not looked for again.
    let mut endless: Vec<char> = Vec::new();
    while let Some(letter) = rest.chars().next() {
        if matches!(letter, '"' | '\'') && !endless.contains(&letter) {
            let Some((says, after)) = string(&rest[1..], letter) else {
                endless.push(letter);
                continue;
            };
            rest = after;
            // Each text that is in another is shorter.
            for piece in pieces(&says) {
                match piece {
                    Piece::Name(name) => found.push(name),
                    Piece::Worked { uses, .. } | Piece::Kept { uses, .. } => {
                        found.extend(uses.into_iter().map(|one| one.name));
                    }
                    Piece::Text(_) | Piece::MadeUp { .. } | Piece::Braces => {}
                }
            }
        } else if let Some((name, after)) = path(rest) {
            found.extend(name);
            rest = after;
        } else {
            // A number, or a name that is not one.
            let word = rest.find(|c: char| !can_be_in_a_name(c));
            let len = word.unwrap_or(rest.len()).max(letter.len_utf8());
            rest = &rest[len..];
        }
    }
    let one = |name| Used {
        name,
        is_secret: false,
    };
    found.into_iter().map(one).collect()
}

/// What `text` says until `quote`, and what is after it.
fn string(text: &str, quote: char) -> Option<(String, &str)> {
    let mut says = String::new();
    let mut letters = text.char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '\\' => says.push(letters.next()?.1),
            _ if letter == quote => return Some((says, &text[at + 1..])),
            _ => says.push(letter),
        }
    }
    None
}

/// `_.a.b`, `a.b`, `_['a']["b"]` and `a[0]`: the name that each is. `None` for all else.
fn variable(inside: &str) -> Option<String> {
    let (name, after) = path(inside)?;
    name.filter(|_| after.is_empty())
}

/// The same, of what `text` starts with, and what is after it. It is no name when it is only `_`.
fn path(text: &str) -> Option<(Option<String>, &str)> {
    let mut names = Vec::new();
    let mut rest = text;
    let first = identifier(rest)?;
    rest = rest[first.len()..].trim_start();
    if first != "_" {
        names.push(first.to_owned());
    }
    while rest.starts_with(['.', '[']) {
        if let Some(after) = rest.strip_prefix('.') {
            let after = after.trim_start();
            let name = identifier(after)?;
            names.push(name.to_owned());
            rest = after[name.len()..].trim_start();
            continue;
        }
        let after = rest.strip_prefix('[')?.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (name, after) = match quote {
            Some(quote) => after[1..].split_once(quote)?,
            None => after.split_at(after.find(']')?),
        };
        let is_a_place = !name.is_empty() && name.trim().bytes().all(|b| b.is_ascii_digit());
        if name.contains('\\') || (quote.is_none() && !is_a_place) {
            return None;
        }
        let name = if quote.is_none() { name.trim() } else { name };
        names.push(part_of_name(name));
        rest = after.trim_start().strip_prefix(']')?.trim_start();
    }
    let name = (!names.is_empty()).then(|| names.join(&INSIDE.to_string()));
    Some((name, rest))
}

fn can_be_in_a_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

fn identifier(text: &str) -> Option<&str> {
    let len = text.find(|c: char| !can_be_in_a_name(c));
    let len = len.unwrap_or(text.len());
    let starts_well = text.starts_with(|c: char| !c.is_ascii_digit());
    (len > 0 && starts_well).then(|| &text[..len])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(parts: &[&str]) -> Piece {
        Piece::Name(parts.join(&INSIDE.to_string()))
    }

    #[test]
    fn a_variable_is_read_however_it_is_written() {
        for (text, parts) in [
            ("{{ _.host }}", vec!["host"]),
            ("{{host}}", vec!["host"]),
            ("{{- _.a.b -}}", vec!["a", "b"]),
            ("{{ _['a-b'] }}", vec!["a-b"]),
            ("{{ _[\"a }} b\"].c }}", vec!["a }} b", "c"]),
            ("{{ _.list[0].name }}", vec!["list", "0", "name"]),
            ("{{ _.año }}", vec!["año"]),
        ] {
            assert_eq!(pieces(text), vec![name(&parts)], "{text}");
        }
        let text = Piece::Text("https://".to_owned());
        let path = Piece::Text("/v1".to_owned());
        assert_eq!(
            pieces("https://{{ _.host }}/v1"),
            vec![text, name(&["host"]), path]
        );
    }

    #[test]
    fn what_is_worked_out_is_named_with_nothing_of_what_it_is_given() {
        for (text, called, shown) in [
            ("{% uuid 'v1' %}", "uuid", "{% uuid … %}"),
            ("{% uuids %}", "uuids", "{% uuids … %}"),
            ("{% now 'millis', '' %}", "now", "{% now … %}"),
            ("{% now 'custom', 'yyyy' %}", "now", "{% now … %}"),
            ("{% now 'iso-8601', 'yyyy' %}", "now", "{% now … %}"),
            (
                "{% base64 'encode', 'normal', 'hunter2 %} {{' %}",
                "base64",
                "{% base64 … %}",
            ),
            ("{{ _.a | upper }}", "expression", "{{ … }}"),
            ("{{ _.a-b }}", "expression", "{{ … }}"),
            ("{{ 'hunter2' }}", "expression", "{{ … }}"),
            ("{{ _ }}", "expression", "{{ … }}"),
            ("{{}}", "expression", "{{ … }}"),
            ("{{ it's }}", "expression", "{{ … }}"),
        ] {
            let found = pieces(text);
            let [
                Piece::Worked {
                    called: is,
                    shown: says,
                    ..
                },
            ] = found.as_slice()
            else {
                panic!("{text}: {found:?}");
            };
            assert_eq!((is.as_str(), says.as_str()), (called, shown), "{text}");
        }
    }

    #[test]
    fn what_is_made_up_here_too_is_called_as_here() {
        for (text, called) in [
            ("{% uuid 'v4' %}", "$guid"),
            ("{%- uuid \"v4\" -%}", "$guid"),
            ("{% uuid %}", "$guid"),
            ("{% now 'iso-8601', '' %}", "$isoTimestamp"),
            ("{% now 'iso-8601' %}", "$isoTimestamp"),
            ("{%now%}", "$isoTimestamp"),
            ("{% now 'unix', '' %}", "$timestamp"),
        ] {
            let found = pieces(text);
            let [Piece::MadeUp { name, .. }] = found.as_slice() else {
                panic!("{text}: {found:?}");
            };
            assert_eq!(*name, called, "{text}");
            assert!(crate::made_up::is_one(name));
        }
    }

    #[test]
    fn what_starts_nothing_is_text() {
        for text in [
            "",
            "{",
            "{ a }",
            "{\"a\": {}}",
            "{{ a",
            "{% a",
            "{# a",
            "}}",
        ] {
            let expected = if text.is_empty() {
                vec![]
            } else {
                vec![Piece::Text(text.to_owned())]
            };
            assert_eq!(pieces(text), expected, "{text}");
        }
        let one = Piece::Text("ab".to_owned());
        assert_eq!(pieces("a{# it's a note #}b"), vec![one]);
        // Each one looks for its end once: this ends.
        assert_eq!(pieces(&"{{{%{#".repeat(200_000)).len(), 1);
    }
}
