//! A tab as code that sends it: a whole program for each language, to be copied. It is written
//! and never run here, and no file that it names is opened.
//!
//! - `wanted`: what the program has to send, the same for every language.
//! - `text`: a text as each language writes it. All that the request has goes through it, so
//!   nothing of a request is ever read as code.
//! - A file for each language.
//!
//! What is hidden from a copy is `crate::copied`'s, as for a cURL command. The programs send what
//! the app does: `tests/code_languages.rs` runs them and compares what arrives.

mod c;
mod csharp;
mod go;
mod http;
mod java;
mod javascript;
mod php;
mod powershell;
mod python;
mod ruby;
mod rust;
mod swift;
mod text;
mod wanted;
mod wget;

use crate::collections::Inherited;
use crate::copied::{Secrets, resolve};
use crate::curl::Shell;
use crate::send::{Draft, DraftProblem};
use wanted::{Piece, Sent, Value, Wanted, is};

/// What a tab can be copied as, each with what it sends with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeLanguage {
    /// `requests`.
    Python,
    /// `fetch`, in Node.
    JavaScript,
    /// `net/http`.
    Go,
    /// `java.net.http`.
    Java,
    /// `HttpClient`.
    CSharp,
    /// Its cURL extension.
    Php,
    /// `Net::HTTP`.
    Ruby,
    /// `java.net.http`.
    Kotlin,
    /// `Invoke-WebRequest`.
    PowerShell,
    /// `URLSession`.
    Swift,
    /// libcurl.
    C,
    /// `reqwest`.
    Rust,
    /// A command, for the shell that reads it.
    Wget(Shell),
    /// The request itself, as it goes.
    Http,
}

/// Something that the code does not send as the app does: the language, or what it sends with, has
/// no way to say it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeftOut {
    /// The value of the header `name` has more than ASCII, and would arrive as another.
    Header {
        name: String,
    },
    Body,
    /// What a file has: its name is there.
    File {
        path: String,
    },
    /// The app sends the file with no type, and this always says one: `OF_ANY_FILE`.
    NoType,
}

/// The type of a file that nobody said the type of, where one has to be said.
const OF_ANY_FILE: &str = "application/octet-stream";

/// Code to be copied. It may have a secret, if it was asked for: it has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Code {
    pub text: String,
    /// What was hidden, by its name.
    pub hidden: Vec<String>,
    pub left_out: Vec<LeftOut>,
}

/// `draft` as a program in `language`, with what its folders give. It opens nothing and sends
/// nothing. A variable that is left is `{{name}}` in it.
pub fn copy_as_code(
    draft: &Draft,
    given: Option<Inherited>,
    language: CodeLanguage,
    secrets: Secrets,
) -> Result<Code, DraftProblem> {
    let resolved = resolve(draft, given, secrets)?;
    let mut wanted = Wanted::new(&draft.method, &resolved)?;
    let left_out = leave_out(&mut wanted, language);
    let text = match language {
        CodeLanguage::Python => python::write(&wanted),
        CodeLanguage::JavaScript => javascript::write(&wanted),
        CodeLanguage::Go => go::write(&wanted),
        CodeLanguage::Java => java::write(&wanted),
        CodeLanguage::CSharp => csharp::write(&wanted),
        CodeLanguage::Php => php::write(&wanted),
        CodeLanguage::Ruby => ruby::write(&wanted),
        CodeLanguage::Kotlin => java::write_kotlin(&wanted),
        CodeLanguage::PowerShell => powershell::write(&wanted),
        CodeLanguage::Swift => swift::write(&wanted),
        CodeLanguage::C => c::write(&wanted),
        CodeLanguage::Rust => rust::write(&wanted),
        CodeLanguage::Wget(shell) => wget::write(&wanted, shell),
        CodeLanguage::Http => http::write(&wanted),
    };
    Ok(Code {
        text,
        hidden: resolved.hidden,
        left_out,
    })
}

/// Takes out of `wanted` what `language` cannot send, and says it: the code never sends another
/// thing in its place.
fn leave_out(wanted: &mut Wanted, language: CodeLanguage) -> Vec<LeftOut> {
    match language {
        CodeLanguage::Java | CodeLanguage::Kotlin | CodeLanguage::PowerShell => {
            // The first two send a `?` for each letter, and the last one nothing at all.
            let (sent, not_sent): (Vec<_>, Vec<_>) = std::mem::take(&mut wanted.headers)
                .into_iter()
                .partition(|(_, value)| value.is_ascii());
            wanted.headers = sent;
            let not_sent = not_sent.into_iter();
            not_sent.map(|(name, _)| LeftOut::Header { name }).collect()
        }
        CodeLanguage::Swift => {
            // Apple's refuses a GET with a body.
            let refuses = ["GET", "HEAD"].contains(&wanted.method.to_uppercase().as_str());
            let mut left_out = without_body(wanted, refuses);
            left_out.extend(with_a_type(wanted));
            left_out
        }
        CodeLanguage::Wget(_) => {
            // It sends one text or one file, and no shell gives a program a zero.
            let is_too_much = match &wanted.body {
                Sent::Nothing | Sent::File(_) => false,
                Sent::Text(text) => text.contains('\0'),
                Sent::Parts(pieces) => pieces.iter().any(|piece| match &piece.what {
                    Value::Text(text) => text.contains('\0'),
                    Value::File { .. } => true,
                }),
            };
            let mut left_out = without_body(wanted, is_too_much);
            left_out.extend(with_a_type(wanted));
            left_out
        }
        CodeLanguage::Http => {
            let path = |piece: &Piece| match &piece.what {
                Value::Text(_) => None,
                Value::File { path, .. } => Some(path.clone()),
            };
            let paths: Vec<String> = match &wanted.body {
                Sent::Nothing | Sent::Text(_) => Vec::new(),
                Sent::File(path) => vec![path.clone()],
                Sent::Parts(pieces) => pieces.iter().filter_map(path).collect(),
            };
            paths
                .into_iter()
                .map(|path| LeftOut::File { path })
                .collect()
        }
        CodeLanguage::Python
        | CodeLanguage::JavaScript
        | CodeLanguage::Go
        | CodeLanguage::CSharp
        | CodeLanguage::Php
        | CodeLanguage::Ruby
        | CodeLanguage::C
        | CodeLanguage::Rust => Vec::new(),
    }
}

/// With no body when it is `refused`, nor what says its type.
fn without_body(wanted: &mut Wanted, refused: bool) -> Vec<LeftOut> {
    if !refused || matches!(wanted.body, Sent::Nothing) {
        return Vec::new();
    }
    wanted.body = Sent::Nothing;
    wanted.headers.retain(|(name, _)| !is(name, "content-type"));
    vec![LeftOut::Body]
}

/// Says a type for a file that has none. Left to them, some say that it is a form.
fn with_a_type(wanted: &mut Wanted) -> Option<LeftOut> {
    if !matches!(wanted.body, Sent::File(_)) || wanted.has_type() {
        return None;
    }
    let says = ("Content-Type".to_owned(), OF_ANY_FILE.to_owned());
    wanted.headers.push(says);
    Some(LeftOut::NoType)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collections::{ApiKeyPlace, Auth, Body, Content, Oauth2, Part, Row};

    const ALL: [CodeLanguage; 16] = [
        CodeLanguage::Python,
        CodeLanguage::JavaScript,
        CodeLanguage::Go,
        CodeLanguage::Java,
        CodeLanguage::CSharp,
        CodeLanguage::Php,
        CodeLanguage::Ruby,
        CodeLanguage::Kotlin,
        CodeLanguage::PowerShell,
        CodeLanguage::Swift,
        CodeLanguage::C,
        CodeLanguage::Rust,
        CodeLanguage::Wget(Shell::Bash),
        CodeLanguage::Wget(Shell::PowerShell),
        CodeLanguage::Wget(Shell::Cmd),
        CodeLanguage::Http,
    ];

    fn draft() -> Draft {
        Draft {
            method: "POST".into(),
            address: "https://a.test/{id}?token=hunter2&page={{page}}".into(),
            path: [("id".to_owned(), "7".to_owned())].into(),
            ..Draft::default()
        }
    }

    fn code(draft: &Draft, language: CodeLanguage, secrets: Secrets) -> Code {
        let code = copy_as_code(draft, None, language, secrets);
        code.unwrap_or_else(|error| panic!("{language:?}: {error}"))
    }

    fn text(text: &str) -> Content {
        Content::Text {
            text: text.into(),
            variables: true,
        }
    }

    fn part(name: &str, value: &str) -> Part {
        Part {
            name: name.into(),
            value: Some(value.into()),
            file: None,
            content_type: None,
            enabled: true,
            description: None,
        }
    }

    #[test]
    fn a_secret_is_hidden_wherever_it_is_unless_it_is_asked_for() {
        let basic = Auth::Basic {
            username: "ana".into(),
            password: "hunter2".into(),
        };
        let key = |place| Auth::ApiKey {
            name: "X-Team".into(),
            value: "hunter2".into(),
            place,
        };
        let auths = [
            (basic, "password"),
            (
                Auth::Bearer {
                    token: "hunter2".into(),
                },
                "Authorization",
            ),
            (key(ApiKeyPlace::Header), "X-Team"),
            (key(ApiKeyPlace::Query), "X-Team"),
        ];
        let bodies = [
            Body::Json(text(r#"{"password": "hunter2", "user": "ana"}"#)),
            Body::Form {
                fields: vec![Row::new("password", "hunter2")],
            },
            Body::Multipart {
                parts: vec![part("password", "hunter2")],
            },
        ];
        for language in ALL {
            for (auth, named) in &auths {
                for body in &bodies {
                    let mut draft = draft();
                    draft.headers = vec![Row::new("X-Api-Key", "hunter2")];
                    draft.auth = Some(auth.clone());
                    draft.body = Some(body.clone());
                    let hidden = code(&draft, language, Secrets::Hidden);
                    // Encoded it is still there.
                    for secret in ["hunter2", "aHVudGVyMg", "YW5hOmh1bnRlcjI"] {
                        assert!(!hidden.text.contains(secret), "{}", hidden.text);
                    }
                    for name in ["token", "X-Api-Key", "password", named] {
                        assert!(hidden.hidden.iter().any(|own| own == name), "{name}");
                    }
                    assert!(hidden.text.contains("{{page}}"), "{}", hidden.text);
                    let shown = code(&draft, language, Secrets::Shown);
                    assert_eq!(shown.hidden, [""; 0]);
                    let times = shown.text.matches("hunter2").count();
                    let is_encoded = shown.text.contains("YW5hOmh1bnRlcjI=");
                    assert_eq!(times + usize::from(is_encoded), 4, "{}", shown.text);
                }
            }
        }
    }

    /// Copying asks nobody for a token, and the client's secret is not for who is sent it.
    #[test]
    fn a_token_that_is_got_when_it_is_sent_is_told_apart() {
        let mut draft = draft();
        draft.address = "https://a.test/7".into();
        draft.auth = Some(Auth::Oauth2(Oauth2::ClientCredentials {
            token_url: "https://login.test/t?key=hunter2".into(),
            client_id: "shop".into(),
            client_secret: "hunter2".into(),
            scope: None,
        }));
        for secrets in [Secrets::Hidden, Secrets::Shown] {
            for language in ALL {
                let copied = code(&draft, language, secrets);
                let named = |own: &&String| *own == "Authorization";
                assert_eq!(copied.hidden.iter().filter(named).count(), 1);
                assert!(copied.text.contains("Bearer HIDDEN"), "{}", copied.text);
                for other in ["hunter2", "login.test", "shop\""] {
                    assert!(!copied.text.contains(other), "{}", copied.text);
                }
            }
        }
    }

    #[test]
    fn what_a_send_refuses_is_not_copied_either() {
        let refused = |change: &dyn Fn(&mut Draft)| {
            let mut draft = draft();
            change(&mut draft);
            for language in ALL {
                let code = copy_as_code(&draft, None, language, Secrets::Hidden);
                assert!(code.is_err(), "{language:?}");
            }
            for shell in [Shell::Bash, Shell::PowerShell, Shell::Cmd] {
                let copied = crate::curl::copy_as_curl(&draft, None, shell, Secrets::Hidden);
                assert!(copied.is_err(), "{shell:?}");
            }
        };
        refused(&|draft| draft.headers = vec![Row::new("X-A", "1\r\nX-B: 2")]);
        refused(&|draft| draft.headers = vec![Row::new("X-A: 1\nX-B", "2")]);
        refused(&|draft| draft.headers = vec![Row::new("Content-Length", "3")]);
        refused(&|draft| draft.method = "GET /other HTTP/1.1\r\nX-A:".into());
        refused(&|draft| draft.address = " -K/tmp/options".into());
        refused(&|draft| draft.address = "--config=options".into());
        refused(&|draft| {
            let mut part = part("a", "1");
            part.content_type = Some("text/plain\r\nX-A: 1".into());
            draft.body = Some(Body::Multipart { parts: vec![part] });
        });
    }

    #[test]
    fn an_address_with_a_variable_is_one_line_too() {
        let mut draft = draft();
        draft.address = "{{base}}/a\r\nX-A: 1/b".into();
        for language in ALL {
            let code = code(&draft, language, Secrets::Hidden);
            // `cmd` has its own sign before some.
            let text = code.text.replace('^', "");
            assert!(text.contains("/aX-A:%201/b"), "{text}");
        }
    }

    #[test]
    fn a_type_that_says_what_separates_the_parts_is_refused() {
        let mut draft = draft();
        draft.body = Some(Body::Multipart {
            parts: vec![part("a", "1")],
        });
        for (says, is_taken) in [
            ("multipart/form-data", true),
            ("multipart/mixed", false),
            ("multipart/form-data; boundary=x", false),
        ] {
            draft.headers = vec![Row::new("Content-Type", says)];
            for language in ALL {
                let code = copy_as_code(&draft, None, language, Secrets::Shown);
                assert_eq!(code.is_ok(), is_taken, "{says}");
            }
        }
    }

    #[test]
    fn what_is_written_is_easy_to_read() {
        let mut draft = draft();
        draft.address = "https://a.test/users".into();
        draft.body = Some(Body::Json(text("{\n  \"a\": 1\n}")));
        let python = code(&draft, CodeLanguage::Python, Secrets::Hidden).text;
        assert_eq!(
            python,
            r#"import requests

response = requests.request(
    "POST",
    "https://a.test/users",
    headers={
        "Content-Type": "application/json",
    },
    auth=lambda request: request,
    data="\n".join([
        "{",
        '  "a": 1',
        "}",
    ]).encode(),
    allow_redirects=False,
)
print(response.status_code)
print(response.text)
"#
        );
        let http = code(&draft, CodeLanguage::Http, Secrets::Hidden).text;
        assert_eq!(
            http,
            "POST /users HTTP/1.1\r\nHost: a.test\r\nContent-Type: application/json\r\nContent-Length: 12\r\n\r\n{\n  \"a\": 1\n}"
        );
    }
}
