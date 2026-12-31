//! What the cookies that an answer gives have that is secret, to look for it in its body. A cookie
//! can say anything, from a session to a JSON with what somebody likes: a word or a number of it is
//! in any other text by chance. A change here needs a person, by its name (`.github/CODEOWNERS`).

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use crate::known_secrets::{KnownSecrets, readings};
use crate::secrets::{Found, end_of_string, is_secret_name, places_in_body, secrets_of};
use crate::send::Answer;

/// `dark`, `ERROR`, `firstName`, `userID`. Not `AbCdEfGh`: a word has more letters between one
/// capital and the next. Nor many letters with nothing between them, which is no word.
static WORD: LazyLock<Regex> = LazyLock::new(|| {
    let plain = r"\p{Lu}{1,15}|\p{Lu}?\p{Ll}{1,15}|\p{Lo}{1,15}";
    let joined =
        r"\p{Lu}?\p{Ll}{1,15}(?:\p{Lu}\p{Ll}{2,15}){0,3}(?:\p{Lu}\p{Ll}{1,15}|\p{Lu}{2,3})";
    Regex::new(&format!("^(?:{plain}|{joined})$")).expect("a regular expression")
});

/// `10:00`, and not the start of `12:482913`.
static TIME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d\d:\d\d(?:\D|$)").expect("a regular expression"));

/// Of what `answer` gives: each value whole, whatever it is, the pieces that are nowhere else by
/// chance, and what is called by the name of a secret, in the cookie or by the cookie's own, which
/// is one also when it is a word or a number.
pub(super) fn cookies_of(answer: &Answer) -> KnownSecrets {
    let mut cookies = KnownSecrets::default();
    let headers = answer.head.headers.iter();
    for (_, cookie) in headers.filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie")) {
        let pair = cookie.split(';').next().unwrap_or_default();
        let (name, value) = pair.split_once('=').unwrap_or(("", pair));
        let name = name.trim();
        // A body has it as it was before it was written for a cookie, or only a part of it.
        cookies.add_given(name, value, is_ordinary_piece);
        // What has no name of its own goes by the one of the cookie: `token=ana|482913`.
        if is_secret_name(name) {
            cookies.add_parts(name, value, parts_of);
        }
        for says in readings(value) {
            for secret in secrets_of(&says, &places_in_body(&says)) {
                cookies.add_undone(name, &secret);
                cookies.add_parts(name, &secret, parts_of);
            }
        }
    }
    cookies
}

/// What `text`, which is called as a secret, has with no name of its own: `482913` of
/// `ana|482913`. A JSON says what each thing is called, and an address or a time is no list.
fn parts_of(text: &str) -> Vec<&str> {
    if text.contains(['{', '<']) {
        return Vec::new();
    }
    let is_one = |part: &&str| !part.contains("://") && !TIME.is_match(part);
    let parts: Vec<&str> = text.split(['|', ',']).filter(is_one).collect();
    match parts[..] {
        [one] => one.split(':').collect(),
        _ => parts,
    }
}

/// Where `text` has one of `cookies`, but for the `names` of its fields that are a word or a number
/// as any other: a cookie that says `sort=name` does not make a secret of each `name`.
pub(super) fn places_in(cookies: &KnownSecrets, text: &str, names: &[Range<usize>]) -> Vec<Found> {
    let mut found = cookies.places_in(text);
    found.retain(|one| {
        let n = names.partition_point(|name| name.end <= one.at.start);
        let name = names.get(n);
        let is_in_it = name.is_some_and(|it| it.start <= one.at.start && one.at.end <= it.end);
        !is_in_it || !is_ordinary(&text[one.at.clone()])
    });
    found
}

/// Whether `piece`, of a cookie, is in any other text by chance. Three words together are not, nor
/// is what looks like the key of a licence.
fn is_ordinary_piece(piece: &str) -> bool {
    const MOST_WORDS: usize = 2;
    let words = piece.split(['-', '_']).filter(|part| !part.is_empty());
    let is_of_a_key = |part: &str| part.len() > 3 && part.chars().all(char::is_uppercase);
    let is_a_key = piece.contains('-') && piece.split('-').any(is_of_a_key);
    is_ordinary(piece) && (is_number(piece) || words.count() <= MOST_WORDS && !is_a_key)
}

/// A number, a date, or words as the ones that a field is called by: `created_at`, `es-419`.
fn is_ordinary(text: &str) -> bool {
    const MOST_DIGITS: usize = 3;
    let is_short =
        |part: &str| part.len() <= MOST_DIGITS && part.chars().all(|c| c.is_ascii_digit());
    let mut parts = text.split(['-', '_']).filter(|part| !part.is_empty());
    is_number(text) || parts.all(|part| WORD.is_match(part) || is_short(part))
}

/// Numbers, with whatever joins them, and the letters of a date: `36895.0000`, `2026-12-30T10`,
/// `000Z`. One that is longer than what is counted or dated is there because it is that one.
fn is_number(text: &str) -> bool {
    const MOST_DIGITS: usize = 15;
    let is_of_it = |c: char| c.is_ascii_digit() || c.is_ascii_punctuation() || c == 'T' || c == 'Z';
    let digits = text.chars().filter(char::is_ascii_digit).count();
    text.chars().all(is_of_it) && digits <= MOST_DIGITS
}

/// Where the names of the fields of `text`, a JSON that is well written, are, in order.
pub(super) fn names_in_json(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut names = Vec::new();
    let mut at = 0;
    while let Some(start) = bytes[at..].iter().position(|byte| *byte == b'"') {
        let start = at + start;
        let Some(end) = end_of_string(bytes, start) else {
            break;
        };
        let mut after = bytes[end..].iter();
        if after.find(|byte| !byte.is_ascii_whitespace()) == Some(&b':') {
            names.push(start..end);
        }
        at = end;
    }
    names
}

/// The same of an XML: what is in its tags, but for what is in quotes there.
pub(super) fn names_in_xml(text: &str) -> Vec<Range<usize>> {
    let mut names = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find('<') {
        let start = at + start;
        let rest = &text[start..];
        let is_text = [("<!--", "-->"), ("<![CDATA[", "]]>")]
            .into_iter()
            .find(|(opens, _)| rest.starts_with(opens));
        if let Some((_, closes)) = is_text {
            at = start + rest.find(closes).map_or(rest.len(), |n| n + closes.len());
            continue;
        }
        at = text.len();
        let (mut from, mut quote) = (start, None);
        for (here, byte) in (start..).zip(rest.bytes()) {
            match (quote, byte) {
                (Some(open), _) if open == byte => (from, quote) = (here, None),
                (None, b'"' | b'\'') => {
                    names.push(from..here);
                    quote = Some(byte);
                }
                (None, b'>') => {
                    names.push(from..here);
                    at = here + 1;
                    break;
                }
                (Some(_) | None, _) => {}
            }
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_or_a_number_of_a_cookie_is_told_from_a_secret() {
        for piece in [
            "0000",
            "10000",
            "36895.0000",
            "2026-12-30T10",
            "000Z",
            "00+01",
            "1767088800123",
            "name",
            "José",
            "ERROR",
            "firstName",
            "userID",
            "created_at",
            "es-419",
            "NOT_FOUND",
            "名前",
            "----",
        ] {
            assert!(is_ordinary_piece(piece), "{piece}");
        }
        for piece in [
            "AbCdEfGh",
            "q1W2e3R4",
            "s:AbCdEfGh",
            "x8f2",
            "4929123412341234",
            "correct-horse-battery",
            "correct-horse-battery-staple",
            "ABCD-EFGH-IJKL",
            "550e8400-e29b-41d4-a716-446655440000",
            "ana@example.test",
            "qzkwvxjyphgmtrbdn",
            "QZKWVXJYPHGMTRBDN",
            "hunter2",
        ] {
            assert!(!is_ordinary_piece(piece), "{piece}");
        }
    }

    #[test]
    fn the_names_of_the_fields_are_told_from_what_they_have() {
        let names = |text: &str, all: Vec<Range<usize>>| -> Vec<String> {
            all.into_iter().map(|at| text[at].to_owned()).collect()
        };
        let json = r#"{"a" : ["b", {"c\":": ": \"d\":"}], "e":1}"#;
        assert_eq!(
            names(json, names_in_json(json)),
            [r#""a""#, r#""c\":""#, r#""e""#]
        );
        let xml = r#"<a b="c > d" e='f'>g<!-- <h> --><![CDATA[<i>]]></a><j"#;
        assert_eq!(
            names(xml, names_in_xml(xml)),
            ["<a b=", "\" e=", "'", "</a"]
        );
    }
}
