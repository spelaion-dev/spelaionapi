//! Signature Version 4 of AWS, in the headers of a request: what is sent, written in the one way
//! that both sides write it, and signed with a key made of the secret one, of the day and of what
//! it is for.
//! <https://docs.aws.amazon.com/IAM/latest/UserGuide/reference_sigv-create-signed-request.html>

use std::collections::BTreeMap;
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::hmac;
use hyper::header::{AUTHORIZATION, HOST, HeaderMap, HeaderName, HeaderValue, InvalidHeaderValue};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, percent_encode};
use sha2::{Digest as _, Sha256};
use spelaion_files::Secret;

use super::super::outgoing::Outgoing;
use super::{BodyHash, hex};

const ALGORITHM: &str = "AWS4-HMAC-SHA256";
const DATE: HeaderName = HeaderName::from_static("x-amz-date");
const BODY: HeaderName = HeaderName::from_static("x-amz-content-sha256");
const TOKEN: HeaderName = HeaderName::from_static("x-amz-security-token");

/// What a name or a value of a query has encoded.
const ENCODED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// What a path has encoded: its parts, and not what separates them.
const ENCODED_IN_PATH: &AsciiSet = &ENCODED.remove(b'/');

/// Who signs, and what for. It has the secret key: it has no `Debug`.
pub(crate) struct AwsKeys {
    access_key: String,
    secret_key: Secret,
    session_token: Option<Secret>,
    region: String,
    service: String,
}

/// A field of `[auth]` that cannot be signed with. Its value is not said: it may be the secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AwsField {
    AccessKey,
    SecretKey,
    SessionToken,
    Region,
    Service,
}

impl fmt::Display for AwsField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AccessKey => "access_key",
            Self::SecretKey => "secret_key",
            Self::SessionToken => "session_token",
            Self::Region => "region",
            Self::Service => "service",
        })
    }
}

/// A request that is signed: what it is sent with, besides what it had.
pub(in crate::send) struct Signed {
    /// In their order.
    pub headers: Vec<(HeaderName, HeaderValue)>,
    /// Whoever has it, with all that was sent, could send the same again for some minutes.
    pub signature: String,
    /// Of the body that it is good for.
    pub body: BodyHash,
}

impl AwsKeys {
    /// With everything replaced. A session token that is worth nothing is none: the keys of an
    /// environment may be the ones that last.
    pub fn new(
        access_key: String,
        secret_key: String,
        session_token: Option<String>,
        region: &str,
        service: &str,
    ) -> Result<Self, AwsField> {
        // `AKIA…/20150830/eu-west-1/s3/aws4_request, SignedHeaders=…` is one header: a value with
        // what separates its parts would write another one.
        let is_key = |text: &str| {
            !text.is_empty()
                && text
                    .bytes()
                    .all(|b| b.is_ascii_graphic() && !b"/,".contains(&b))
        };
        let is_word = |text: &str| {
            !text.is_empty()
                && text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        };
        if !is_key(&access_key) {
            return Err(AwsField::AccessKey);
        }
        // Copied with a space or with the end of its line, it signs, and nobody would say why the
        // server does not take it.
        let is_cut = secret_key.trim() != secret_key || secret_key.contains(char::is_control);
        if secret_key.is_empty() || is_cut {
            return Err(AwsField::SecretKey);
        }
        let session_token = session_token.filter(|token| !token.is_empty());
        let is_token = |token: &String| token.bytes().all(|b| b.is_ascii_graphic());
        if !session_token.as_ref().is_none_or(is_token) {
            return Err(AwsField::SessionToken);
        }
        let (region, service) = (region.trim(), service.trim());
        if !is_word(region) {
            return Err(AwsField::Region);
        }
        if !is_word(service) {
            return Err(AwsField::Service);
        }
        Ok(Self {
            access_key,
            secret_key: Secret::new(secret_key),
            session_token: session_token.map(Secret::new),
            region: region.to_owned(),
            service: service.to_owned(),
        })
    }

    /// The headers that `outgoing`, whose body has that hash, is sent with at that time.
    pub(in crate::send) fn sign(
        &self,
        outgoing: &Outgoing,
        body: BodyHash,
        at: SystemTime,
    ) -> Result<Signed, InvalidHeaderValue> {
        let time = written_time(at);
        let hash = hex(&body);
        let own = self.own(&time, &hash);
        let headers = signed_headers(outgoing, &own);
        let paths = Paths::of(&self.service);
        let request = canonical(
            outgoing.method(),
            &paths.written(outgoing.target.path()),
            &written_query(outgoing.target.query().unwrap_or_default()),
            &headers,
            &hash,
        );
        let signature = self.signature(&time, &self.to_sign(&time, &request));
        let authorization = self.authorization(day(&time), &names(&headers), &signature);
        let headers = own
            .into_iter()
            .chain([(AUTHORIZATION, authorization)])
            .map(|(name, value)| {
                let mut value = HeaderValue::from_str(&value)?;
                // By HTTP/2 they are not kept in what both sides remember of the headers.
                value.set_sensitive(name == AUTHORIZATION || name == TOKEN);
                Ok((name, value))
            })
            .collect::<Result<_, InvalidHeaderValue>>()?;
        Ok(Signed {
            headers,
            signature,
            body,
        })
    }

    /// The same headers, to be shown before it is sent, with `later` in the place of what is not
    /// known until then.
    pub(crate) fn shown(&self, outgoing: &Outgoing, later: &str) -> Vec<(String, String)> {
        let own = self.own(later, later);
        let names = names(&signed_headers(outgoing, &own));
        own.into_iter()
            .chain([(AUTHORIZATION, self.authorization(later, &names, later))])
            .map(|(name, value)| (name.as_str().to_owned(), value))
            .collect()
    }

    /// The names of those headers, in their order.
    pub(crate) fn header_names(&self) -> impl Iterator<Item = String> {
        let own = self.own("", "").into_iter().map(|(name, _)| name);
        own.chain([AUTHORIZATION])
            .map(|name| name.as_str().to_owned())
    }

    /// The ones that say what the signature needs, which are signed too.
    fn own(&self, time: &str, body: &str) -> Vec<(HeaderName, String)> {
        let token = self.session_token.as_ref();
        [(DATE, time.to_owned()), (BODY, body.to_owned())]
            .into_iter()
            .chain(token.map(|token| (TOKEN, token.expose().to_owned())))
            .collect()
    }

    fn scope(&self, day: &str) -> String {
        format!("{day}/{}/{}/aws4_request", self.region, self.service)
    }

    fn to_sign(&self, time: &str, request: &[u8]) -> String {
        let scope = self.scope(day(time));
        let hash = hex(&Sha256::digest(request));
        format!("{ALGORITHM}\n{time}\n{scope}\n{hash}")
    }

    fn signature(&self, time: &str, to_sign: &str) -> String {
        let with = |key: &[u8], text: &str| {
            let key = hmac::Key::new(hmac::HMAC_SHA256, key);
            hmac::sign(&key, text.as_bytes())
        };
        let first = Secret::new(format!("AWS4{}", self.secret_key.expose()));
        let mut key = with(first.expose().as_bytes(), day(time));
        for part in [self.region.as_str(), &self.service, "aws4_request"] {
            key = with(key.as_ref(), part);
        }
        hex(with(key.as_ref(), to_sign).as_ref())
    }

    fn authorization(&self, day: &str, names: &str, signature: &str) -> String {
        let (key, scope) = (&self.access_key, self.scope(day));
        format!(
            "{ALGORITHM} Credential={key}/{scope}, SignedHeaders={names}, Signature={signature}"
        )
    }
}

/// The headers that are signed, by their names, in the order in which they are.
type Headers = BTreeMap<String, Vec<u8>>;

/// The ones of `outgoing`, its `Host` and `own`.
fn signed_headers(outgoing: &Outgoing, own: &[(HeaderName, String)]) -> Headers {
    let theirs = outgoing.headers.keys().filter(|name| !is_left_out(name));
    let mut all = Headers::new();
    for name in theirs {
        all.insert(
            name.as_str().to_owned(),
            written_values(&outgoing.headers, name),
        );
    }
    let own = own.iter().map(|(name, value)| (name, value.as_str()));
    for (name, value) in own.chain([(&HOST, outgoing.host())]) {
        all.insert(name.as_str().to_owned(), written_value(value.as_bytes()));
    }
    all
}

/// Whoever carries a request may change these, and the app writes others once it is signed: with
/// one of them in the signature, the server would refuse it. As AWS's own clients do.
fn is_left_out(name: &HeaderName) -> bool {
    const NAMES: [&str; 20] = [
        "accept",
        "accept-encoding",
        "authorization",
        "cache-control",
        "connection",
        "content-length",
        "cookie",
        "expect",
        "from",
        "keep-alive",
        "max-forwards",
        "pragma",
        "referer",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
        "user-agent",
        "via",
        "x-amzn-trace-id",
    ];
    let name = name.as_str();
    NAMES.contains(&name) || name.starts_with("proxy-") || name.starts_with("sec-")
}

/// Several of one name are one, with what each says in their order.
fn written_values(headers: &HeaderMap, name: &HeaderName) -> Vec<u8> {
    let all = headers.get_all(name).iter();
    let all: Vec<_> = all.map(|value| written_value(value.as_bytes())).collect();
    all.join(&b',')
}

/// With no spaces around it, and one where there are several.
fn written_value(value: &[u8]) -> Vec<u8> {
    let words = value.split(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'));
    let words: Vec<&[u8]> = words.filter(|word| !word.is_empty()).collect();
    words.join(&b' ')
}

fn names(headers: &Headers) -> String {
    let names: Vec<&str> = headers.keys().map(String::as_str).collect();
    names.join(";")
}

/// The request as both sides write it. A header can have what is no UTF-8.
fn canonical(method: &str, path: &str, query: &str, headers: &Headers, body: &str) -> Vec<u8> {
    let mut text = format!("{method}\n{path}\n{query}\n").into_bytes();
    for (name, value) in headers {
        text.extend_from_slice(name.as_bytes());
        text.push(b':');
        text.extend_from_slice(value);
        text.push(b'\n');
    }
    text.extend_from_slice(format!("\n{}\n{body}", names(headers)).as_bytes());
    text
}

/// How the path of a service is written to be signed.
#[derive(Clone, Copy)]
struct Paths {
    /// With what is encoded in the address encoded again.
    twice: bool,
    /// Without its empty parts, its `.` and its `..`.
    tidied: bool,
}

impl Paths {
    /// S3 has an object for each name, whatever is in it: `a//b` is not `a/b`.
    fn of(service: &str) -> Self {
        let is_s3 = matches!(
            service,
            "s3" | "s3express" | "s3-object-lambda" | "s3-outposts"
        );
        Self {
            twice: !is_s3,
            tidied: !is_s3,
        }
    }

    /// `path`, as it is sent.
    fn written(self, path: &str) -> String {
        let path = if self.tidied {
            tidied(path)
        } else {
            path.to_owned()
        };
        let bytes: Vec<u8> = if self.twice {
            path.into_bytes()
        } else {
            percent_decode_str(&path).collect()
        };
        percent_encode(&bytes, ENCODED_IN_PATH).to_string()
    }
}

fn tidied(path: &str) -> String {
    let mut kept = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                kept.pop();
            }
            part => kept.push(part),
        }
    }
    let end = if path.ends_with('/') && !kept.is_empty() {
        "/"
    } else {
        ""
    };
    format!("/{}{end}", kept.join("/"))
}

/// `query`, as it is sent, in the order of its names and then of its values, once encoded.
fn written_query(query: &str) -> String {
    let encoded = |text: &str| {
        let text = text.replace('+', " ");
        let bytes: Vec<u8> = percent_decode_str(&text).collect();
        percent_encode(&bytes, ENCODED).to_string()
    };
    let pairs = query.split('&').filter(|pair| !pair.is_empty());
    let mut pairs: Vec<(String, String)> = pairs
        .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
        .map(|(name, value)| (encoded(name), encoded(value)))
        .collect();
    pairs.sort();
    let pairs: Vec<String> = pairs
        .into_iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    pairs.join("&")
}

/// `20150830T123600Z`.
fn written_time(at: SystemTime) -> String {
    let seconds = at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let (days, second) = (seconds / 86_400, seconds % 86_400);
    // Years from March, so that a leap day is their last, in the 400 that repeat themselves.
    let days = days + 719_468;
    let (cycle, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let of_the_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * of_the_year + 2) / 153;
    let day = of_the_year - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    let year = cycle * 400 + year + next;
    let (hour, minute, second) = (second / 3_600, second / 60 % 60, second % 60);
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z")
}

/// The day of a time that is written so.
fn day(time: &str) -> &str {
    time.split('T').next().unwrap_or_default()
}

#[cfg(test)]
mod tests;
