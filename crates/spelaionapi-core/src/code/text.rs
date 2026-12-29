//! A text as each language writes it. Whatever it says, it can neither end its quotes, nor start
//! a value inside them, nor be read as something else by a person: what is not drawn is written
//! by its number.

use crate::collections::around_variables;
use crate::trust::visible;

/// Whose quotes they are.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Quotes {
    Python,
    JavaScript,
    Go,
    Java,
    CSharp,
    Php,
    Ruby,
    Kotlin,
    Swift,
    C,
    Rust,
    Dart,
    R,
}

/// `text` between quotes, in one line.
pub(super) fn quoted(text: &str, of: Quotes) -> String {
    // Where both are the same, the one that a JSON does not fill with `\`.
    let has_both = matches!(of, Quotes::Python | Quotes::JavaScript);
    let quote = if has_both && text.contains('"') && !text.contains('\'') {
        '\''
    } else {
        '"'
    };
    let mut written = String::with_capacity(text.len() + 2);
    written.push(quote);
    for c in text.chars() {
        match c {
            '\\' => written.push_str("\\\\"),
            '\n' => written.push_str("\\n"),
            '\r' => written.push_str("\\r"),
            '\t' => written.push_str("\\t"),
            c if c == quote => {
                written.push('\\');
                written.push(c);
            }
            // A variable, inside double quotes.
            '$' if matches!(of, Quotes::Php | Quotes::Kotlin | Quotes::Dart) => {
                written.push_str("\\$")
            }
            '#' if of == Quotes::Ruby => written.push_str("\\#"),
            // Two of them and a letter are another sign in old ones.
            '?' if of == Quotes::C => written.push_str("\\?"),
            ' '..='~' => written.push(c),
            c if stays(c) => written.push(c),
            c => written.push_str(&by_its_number(c, of)),
        }
    }
    written.push(quote);
    written
}

/// Whether `c`, which is not ASCII, is written as it is: a person sees it.
fn stays(c: char) -> bool {
    let text = c.to_string();
    !c.is_control() && !c.is_whitespace() && visible(&text, false) == text
}

fn by_its_number(c: char, of: Quotes) -> String {
    let number = u32::from(c);
    match of {
        Quotes::Python | Quotes::Go | Quotes::CSharp if number > 0xffff => {
            format!("\\U{number:08x}")
        }
        Quotes::Python | Quotes::Go | Quotes::CSharp => format!("\\u{number:04x}"),
        // Each half by its own.
        Quotes::Java | Quotes::JavaScript | Quotes::Kotlin => {
            let halves = c.encode_utf16(&mut [0; 2]).to_vec();
            halves.iter().map(|half| format!("\\u{half:04x}")).collect()
        }
        // With a small one it takes four digits.
        Quotes::R if number > 0xffff => format!("\\U{{{number:x}}}"),
        Quotes::Php | Quotes::Ruby | Quotes::Swift | Quotes::Rust | Quotes::Dart | Quotes::R => {
            format!("\\u{{{number:x}}}")
        }
        // By its bytes, of three digits: with fewer, the next letter could be one more.
        Quotes::C => {
            let bytes = c.encode_utf8(&mut [0; 4]).as_bytes().to_vec();
            bytes.iter().map(|byte| format!("\\{byte:03o}")).collect()
        }
    }
}

/// Whether Go can have `text` between its raw quotes, where nothing is escaped: it has none of
/// them, nothing that is not drawn, and something that would be escaped in the others.
fn can_be_raw(text: &str) -> bool {
    let is_plain = |c: char| c != '`' && (matches!(c, '\n' | '\t' | ' '..='~') || stays(c));
    text.contains(['\n', '"', '\\']) && text.chars().all(is_plain)
}

/// What Java and Kotlin take in one text between quotes, in bytes. The others take what they are given.
const LONGEST: usize = 60_000;

/// `text` in its lines, so that a body can be read: each one between quotes, `depth` levels in,
/// and joined as the language does. One of a line stays in it.
pub(super) fn in_lines(text: &str, of: Quotes, depth: usize) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let is_too_long =
        |line: &&str| matches!(of, Quotes::Java | Quotes::Kotlin) && line.len() > LONGEST;
    if lines.iter().any(is_too_long) {
        return joined(&pieces(text), "", of, depth);
    }
    if of == Quotes::Go && can_be_raw(text) {
        return format!("`{text}`");
    }
    if lines.len() == 1 {
        return quoted(text, of);
    }
    joined(&lines, "\n", of, depth)
}

/// `text` in pieces that Java can take.
fn pieces(text: &str) -> Vec<&str> {
    let mut all = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut end = rest.len().min(LONGEST);
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let (piece, after) = rest.split_at(end);
        all.push(piece);
        rest = after;
    }
    all
}

fn joined(lines: &[&str], with: &str, of: Quotes, depth: usize) -> String {
    let one = match of {
        Quotes::Go => "\t",
        Quotes::Ruby | Quotes::JavaScript | Quotes::Dart | Quotes::R => "  ",
        Quotes::Python
        | Quotes::Java
        | Quotes::CSharp
        | Quotes::Php
        | Quotes::Kotlin
        | Quotes::Swift
        | Quotes::C
        | Quotes::Rust => "    ",
    };
    let (outside, inside) = (one.repeat(depth), one.repeat(depth + 1));
    if of == Quotes::C {
        // One after another they are one text.
        let last = lines.len().saturating_sub(1);
        let whole = |(at, line): (usize, &&str)| {
            let line = quoted(&format!("{line}{}", if at == last { "" } else { with }), of);
            format!("{inside}{line}")
        };
        let written: Vec<String> = lines.iter().enumerate().map(whole).collect();
        return format!("\n{}", written.join("\n"));
    }
    let written: Vec<String> = lines
        .iter()
        .map(|line| format!("{inside}{}", quoted(line, of)))
        .collect();
    let written = written.join(",\n");
    let with = quoted(with, of);
    match of {
        Quotes::Python => format!("{with}.join([\n{written},\n{outside}])"),
        Quotes::JavaScript | Quotes::Ruby => {
            format!("[\n{written},\n{outside}].join({with})")
        }
        Quotes::Go => {
            format!("strings.Join([]string{{\n{written},\n{outside}}}, {with})")
        }
        Quotes::Java => format!("String.join({with},\n{written})"),
        Quotes::CSharp => format!("string.Join({with},\n{written})"),
        Quotes::Kotlin => format!("listOf(\n{written},\n{outside}).joinToString({with})"),
        Quotes::Dart => format!("[\n{written},\n{outside}].join({with})"),
        Quotes::R => format!("paste(\n{written},\n{inside}sep = {with}\n{outside})"),
        Quotes::Swift => format!("[\n{written},\n{outside}].joined(separator: {with})"),
        Quotes::Rust => format!("[\n{written},\n{outside}]\n{outside}.join({with})"),
        // It has gone already.
        Quotes::C => written,
        Quotes::Php => format!("implode({with}, [\n{written},\n{outside}])"),
    }
}

/// `address` for a language that refuses the characters that are not of one, though they arrive
/// as they are from others. A variable stays, to be filled.
pub(super) fn strict_address(address: &str) -> String {
    // The brackets of an IPv6 are its server's.
    let server = address.find("://").map_or(0, |at| at + 3);
    let end = address[server..].find(['/', '?']);
    let (server, rest) = address.split_at(end.map_or(address.len(), |at| server + at));
    let encoded = around_variables(rest, |text| {
        let mut written = String::with_capacity(text.len());
        for c in text.chars() {
            match c {
                '{' | '}' | '[' | ']' | '|' | '^' | '`' | '"' | '<' | '>' | '\\' | ' ' => {
                    written.push_str(&format!("%{:02X}", u32::from(c)));
                }
                c => written.push(c),
            }
        }
        written
    });
    format!("{server}{encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Quotes; 11] = [
        Quotes::Python,
        Quotes::JavaScript,
        Quotes::Go,
        Quotes::Java,
        Quotes::CSharp,
        Quotes::Php,
        Quotes::Ruby,
        Quotes::Kotlin,
        Quotes::Swift,
        Quotes::C,
        Quotes::Rust,
    ];

    #[test]
    fn nothing_ends_its_quotes_nor_is_hidden_in_them() {
        let nasty = "\"; ' ` \\ \\\" \\u0022 ${a} #{b} $c #$d ??/ */ //\r\n\0\u{7}\u{85}\u{2028}\u{202e}\u{200b}\u{feff}\u{e0041}";
        for of in ALL {
            let written = quoted(nasty, of);
            let quote = written.chars().next().unwrap();
            assert!(written.ends_with(quote));
            let mut inside = written[1..written.len() - 1].chars();
            while let Some(c) = inside.next() {
                assert!((' '..='~').contains(&c), "{written}");
                assert_ne!(c, quote, "{written}");
                if c == '\\' {
                    inside.next().unwrap();
                }
            }
        }
        for (of, start) in [
            (Quotes::Php, "$"),
            (Quotes::Kotlin, "$"),
            (Quotes::Ruby, "#"),
            (Quotes::C, "?"),
        ] {
            let written = quoted(nasty, of);
            let bare = written.matches(start).count();
            assert_eq!(written.matches(&format!("\\{start}")).count(), bare);
        }
    }

    #[test]
    fn what_is_drawn_stays_as_it_is() {
        for of in ALL {
            assert_eq!(quoted("ñ 日本 €", of), "\"ñ 日本 €\"");
        }
        assert_eq!(quoted("{\"a\": 1}", Quotes::Python), "'{\"a\": 1}'");
        assert_eq!(quoted("\"it's\"", Quotes::Python), "\"\\\"it's\\\"\"");
    }

    #[test]
    fn go_has_a_text_as_it_is_only_when_it_can_be_read_so() {
        let raw = |text: &str| in_lines(text, Quotes::Go, 0).starts_with('`');
        assert!(raw("{\n\t\"a\": \"ñ\"\n}"));
        for text in ["a", "\"`\"", "\"\r\n", "\"\0", "\"\u{202e}"] {
            assert!(!raw(text), "{text:?}");
        }
    }

    #[test]
    fn a_text_longer_than_java_takes_goes_in_pieces() {
        let long = "ñ".repeat(LONGEST);
        let written = in_lines(&long, Quotes::Java, 0);
        assert!(written.lines().all(|line| line.len() < 65_000));
        assert_eq!(written.matches('ñ').count(), LONGEST);
    }

    #[test]
    fn an_address_is_made_strict_around_its_variables() {
        assert_eq!(
            strict_address("https://{{host}}/{id}?a=[{x}|y]"),
            "https://{{host}}/%7Bid%7D?a=%5B%7Bx%7D%7Cy%5D"
        );
        assert_eq!(
            strict_address("http://[::1]:80/[a]"),
            "http://[::1]:80/%5Ba%5D"
        );
        assert_eq!(strict_address("{{base}}"), "{{base}}");
    }
}
