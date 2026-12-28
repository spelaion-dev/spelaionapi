//! What a person reads of a review: all that a text has, whoever wrote it.

use std::ops::Range;
use std::str::CharIndices;

use spelaion_files::is_hidden_char;

use super::{Change, Said};
use crate::secrets::{Kind, server_in, server_read_in};

/// What is in the place of who sends to a server. It is ours, and no letter of the server.
const HIDDEN_USER: &str = "•••@";

impl Change {
    /// What it said and what it says, for a person to see all that they have.
    pub fn seen(&self) -> [Option<Said>; 2] {
        let seen = |said: &Said| match said {
            Said::Text(text) => Said::Text(visible_value(text, self.kind)),
            Said::WithSecrets(text) => Said::WithSecrets(visible_value(text, self.kind)),
            Said::Bytes(bytes) => Said::Bytes(*bytes),
            Said::Nothing => Said::Nothing,
        };
        [&self.before, &self.after].map(|said| said.as_ref().map(seen))
    }
}

/// `text`, which somebody else wrote, for a person to see all that it has: what is not drawn, or
/// changes the order of what is, by its number, and what is not ASCII in a server that is after a
/// `://`. With `lines`, its line breaks and tabs are.
pub fn visible(text: &str, lines: bool) -> String {
    let places = after_slashes(text).collect();
    with_numbers(text, lines, places)
}

/// What a field of that `kind` says, as TOML writes it. Its servers are the ones that `url`
/// finds too, which is what the app reads an address with: `https:a.test` has one.
fn visible_value(written: &str, kind: Kind) -> String {
    let mut places: Vec<Range<usize>> = after_slashes(written).collect();
    let mut from = 0;
    while let Some(text) = TomlText::next_in(written, from) {
        from = text.end;
        let read = server_read_in(&text.says, kind).map(|(_, server)| server);
        let written = server_in(&text.says, kind).map(|server| {
            let has_user = text.says[server.clone()].starts_with(HIDDEN_USER);
            let user = if has_user { HIDDEN_USER.len() } else { 0 };
            let end = text.says[server.clone()].trim_end().len();
            server.start + user..server.start + end.max(user)
        });
        let of_it = read.into_iter().chain(written);
        places.extend(of_it.map(|server| text.place_of(&server)));
    }
    with_numbers(written, true, places)
}

/// What is after each `://` of `text`, until its server ends.
fn after_slashes(text: &str) -> impl Iterator<Item = Range<usize>> {
    text.match_indices("://").map(|(at, slashes)| {
        let rest = &text[at + slashes.len()..];
        let server = rest.strip_prefix(HIDDEN_USER).unwrap_or(rest);
        let ends = |c: char| matches!(c, '/' | '?' | '#' | '"' | '\\') || c.is_whitespace();
        let len = server.find(ends).unwrap_or(server.len());
        let start = text.len() - server.len();
        start..start + len
    })
}

/// `text` with the number of each letter that is not drawn, and of each one that is not ASCII in
/// the `servers`: one of another alphabet can look the same as another. An end of line in one
/// would leave its last part out of sight.
fn with_numbers(text: &str, lines: bool, mut servers: Vec<Range<usize>>) -> String {
    let is_drawn = |c: char| match c {
        '\n' | '\t' => lines,
        // What the shared crate does not count among the hidden ones, and is not drawn either.
        '\u{ad}'
        | '\u{34f}'
        | '\u{61c}'
        | '\u{115f}'
        | '\u{1160}'
        | '\u{17b4}'
        | '\u{17b5}'
        | '\u{180b}'..='\u{180f}'
        | '\u{2028}'
        | '\u{2029}'
        | '\u{2060}'..='\u{206f}'
        | '\u{2800}'
        | '\u{3164}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{ffa0}'
        | '\u{fff0}'..='\u{fffb}'
        | '\u{e0000}'..='\u{e0fff}' => false,
        c => !is_hidden_char(c),
    };
    servers.sort_by_key(|server| server.start);
    let mut servers = servers.into_iter().peekable();
    let mut seen = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        // They are in order, and there can be thousands.
        while servers.next_if(|server| server.end <= at).is_some() {}
        let in_server = servers.peek().is_some_and(|server| server.start <= at);
        let is_plain = c.is_ascii() && !matches!(c, '\n' | '\t');
        if is_drawn(c) && (is_plain || !in_server) {
            seen.push(c);
        } else {
            seen.extend(c.escape_unicode());
        }
    }
    seen
}

/// A text that is in what TOML writes, which can be a list of them.
struct TomlText {
    says: String,
    /// Where each byte of what it says is written.
    places: Vec<usize>,
    /// Past its last quote.
    end: usize,
}

impl TomlText {
    /// The first one of `written` from `from`, where no text is open.
    fn next_in(written: &str, from: usize) -> Option<Self> {
        let start = from + written[from..].find(['"', '\''])?;
        let quote = &written[start..=start];
        let long = quote.repeat(3);
        let quotes = if written[start..].starts_with(&long) {
            long.as_str()
        } else {
            quote
        };
        let mut text = Self {
            says: String::new(),
            places: Vec::new(),
            end: written.len(),
        };
        let mut first = start + quotes.len();
        if quotes == long {
            // The end of line that is just after them is not of the text.
            let rest = &written[first..];
            let after = rest.strip_prefix('\r').unwrap_or(rest);
            first = after
                .strip_prefix('\n')
                .map_or(first, |after| written.len() - after.len());
        }
        let mut letters = written[first..].char_indices();
        while let Some((at, letter)) = letters.next() {
            let at = first + at;
            // `""""` at the end of a long one has one more that it says, and is no letter.
            if written[at..].starts_with(quotes) {
                text.end = at + quotes.len();
                break;
            }
            let says = if letter == '\\' && quote == "\"" {
                escaped(&mut letters)
            } else {
                Some(letter)
            };
            if let Some(says) = says {
                text.says.push(says);
                text.places.resize(text.says.len(), at);
            }
        }
        text.places.push(text.end);
        Some(text)
    }

    /// Where `at`, of what it says, is written.
    fn place_of(&self, at: &Range<usize>) -> Range<usize> {
        self.places[at.start]..self.places[at.end]
    }
}

/// What is written after a `\`. `None`: nothing, as in an end of line that is not of the text.
fn escaped(letters: &mut CharIndices<'_>) -> Option<char> {
    let (_, letter) = letters.next()?;
    let mut code = |digits: usize| {
        let code: String = letters
            .by_ref()
            .take(digits)
            .map(|(_, digit)| digit)
            .collect();
        u32::from_str_radix(&code, 16).ok().and_then(char::from_u32)
    };
    Some(match letter {
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'b' => '\u{8}',
        'f' => '\u{c}',
        'e' => '\u{1b}',
        'x' => code(2)?,
        'u' => code(4)?,
        'U' => code(8)?,
        '\n' | '\r' => return None,
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use toml::Value;
    use url::Url;

    use super::*;
    use crate::random_texts::random_texts;

    /// What is read of `text`, of a field of that `kind`.
    fn seen(text: &str, kind: Kind) -> String {
        visible_value(&Value::String(text.to_owned()).to_string(), kind)
    }

    #[test]
    fn a_letter_of_another_alphabet_is_seen_in_every_server() {
        for (text, kind, expected) in [
            (
                "https:///\u{430}pi.test/\u{430}",
                Kind::Any,
                "\"https:///\\u{430}pi.test/\u{430}\"",
            ),
            (
                "https:\u{430}pi.test/x",
                Kind::Any,
                "\"https:\\u{430}pi.test/x\"",
            ),
            (
                "https://a.test b@\u{430}pi.test/x",
                Kind::Any,
                "\"https://a.test b@\\u{430}pi.test/x\"",
            ),
            // With who sends hidden, whose marks are not of the server.
            (
                "https://•••@\u{430}pi.test/x",
                Kind::Any,
                "\"https://•••@\\u{430}pi.test/x\"",
            ),
            (
                "{{a}}\u{430}pi.test/\u{430}",
                Kind::Address,
                "\"{{a}}\\u{430}pi.test/\u{430}\"",
            ),
            ("\u{430}pi.test:80", Kind::Server, "\"\\u{430}pi.test:80\""),
            // After `https://` this is no scheme, which has no such letters.
            ("a\u{430}.test://x", Kind::Server, "\"a\\u{430}.test://x\""),
            // TOML writes an end of line before it, which it does not say.
            (
                "{{a}}\u{430}pi.test/x\n",
                Kind::Address,
                "\"\"\"\n{{a}}\\u{430}pi.test/x\n\"\"\"",
            ),
            // Its last part would be out of sight.
            (
                "https://a.test\n\n.evil.test/x\n",
                Kind::Any,
                "\"\"\"\nhttps://a.test\\u{a}\\u{a}.evil.test/x\n\"\"\"",
            ),
            // Any other text is of whoever wrote it, in their language.
            (
                "Espa\u{f1}a: \u{430}",
                Kind::Any,
                "\"Espa\u{f1}a: \u{430}\"",
            ),
            (
                "see https://\u{430}pi.test/\u{f1}",
                Kind::Any,
                "\"see https://\\u{430}pi.test/\u{f1}\"",
            ),
        ] {
            assert_eq!(seen(text, kind), expected, "{text}");
        }
        // As TOML writes them: what it has before the server is not as long as what it says.
        for (written, expected) in [
            ("'https:\\\u{430}.test'", "'https:\\\\u{430}.test'"),
            (
                "\"https:\\\\\\t\u{430}.test\\\\\u{f1}\"",
                "\"https:\\\\\\t\\u{430}.test\\\\\u{f1}\"",
            ),
            (
                "\"\"\"\\u0001https:\u{430}.test\n\"\"\"",
                "\"\"\"\\u0001https:\\u{430}.test\n\"\"\"",
            ),
        ] {
            assert_eq!(visible_value(written, Kind::Any), expected, "{written}");
        }
        assert_eq!(
            visible_value("[\"a.test\", '\u{430}.test']", Kind::Server),
            "[\"a.test\", '\\u{430}.test']"
        );
    }

    /// `url` is what the app reads an address with. A letter is in the server when another one in
    /// its place is another server.
    #[test]
    fn no_letter_of_a_server_that_url_reads_is_taken_for_another() {
        const PIECES: [&str; 32] = [
            "http",
            "https",
            "ws",
            "x-y",
            ":",
            ":",
            "/",
            "//",
            "://",
            "\\",
            "\\",
            "?",
            "#",
            "@",
            "@",
            " ",
            "\t",
            "\n",
            "\"",
            "'",
            "\u{1}",
            ".test",
            ".test",
            "a",
            ":80",
            "\u{430}",
            "\u{430}",
            "\u{430}",
            "\u{ff45}",
            "\u{f1}",
            "•••@",
            "%41",
        ];
        let host_of = |text: &str| {
            let read = Url::parse(text).ok()?;
            read.host_str().map(str::to_owned)
        };
        // Each letter that is not ASCII, in order, and whether it is seen by its number.
        let numbered = |seen: &str| {
            let mut all = Vec::new();
            let mut rest = seen;
            while let Some(at) = rest.find(|c: char| !c.is_ascii() || c == '\\') {
                let letter = rest[at..].chars().next().unwrap();
                rest = &rest[at + letter.len_utf8()..];
                if letter != '\\' {
                    all.push(false);
                } else if let Some((code, after)) = rest
                    .strip_prefix("u{")
                    .and_then(|rest| rest.split_once('}'))
                {
                    if u32::from_str_radix(code, 16).unwrap() > 0x7f {
                        all.push(true);
                    }
                    rest = after;
                }
            }
            all
        };
        let mut of_servers = 0;
        for start in ["", "https:", "https://", "https://a.test "] {
            for text in random_texts(&PIECES, 8, 3_000) {
                let text = format!("{start}{text}");
                let Some(host) = host_of(&text) else { continue };
                let letters = || text.char_indices().filter(|(_, letter)| !letter.is_ascii());
                for kind in [Kind::Any, Kind::Address] {
                    let seen = seen(&text, kind);
                    let numbered = numbered(&seen);
                    assert_eq!(numbered.len(), letters().count(), "{text:?}: {seen:?}");
                    for ((at, letter), numbered) in letters().zip(numbered) {
                        let after = &text[at + letter.len_utf8()..];
                        let other = host_of(&format!("{}q{after}", &text[..at]));
                        if other.as_ref() != Some(&host) {
                            assert!(numbered, "{text:?}: {seen:?}");
                            of_servers += 1;
                        }
                    }
                }
            }
        }
        assert!(of_servers > 1_000, "{of_servers}");
    }
}
