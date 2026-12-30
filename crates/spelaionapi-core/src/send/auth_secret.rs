//! How a request says who sends it: basic, bearer or an API key, written in what is sent once
//! their variables are replaced, or the keys that it is signed with when it is sent (`signing`).
//! No problem here says a value: it may be the secret. Kept apart so that a change here needs a
//! person (`.github/CODEOWNERS`).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hyper::header::{HeaderValue, InvalidHeaderValue};
use url::form_urlencoded;

use super::draft::DraftProblem;
use super::outgoing::OutgoingProblem;
use super::signing::AwsKeys;
use crate::collections::{ApiKeyPlace, Auth, Together};

/// Where the authentication goes. It holds the secret: it has no `Debug`.
pub(super) enum Written {
    Header {
        name: String,
        value: String,
    },
    /// `name=value`, encoded.
    Parameter {
        pair: String,
    },
    /// Nothing is written yet: it is made of all that is sent.
    Signs(AwsKeys),
}

/// Whether what goes together says who sends it once, and in a place that says that and nothing
/// else.
pub(super) fn check_auth(given: &Together) -> Result<(), DraftProblem> {
    let auth = &given.auth;
    if let Auth::ApiKey { name, .. } = auth {
        if name.trim().is_empty() {
            return Err(DraftProblem::NoKeyName);
        }
        if name.contains("{{") {
            return Err(DraftProblem::VariableInName { name: name.clone() });
        }
    }
    // `Host` would take the request, with the credentials that other folders give, to another of
    // the servers that are there; the others say how what is sent is read.
    const OTHERS: [&str; 6] = [
        "host",
        "content-type",
        "content-encoding",
        "connection",
        "upgrade",
        "te",
    ];
    if let Some(name) = auth.header()
        && OTHERS.contains(&name.to_ascii_lowercase().as_str())
    {
        let name = name.to_owned();
        return Err(DraftProblem::KeyInHeader { name });
    }
    if given.headers.iter().any(|row| auth.is_said_by(&row.name)) {
        return Err(DraftProblem::TwoCredentials);
    }
    Ok(())
}

/// `auth` as it is sent. `replace` gives a value with its variables replaced.
pub(super) fn written(
    auth: &Auth,
    replace: impl Fn(&str) -> Result<String, DraftProblem>,
) -> Result<Option<Written>, DraftProblem> {
    // Here, where the name is known to be the authentication's.
    let header = |name: &str, value: String| {
        let read: Result<HeaderValue, InvalidHeaderValue> =
            HeaderValue::from_bytes(value.as_bytes());
        match read {
            Ok(_) => Ok(Some(Written::Header {
                name: name.to_owned(),
                value,
            })),
            Err(_) => Err(DraftProblem::Outgoing(OutgoingProblem::NotHeaderValue {
                name: name.to_owned(),
            })),
        }
    };
    match auth {
        Auth::None => Ok(None),
        Auth::Basic { username, password } => {
            let (user, password) = (replace(username)?, replace(password)?);
            // The server would take what is after it for the start of the password (RFC 7617).
            if user.contains(':') {
                return Err(DraftProblem::ColonInUser);
            }
            header("Authorization", basic(&user, &password))
        }
        Auth::Bearer { token } => header("Authorization", format!("Bearer {}", replace(token)?)),
        Auth::ApiKey { name, value, place } => {
            let (name, value) = (name.trim(), replace(value)?);
            match place {
                ApiKeyPlace::Header => header(name, value),
                ApiKeyPlace::Query => {
                    let mut pair = form_urlencoded::Serializer::new(String::new());
                    pair.append_pair(name, &value);
                    let pair = pair.finish();
                    Ok(Some(Written::Parameter { pair }))
                }
            }
        }
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        } => {
            let keys = AwsKeys::new(
                replace(access_key)?,
                replace(secret_key)?,
                session_token.as_deref().map(&replace).transpose()?,
                &replace(region)?,
                &replace(service)?,
            );
            let not_signed = |field| DraftProblem::NotForAws { field };
            Ok(Some(Written::Signs(keys.map_err(not_signed)?)))
        }
    }
}

/// What is secret of `auth`, as it is sent, with the name that each is told by. Whoever wrote it
/// there said that it is one, whatever it looks like. `replace` gives a value with its variables
/// replaced.
pub(crate) fn secrets_of(
    auth: &Auth,
    replace: impl Fn(&str) -> Result<String, DraftProblem>,
) -> Result<Vec<(String, String)>, DraftProblem> {
    let of_the_header = |secret: String| ("Authorization".to_owned(), secret);
    Ok(match auth {
        Auth::None => Vec::new(),
        Auth::Basic { username, password } => {
            let (user, password) = (replace(username)?, replace(password)?);
            if user.is_empty() && password.is_empty() {
                return Ok(Vec::new());
            }
            let both = STANDARD.encode(format!("{user}:{password}"));
            // Some services have their key as the user.
            let secret = if password.is_empty() { user } else { password };
            vec![of_the_header(secret), of_the_header(both)]
        }
        Auth::Bearer { token } => vec![of_the_header(replace(token)?)],
        Auth::ApiKey { name, value, .. } => vec![(name.trim().to_owned(), replace(value)?)],
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            region: _,
            service: _,
        } => {
            let access_key = replace(access_key)?;
            let token = session_token.as_deref().map(&replace).transpose()?;
            let token = token.unwrap_or_default();
            // A server of AWS that refuses a signature answers with all that it was made of, and
            // with the bytes of it too: `41 4b 49 44`.
            let bytes = |text: &str| {
                let bytes: Vec<String> = text.bytes().map(|b| format!("{b:02x}")).collect();
                bytes.join(" ")
            };
            let of_the_token = |secret: String| ("X-Amz-Security-Token".to_owned(), secret);
            vec![
                of_the_header(bytes(&access_key)),
                of_the_header(bytes(&access_key).to_uppercase()),
                of_the_header(access_key),
                of_the_header(replace(secret_key)?),
                of_the_token(bytes(&token)),
                of_the_token(bytes(&token).to_uppercase()),
                of_the_token(token),
            ]
        }
    })
}

/// `Basic …`, of a user and a password in UTF-8.
pub(crate) fn basic(user: &str, password: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{user}:{password}")))
}
