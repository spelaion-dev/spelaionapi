//! What signs a request when it is sent, and what it is sent with then: a signature made of all of
//! it, or a token that says who sends it and until when. Neither a key nor what is made with one is
//! told in any error, and what is made is noted (`sent_secrets`) before it is sent. Kept apart so
//! that a change here needs a person (`.github/CODEOWNERS`).

mod aws;
mod jwt;

use std::time::SystemTime;

use hyper::header::{HeaderName, HeaderValue, InvalidHeaderValue};
use url::form_urlencoded;

use super::outgoing::Outgoing;

pub use aws::AwsField;
pub(crate) use aws::AwsKeys;
pub use jwt::JwtProblem;
pub(super) use jwt::{Jwt, Says};

/// The SHA-256 of a body.
pub(super) type BodyHash = [u8; 32];

/// What signs a request, each time that it is sent. It has a key: it has no `Debug`.
pub(crate) enum Signs {
    Aws(AwsKeys),
    /// A token, and where it goes.
    Jwt(Box<Jwt>, Goes),
}

/// Where a token goes, and what is written before it.
pub(super) enum Goes {
    Header { name: HeaderName, before: String },
    Parameter { name: String, before: String },
}

/// What a request is sent with, besides what it has.
pub(super) struct Signed {
    /// In their order.
    pub headers: Vec<(HeaderName, HeaderValue)>,
    /// `name=value`, encoded, for the end of the query.
    pub parameter: Option<String>,
    /// Whoever has one of these could send the same again, or something else, while it lasts.
    pub secrets: Vec<String>,
    /// Of the body that it is good for, if it is for one alone.
    pub body: Option<BodyHash>,
}

/// It could not be signed. It never happens with a key that was read.
#[derive(Debug)]
pub(super) struct NotSigned;

impl From<InvalidHeaderValue> for NotSigned {
    fn from(_: InvalidHeaderValue) -> Self {
        Self
    }
}

/// A token that was just made.
struct Token {
    whole: String,
    /// The end of it, which is not said with what it signs.
    signature: String,
}

impl Signs {
    /// Whether the body has to be read to sign it.
    pub(super) fn reads_the_body(&self) -> bool {
        match self {
            Self::Aws(_) => true,
            Self::Jwt(..) => false,
        }
    }

    /// `body` is the hash of what `outgoing` has, if it was read.
    pub(super) fn sign(
        &self,
        outgoing: &Outgoing,
        body: Option<BodyHash>,
        at: SystemTime,
    ) -> Result<Signed, NotSigned> {
        match self {
            Self::Aws(keys) => keys.sign(outgoing, body.ok_or(NotSigned)?, at),
            Self::Jwt(token, goes) => {
                let token = token.sign(at)?;
                let (headers, parameter) = match goes {
                    Goes::Header { name, before } => {
                        let mut value = HeaderValue::from_str(&format!("{before}{}", token.whole))?;
                        // By HTTP/2 it is not kept in what both sides remember of the headers.
                        value.set_sensitive(true);
                        (vec![(name.clone(), value)], None)
                    }
                    Goes::Parameter { name, before } => {
                        let pair = pair(name, &format!("{before}{}", token.whole));
                        (Vec::new(), Some(pair))
                    }
                };
                // Who shows its bytes shows it too.
                let bytes = hex(token.whole.as_bytes());
                Ok(Signed {
                    headers,
                    parameter,
                    secrets: vec![bytes.to_uppercase(), bytes, token.whole, token.signature],
                    body: None,
                })
            }
        }
    }

    /// The headers that it is sent with, to be shown before, with `later` in the place of what is
    /// not known until then.
    pub(super) fn shown_headers(&self, outgoing: &Outgoing, later: &str) -> Vec<(String, String)> {
        match self {
            Self::Aws(keys) => keys.shown(outgoing, later),
            Self::Jwt(_, Goes::Header { name, before }) => {
                vec![(name.as_str().to_owned(), format!("{before}{later}"))]
            }
            Self::Jwt(_, Goes::Parameter { .. }) => Vec::new(),
        }
    }

    /// The same of the parameter, encoded.
    pub(super) fn shown_parameter(&self, later: &str) -> Option<String> {
        match self {
            Self::Aws(_) | Self::Jwt(_, Goes::Header { .. }) => None,
            Self::Jwt(_, Goes::Parameter { name, before }) => {
                Some(pair(name, &format!("{before}{later}")))
            }
        }
    }

    /// The names of those headers, in their order.
    pub(super) fn header_names(&self) -> Vec<String> {
        match self {
            Self::Aws(keys) => keys.header_names().collect(),
            Self::Jwt(_, Goes::Header { name, .. }) => vec![name.as_str().to_owned()],
            Self::Jwt(_, Goes::Parameter { .. }) => Vec::new(),
        }
    }

    /// Whether `query` has already what it would write there: a server that points to another of
    /// its addresses can say it itself.
    pub(super) fn is_in(&self, query: &str) -> bool {
        match self {
            Self::Aws(_) | Self::Jwt(_, Goes::Header { .. }) => false,
            Self::Jwt(_, Goes::Parameter { name, .. }) => {
                form_urlencoded::parse(query.as_bytes()).any(|(own, _)| own == name.as_str())
            }
        }
    }
}

fn pair(name: &str, value: &str) -> String {
    let mut pair = form_urlencoded::Serializer::new(String::new());
    pair.append_pair(name, value);
    pair.finish()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
