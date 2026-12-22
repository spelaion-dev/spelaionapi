//! Which values of a request may be a secret that somebody typed, and where they are. What this
//! finds is not copied, is not written without being asked for, and does not follow a request to
//! another server. Kept apart so that a change here needs a person (`.github/CODEOWNERS`).
//!
//! It errs on the side of finding too much: hiding a value that was no secret costs a click, and
//! showing one costs a password. It is no proof: a secret with a common name and no shape of its
//! own, in a body of plain text, is not found.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use url::form_urlencoded;

use crate::collections::{Body, Content, Row, variables_in};

/// What a secret of a known issuer looks like, whatever it is called.
static SHAPES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        // A JSON Web Token.
        r"\beyJ[\w-]{8,}\.[\w-]+\.[\w-]*",
        r"|\bgh[pousr]_\w{16,}|\bgithub_pat_\w{16,}|\bglpat-[\w-]{16,}",
        r"|\bsk-[\w-]{16,}|\b[rs]k_(?:live|test)_\w{10,}",
        r"|\bxox[abeprs]-[\w-]{10,}",
        r"|\b(?:AKIA|ASIA)[0-9A-Z]{16}\b|\bAIza[\w-]{30,}",
        r"|-----BEGIN [A-Z ]*PRIVATE KEY-----(?s:.*?)(?:-----END [A-Z ]*PRIVATE KEY-----|\z)",
    ))
    .expect("the shapes are a regular expression")
});

/// The user and the password of an address.
static USER_INFO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:[A-Za-z][\w+.-]*:)?//([^/?#\s]*)@").expect("a regular expression")
});

/// `name=value` or `name: value`, in a text that says nothing else of itself.
static PAIRS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"([\w.\[\]-]+)["']?[ \t]*[=:][ \t]*("[^"\r\n]*"|'[^'\r\n]*'|[^\s&;,"'<>]+)"#)
        .expect("a regular expression")
});

/// An element with only text in it. What it is called and what it says.
static ELEMENTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)<([\w:.-]+)(?:\s[^<>]*)?>((?:<!\[CDATA\[.*?\]\]>|[^<])+)</")
        .expect("a regular expression")
});

/// A start of a tag, with its attributes.
static TAGS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<[\w:.-]+\s[^<>]*>").expect("a regular expression"));

static ATTRIBUTES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"([\w:.-]+)\s*=\s*("[^"]*"|'[^']*')"#).expect("a regular expression")
});

/// A value that may be secret: what it is called, and where it is in its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub name: String,
    pub at: Range<usize>,
}

/// `userAccess-token` is `user`, `access` and `token`.
fn words_of(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut before = ' ';
    for letter in name.chars() {
        let starts = letter.is_uppercase() && before.is_lowercase();
        if (starts || !letter.is_alphanumeric())
            && let Some(last) = words.last()
            && !last.is_empty()
        {
            words.push(String::new());
        }
        if letter.is_alphanumeric()
            && let Some(last) = words.last_mut()
        {
            last.extend(letter.to_lowercase());
        }
        before = letter;
    }
    words
}

/// Whether what is called `name` may be secret: a header, a parameter, a field or a key.
pub(crate) fn is_secret_name(name: &str) -> bool {
    /// Anywhere in the name: no other word has them.
    const PARTS: [&str; 17] = [
        "password",
        "passwd",
        "passphrase",
        "contraseña",
        "contrasena",
        "secret",
        "token",
        "apikey",
        "accesskey",
        "privatekey",
        "credential",
        "authorization",
        "signature",
        "cookie",
        "sessionid",
        "bearer",
        "jwt",
    ];
    /// Only as a whole word: `author` and `passenger` have them too.
    const WORDS: [&str; 14] = [
        "auth", "key", "pass", "pwd", "pw", "pin", "otp", "sid", "sig", "session", "cvv", "cvc",
        "ssn", "clave",
    ];
    let words = words_of(name);
    let whole = words.concat();
    PARTS.iter().any(|part| whole.contains(part))
        || words.iter().any(|word| WORDS.contains(&word.as_str()))
}

/// What is before a credential, and is none.
const SCHEMES: [&str; 7] = [
    "basic", "bearer", "token", "apikey", "digest", "key", "session",
];

/// Whether `value` leaves what is secret in it to variables: `Bearer {{token}}`. What a variable
/// is worth is never here.
fn is_left_to_variables(value: &str) -> bool {
    let (variables, rest) = variables_in(value);
    let rest = rest.trim().to_lowercase();
    rest.is_empty() || (variables > 0 && SCHEMES.contains(&rest.as_str()))
}

/// Whether `value`, called `name`, may be a secret that is written there.
pub(crate) fn may_be_secret(name: &str, value: &str) -> bool {
    if SHAPES.is_match(value) {
        return true;
    }
    if name.eq_ignore_ascii_case("cookie") {
        let worth = |pair: &str| {
            pair.split_once('=')
                .map_or_else(String::new, |p| p.1.into())
        };
        return !value
            .split(';')
            .map(worth)
            .all(|v| is_left_to_variables(&v));
    }
    is_secret_name(name) && !is_left_to_variables(value)
}

/// What `text` has with the shape of a secret, whatever it is.
fn by_shape(text: &str) -> impl Iterator<Item = Found> {
    SHAPES.find_iter(text).map(|found| Found {
        name: String::new(),
        at: found.range(),
    })
}

/// In an address, without its query: who sends it, and what has the shape of a secret.
pub(crate) fn in_address(address: &str) -> Vec<Found> {
    let user = USER_INFO
        .captures(address)
        .and_then(|found| found.get(1))
        .filter(|user| !is_left_to_variables(&user.as_str().replace(':', "")))
        .map(|user| Found {
            name: "user:password".to_owned(),
            at: user.range(),
        });
    in_order(user.into_iter().chain(by_shape(address)).collect())
}

/// In a JSON text, whatever it has of JSON: it may be half written, or have variables. Each place
/// is a whole value, with its quotes when it has them.
pub(crate) fn in_json(text: &str) -> Vec<Found> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    // For each `{` or `[` that is open, the name that makes secret all that is in it.
    let mut open: Vec<Option<String>> = Vec::new();
    let mut key: Option<String> = None;
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'{' | b'[' => {
                let above = open.last().cloned().flatten();
                let own = key.take().filter(|key| is_secret_name(key));
                open.push(own.or(above));
                at += 1;
            }
            b'}' | b']' => {
                open.pop();
                key = None;
                at += 1;
            }
            b',' => {
                key = None;
                at += 1;
            }
            b':' => at += 1,
            byte if byte.is_ascii_whitespace() => at += 1,
            _ => {
                let end = if *byte == b'"' {
                    end_of_string(bytes, at)
                } else {
                    let ends = |b: &u8| matches!(b, b',' | b'}' | b']' | b':' | b'"' | b'{' | b'[');
                    let rest = &bytes[at..];
                    let len = rest
                        .iter()
                        .position(|b| ends(b) || b.is_ascii_whitespace())
                        .unwrap_or(rest.len());
                    at + len.max(1)
                };
                let written = &text[at..end];
                let inside = written.trim_matches('"');
                let is_key = *byte == b'"'
                    && bytes[end..].iter().find(|b| !b.is_ascii_whitespace()) == Some(&b':');
                if is_key && key.is_none() {
                    key = Some(inside.to_owned());
                } else {
                    let name = key.take();
                    let above = open.last().cloned().flatten();
                    let is_word = matches!(written, "null" | "true" | "false");
                    let by_name = name
                        .clone()
                        .filter(|name| is_secret_name(name))
                        .or(above)
                        .filter(|_| !is_word && !is_left_to_variables(inside));
                    let by_shape = SHAPES.is_match(inside).then(|| name.unwrap_or_default());
                    if let Some(name) = by_name.or(by_shape) {
                        let at = at..end;
                        found.push(Found { name, at });
                    }
                }
                at = end;
            }
        }
    }
    found
}

/// Past the closing quote of the string that starts at `start`, or the end of the text.
fn end_of_string(bytes: &[u8], start: usize) -> usize {
    let mut at = start + 1;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// In an XML text: what elements and attributes say.
pub(crate) fn in_xml(text: &str) -> Vec<Found> {
    let mut found = Vec::new();
    for element in ELEMENTS.captures_iter(text) {
        if let (Some(name), Some(says)) = (element.get(1), element.get(2)) {
            let own = name.as_str().rsplit(':').next().unwrap_or_default();
            if is_secret_name(own) && !is_left_to_variables(says.as_str()) {
                found.push(Found {
                    name: own.to_owned(),
                    at: says.range(),
                });
            }
        }
    }
    for tag in TAGS.find_iter(text) {
        for attribute in ATTRIBUTES.captures_iter(tag.as_str()) {
            if let (Some(name), Some(says)) = (attribute.get(1), attribute.get(2)) {
                let inside = says.start() + 1..says.end() - 1;
                let value = &tag.as_str()[inside.clone()];
                if is_secret_name(name.as_str()) && !is_left_to_variables(value) {
                    found.push(Found {
                        name: name.as_str().to_owned(),
                        at: tag.start() + inside.start..tag.start() + inside.end,
                    });
                }
            }
        }
    }
    found.extend(by_shape(text));
    in_order(found)
}

/// In a text of which nothing is known: a pair of a name and a value, and what has the shape of
/// a secret.
pub(crate) fn in_text(text: &str) -> Vec<Found> {
    let mut found = Vec::new();
    for pair in PAIRS.captures_iter(text) {
        if let (Some(name), Some(says)) = (pair.get(1), pair.get(2)) {
            let inside = says.as_str().trim_matches(['"', '\'']);
            if is_secret_name(name.as_str()) && !is_left_to_variables(inside) {
                let quoted = usize::from(says.len() != inside.len());
                found.push(Found {
                    name: name.as_str().to_owned(),
                    at: says.start() + quoted..says.start() + quoted + inside.len(),
                });
            }
        }
    }
    found.extend(by_shape(text));
    in_order(found)
}

/// Each place once: what is inside another one, or goes on from it, is with it.
fn in_order(mut found: Vec<Found>) -> Vec<Found> {
    found.sort_by_key(|one| (one.at.start, std::cmp::Reverse(one.at.end)));
    let mut apart: Vec<Found> = Vec::new();
    for one in found {
        match apart.last_mut() {
            Some(last) if one.at.start < last.at.end => last.at.end = last.at.end.max(one.at.end),
            Some(_) | None => apart.push(one),
        }
    }
    apart
}

/// `text` with `instead` in each of those places.
pub(crate) fn replaced(text: &str, found: &[Found], instead: &str) -> String {
    let mut now = String::with_capacity(text.len());
    let mut from = 0;
    for Found { at, .. } in found {
        now.push_str(&text[from..at.start]);
        now.push_str(instead);
        from = at.end;
    }
    now.push_str(&text[from..]);
    now
}

/// The names of the headers and parameters of `rows` that have a credential written in them, and
/// not left to a variable. In a file, whoever reads the file has it (ADR-002).
pub fn literal_credentials<'a>(rows: impl IntoIterator<Item = &'a Row>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for Row { name, value, .. } in rows {
        let value = value.as_deref().unwrap_or_default();
        if may_be_secret(name, value) && !names.contains(name) {
            names.push(name.clone());
        }
    }
    names
}

/// Takes out of a request what may be secret.
pub(crate) struct Hiding {
    /// What goes in its place. With nothing, a value that has a secret goes whole.
    instead: &'static str,
    /// What was taken out, by its name, once each. A secret that has none, by how it starts.
    pub hidden: Vec<String>,
}

impl Hiding {
    pub fn new(instead: &'static str) -> Self {
        let hidden = Vec::new();
        Self { instead, hidden }
    }

    fn told(&mut self, name: &str) {
        if !self.hidden.iter().any(|one| one == name) {
            self.hidden.push(name.to_owned());
        }
    }

    fn told_all(&mut self, text: &str, found: &[Found]) {
        for Found { name, at } in found {
            if name.is_empty() {
                let start: String = text[at.clone()].chars().take(4).collect();
                self.told(&format!("{start}…"));
            } else {
                self.told(name);
            }
        }
    }

    /// The value of what is called `name`: a header, a parameter or a field.
    pub fn value(&mut self, name: &str, value: &str) -> String {
        if !may_be_secret(name, value) {
            // Where somebody comes from: `Referer: https://a/?token=…`.
            return if value.contains("://") {
                self.address(value)
            } else {
                value.to_owned()
            };
        }
        self.told(name);
        if self.instead.is_empty() {
            return String::new();
        }
        if name.eq_ignore_ascii_case("cookie") {
            let one = |pair: &str| match pair.split_once('=') {
                Some((_, value)) if is_left_to_variables(value) => pair.to_owned(),
                Some((name, _)) => format!("{name}={}", self.instead),
                None => self.instead.to_owned(),
            };
            return value.split(';').map(one).collect::<Vec<_>>().join(";");
        }
        let scheme = value.trim_start().split_once(' ').map(|(scheme, _)| scheme);
        match scheme.filter(|scheme| SCHEMES.contains(&&*scheme.to_lowercase())) {
            Some(scheme) => format!("{scheme} {}", self.instead),
            None => self.instead.to_owned(),
        }
    }

    /// An address, with its query as it is written.
    pub fn address(&mut self, address: &str) -> String {
        let (whole, after) = address.split_at(address.find('#').unwrap_or(address.len()));
        let (path, query) = whole.split_at(whole.find('?').unwrap_or(whole.len()));
        let found = in_address(path);
        self.told_all(path, &found);
        let mut now = replaced(path, &found, self.instead);
        for (at, piece) in query.split_inclusive(['?', '&']).enumerate() {
            let (part, sign) = match piece.strip_suffix('&') {
                Some(part) => (part, "&"),
                None => (piece, ""),
            };
            let decoded = form_urlencoded::parse(part.as_bytes()).next();
            let equals = part.find('=').filter(|_| at > 0);
            match (equals, decoded) {
                (Some(equals), Some((name, value))) if may_be_secret(&name, &value) => {
                    self.told(&name);
                    now.push_str(&part[..=equals]);
                    now.push_str(self.instead);
                }
                _ => {
                    let found: Vec<Found> = by_shape(part).collect();
                    self.told_all(part, &found);
                    now.push_str(&replaced(part, &found, self.instead));
                }
            }
            now.push_str(sign);
        }
        now + &self.text(after)
    }

    pub fn rows(&mut self, rows: &mut [Row]) {
        for Row { name, value, .. } in rows {
            if let Some(value) = value {
                *value = self.value(name, value);
            }
        }
    }

    /// What a text says of itself decides how it is read: not what it is said to be.
    pub fn text(&mut self, text: &str) -> String {
        let start = text.trim_start();
        let found = if start.starts_with(['{', '[']) {
            in_json(text)
        } else if start.starts_with('<') {
            in_xml(text)
        } else {
            in_text(text)
        };
        self.told_all(text, &found);
        let is_quoted = |found: &Found| text[found.at.clone()].starts_with('"');
        // A value of a JSON goes with its quotes.
        if start.starts_with(['{', '[']) && found.iter().any(is_quoted) {
            return replaced(text, &found, &format!("\"{}\"", self.instead));
        }
        replaced(text, &found, self.instead)
    }

    /// A file that it names stays: what is in it is not in the request.
    pub fn body(&mut self, body: &mut Body) {
        match body {
            Body::Json(content) | Body::Xml(content) | Body::Text(content) => match content {
                Content::Text { text, .. } => *text = self.text(text),
                Content::File { .. } => {}
            },
            Body::Form { fields } => self.rows(fields),
            Body::Multipart { parts } => {
                for part in parts {
                    if let Some(value) = &mut part.value {
                        let by_name = self.value(&part.name, value);
                        // A part can be a whole JSON.
                        *value = if by_name == *value {
                            self.text(value)
                        } else {
                            by_name
                        };
                    }
                }
            }
            Body::File { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JWT: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl";

    #[test]
    fn a_name_says_that_a_value_may_be_secret() {
        for name in [
            "Authorization",
            "proxy-authorization",
            "Cookie",
            "X-Api-Key",
            "x_apikey",
            "APIKEY",
            "accessToken",
            "access_token",
            "client-secret",
            "PASSWORD",
            "userPassword",
            "user[password]",
            "X-Amz-Signature",
            "sig",
            "auth",
            "PHPSESSIONID",
            "contraseña",
            "pin",
        ] {
            assert!(is_secret_name(name), "{name}");
        }
        for name in [
            "",
            "author",
            "Accept",
            "passenger",
            "pinned",
            "monkey",
            "keyboard",
            "signal",
            "Content-Type",
            "page",
            "name",
        ] {
            assert!(!is_secret_name(name), "{name}: {:?}", words_of(name));
        }
    }

    #[test]
    fn what_is_left_to_a_variable_is_no_secret() {
        for (name, value) in [
            ("Authorization", "Bearer {{token}}"),
            ("authorization", "{{scheme}} {{token}}"),
            ("password", ""),
            ("password", "{{password}}"),
            ("Cookie", "session={{session}}; theme="),
            ("X-Name", "hunter2"),
        ] {
            assert!(!may_be_secret(name, value), "{name}: {value}");
        }
        for (name, value) in [
            ("Authorization", "Bearer abc"),
            ("Authorization", "Basic YTpi"),
            // The scheme alone is the token of whoever wrote only that.
            ("Authorization", "bearer"),
            ("password", "{{user}}:hunter2"),
            ("Cookie", "session={{session}}; id=7"),
            ("X-Name", JWT),
            ("q", "ghp_0123456789abcdefghij"),
            ("note", "-----BEGIN RSA PRIVATE KEY-----\nabc"),
        ] {
            assert!(may_be_secret(name, value), "{name}: {value}");
        }
    }

    fn hidden(text: &str, found: &[Found]) -> String {
        replaced(text, found, "~")
    }

    #[test]
    fn json_hides_whole_values_however_it_is_written() {
        for (text, expected) in [
            (
                r#"{"user": "ana", "password": "hunter2"}"#,
                r#"{"user": "ana", "password": ~}"#,
            ),
            (r#"{"password":"a\"b\\","x":1}"#, r#"{"password":~,"x":1}"#),
            (r#"{"pin": 1234, "n": 5}"#, r#"{"pin": ~, "n": 5}"#),
            (
                r#"{"tokens": ["a", {"b": "c"}], "d": "e"}"#,
                r#"{"tokens": [~, {"b": ~}], "d": "e"}"#,
            ),
            (
                r#"{"token": null, "secret": true}"#,
                r#"{"token": null, "secret": true}"#,
            ),
            (r#"{"token": "{{token}}"}"#, r#"{"token": "{{token}}"}"#),
            (r#"{"password": "unfinished"#, r#"{"password": ~"#),
            (r#"{"password": "ends in \"#, r#"{"password": ~"#),
            (
                r#"["password", "is", "a word"]"#,
                r#"["password", "is", "a word"]"#,
            ),
            (
                r#"{"a": {"password": "x"}, "b": "y"}"#,
                r#"{"a": {"password": ~}, "b": "y"}"#,
            ),
            ("{'password': ñ}", "{'password': ñ}"),
            ("]}{{", "]}{{"),
            ("", ""),
        ] {
            assert_eq!(hidden(text, &in_json(text)), expected, "{text}");
        }
        let text = format!(r#"{{"note": "{JWT}"}}"#);
        assert_eq!(hidden(&text, &in_json(&text)), r#"{"note": ~}"#);
    }

    #[test]
    fn xml_hides_elements_and_attributes() {
        for (text, expected) in [
            (
                "<a><user>ana</user><ns:Password>x y</ns:Password></a>",
                "<a><user>ana</user><ns:Password>~</ns:Password></a>",
            ),
            (
                "<password><![CDATA[a<b]]></password>",
                "<password>~</password>",
            ),
            (
                r#"<login user="ana" apiKey='k' token="{{t}}"/>"#,
                r#"<login user="ana" apiKey='~' token="{{t}}"/>"#,
            ),
            ("<password>", "<password>"),
        ] {
            assert_eq!(hidden(text, &in_xml(text)), expected, "{text}");
        }
    }

    #[test]
    fn a_plain_text_hides_pairs_and_shapes() {
        for (text, expected) in [
            ("user=ana&password=x&b=1", "user=ana&password=~&b=1"),
            ("token: abc\nname: b", "token: ~\nname: b"),
            ("secret = \"a b\"", "secret = \"~\""),
            ("password={{p}}", "password={{p}}"),
            ("nothing here", "nothing here"),
        ] {
            assert_eq!(hidden(text, &in_text(text)), expected, "{text}");
        }
        let text = format!("it is {JWT}, really");
        assert_eq!(hidden(&text, &in_text(&text)), "it is ~, really");
        let text = format!("token={JWT}");
        assert_eq!(hidden(&text, &in_text(&text)), "token=~", "once");
    }

    #[test]
    fn an_address_hides_who_sends_it() {
        for (address, expected) in [
            ("http://ana:hunter2@a/x", "http://~@a/x"),
            ("https://ghp_x@a", "https://~@a"),
            ("http://a/x@y", "http://a/x@y"),
            (
                "http://{{user}}:{{password}}@a",
                "http://{{user}}:{{password}}@a",
            ),
            ("/x", "/x"),
        ] {
            assert_eq!(hidden(address, &in_address(address)), expected, "{address}");
        }
    }

    #[test]
    fn a_credential_that_is_written_is_named_once_and_one_by_variable_is_not() {
        let mut off = Row::new("Cookie", "sid=x");
        off.enabled = false;
        let rows = [
            Row::new("Accept", "text/csv"),
            Row::new("Authorization", "Bearer {{token}}"),
            Row::new("Authorization", "Bearer x"),
            Row::new("Authorization", "Bearer y"),
            Row::new("X-Other", JWT),
            Row::new("api_key", ""),
            off,
        ];
        let named = literal_credentials(&rows);
        assert_eq!(named, ["Authorization", "X-Other", "Cookie"]);
    }

    #[test]
    fn a_request_is_told_without_its_secrets_and_with_their_names() {
        let mut hiding = Hiding::new("HIDDEN");
        for (name, value, expected) in [
            ("Authorization", "Bearer abc", "Bearer HIDDEN"),
            ("Authorization", "Bearer {{token}}", "Bearer {{token}}"),
            ("authorization", "abc", "HIDDEN"),
            ("Cookie", "a=1; b={{b}}; c", "a=HIDDEN; b={{b}};HIDDEN"),
            (
                "Referer",
                "https://a/?token=x&b=1",
                "https://a/?token=HIDDEN&b=1",
            ),
            ("X-Name", "ana", "ana"),
            ("X-Name", JWT, "HIDDEN"),
        ] {
            assert_eq!(hiding.value(name, value), expected, "{name}: {value}");
        }
        for (address, expected) in [
            (
                "https://ana:x@a/b?api%5Fkey=x+y&q=a%20b&token={{t}}&sig=&on#access_token=x",
                "https://HIDDEN@a/b?api%5Fkey=HIDDEN&q=a%20b&token={{t}}&sig=&on#access_token=HIDDEN",
            ),
            ("https://a/?", "https://a/?"),
            ("https://a?a=1&&b", "https://a?a=1&&b"),
        ] {
            assert_eq!(hiding.address(address), expected);
        }
        let shaped = hiding.address(&format!("https://a/{JWT}?{JWT}&x={JWT}"));
        assert_eq!(shaped, "https://a/HIDDEN?HIDDEN&x=HIDDEN");
        assert_eq!(
            hiding.hidden,
            [
                "Authorization",
                "authorization",
                "Cookie",
                "token",
                "X-Name",
                "user:password",
                "api_key",
                "access_token",
                "eyJh…",
                "x"
            ]
        );
    }

    #[test]
    fn a_body_of_any_type_is_told_without_its_secrets() {
        let text = |text: &str| {
            let mut hiding = Hiding::new("");
            let now = hiding.text(text);
            (now, hiding.hidden)
        };
        let named = |name: &str| vec![name.to_owned()];
        assert_eq!(
            text(r#" {"password": "x", "pin": 1}"#),
            (
                r#" {"password": "", "pin": ""}"#.to_owned(),
                vec!["password".to_owned(), "pin".to_owned()]
            )
        );
        assert_eq!(
            text("<a><token>x</token></a>"),
            ("<a><token></token></a>".to_owned(), named("token"))
        );
        assert_eq!(text("token=x&b=1"), ("token=&b=1".into(), named("token")));

        let mut hiding = Hiding::new("");
        let mut body = Body::Form {
            fields: vec![Row::new("password", "x"), Row::new("b", "1")],
        };
        hiding.body(&mut body);
        let fields = vec![Row::new("password", ""), Row::new("b", "1")];
        assert_eq!(body, Body::Form { fields });
        let part = |value: &str| crate::collections::Part {
            name: "data".into(),
            value: Some(value.into()),
            file: None,
            content_type: None,
            enabled: true,
            description: None,
        };
        let mut body = Body::Multipart {
            parts: vec![part(r#"{"secret": "x"}"#)],
        };
        hiding.body(&mut body);
        let parts = vec![part(r#"{"secret": ""}"#)];
        assert_eq!(body, Body::Multipart { parts });
        assert_eq!(hiding.hidden, ["password", "secret"]);
    }
}
