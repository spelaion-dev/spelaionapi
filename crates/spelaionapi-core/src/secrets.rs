//! Which values of a request may be a secret that somebody typed, and where they are. What this
//! finds is not copied, is not written without being asked for, and does not follow a request to
//! another server. Kept apart so that a change here needs a person (`.github/CODEOWNERS`).
//!
//! It errs on the side of finding too much: hiding a value that was no secret costs a click, and
//! showing one costs a password. It is no proof: a secret with a common name and no shape of its
//! own, in a body of plain text, is not found.

use std::sync::LazyLock;

use regex::Regex;

use crate::collections::{Row, variables_in};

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
}
