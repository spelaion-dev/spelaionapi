//! What is sent: a request with nothing left to replace, checked before anything is connected.

use std::collections::BTreeSet;
use std::fmt;
use std::ops::Range;
use std::sync::{Arc, LazyLock};

use hyper::header::{
    ACCEPT, ACCEPT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, COOKIE, HOST, HeaderMap, HeaderName,
    HeaderValue, TRANSFER_ENCODING, USER_AGENT,
};
use hyper::http::uri::{Authority, PathAndQuery};
use hyper::{Method, Uri};
use percent_encoding::percent_decode_str;
use regex::Regex;
use url::{Host, Position, Url, form_urlencoded};

use super::payload::Payload;
use super::signing::Signs;

/// What a send without a `User-Agent` of its own says.
const OUR_NAME: &str = concat!("SpelaionAPI/", env!("CARGO_PKG_VERSION"));

/// The encodings a body is decoded from.
const DECODED: &str = "gzip, br, zstd";

/// Who a request is sent to. A connection to one is never used for another.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Server {
    pub secure: bool,
    pub host: Host<String>,
    pub port: u16,
}

impl Server {
    /// The host as it is looked up and as its certificate names it: IPv6 without its brackets.
    pub fn name(&self) -> String {
        match &self.host {
            Host::Domain(name) => name.clone(),
            Host::Ipv4(address) => address.to_string(),
            Host::Ipv6(address) => address.to_string(),
        }
    }
}

/// A request ready to be sent. What it holds may be secret: `Debug` shows only its method and
/// who it is for.
#[derive(Clone)]
pub struct Outgoing {
    pub(super) method: Method,
    pub(super) server: Server,
    /// The `Host`: the address's, or the one a header says.
    pub(super) authority: Authority,
    /// The path and the query.
    pub(super) target: PathAndQuery,
    /// Without `Host`.
    pub(super) headers: HeaderMap,
    pub(super) body: Payload,
    /// What signs it, each time that it is sent. It is for its server and for no other.
    pub(super) signs: Option<Arc<Signs>>,
}

impl fmt::Debug for Outgoing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Outgoing")
            .field("method", &self.method)
            .field("server", &self.server)
            .finish_non_exhaustive()
    }
}

/// Why a request cannot be sent. No value is repeated: it may hold a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OutgoingProblem {
    #[error("the method is not a word such as GET")]
    NotMethod,
    #[error("the address is not a whole one: it starts with http:// or https://, then a host")]
    NotAddress,
    #[error("the address has a user or a password: they go in the request's authentication")]
    CredentialsInAddress,
    #[error("`{name}` is not a header's name")]
    NotHeaderName { name: String },
    #[error("the value of the header `{name}` has a character that no header can have")]
    NotHeaderValue { name: String },
    #[error("the header `{name}` is written with the body, and says how long it is")]
    HeaderOfTheBody { name: String },
}

impl Outgoing {
    /// `headers` in their order. `User-Agent`, `Accept` and `Accept-Encoding` are added when
    /// they are not there.
    pub fn new(
        method: &str,
        address: &str,
        headers: &[(String, String)],
        body: impl Into<Payload>,
    ) -> Result<Self, OutgoingProblem> {
        let body = body.into();
        let method = read_method(method)?;
        let (server, mut authority, target) = read_address(address)?;
        let mut sent = HeaderMap::new();
        for (name, value) in headers {
            let (read, value) = read_header(name, value)?;
            if read == HOST {
                let not_value = |_| OutgoingProblem::NotHeaderValue { name: name.clone() };
                authority = Authority::try_from(value.as_bytes()).map_err(not_value)?;
            } else {
                sent.append(read, value);
            }
        }
        usual_headers(&mut sent);
        // hyper says the length of a body that has something. Some servers refuse a POST that
        // does not say it has nothing.
        let is_empty = body.has_known_len() && body.len() == 0;
        if is_empty && [Method::POST, Method::PUT, Method::PATCH].contains(&method) {
            sent.insert(CONTENT_LENGTH, HeaderValue::from_static("0"));
        }
        Ok(Self {
            method,
            server,
            authority,
            target,
            headers: sent,
            body,
            signs: None,
        })
    }

    /// Whether it goes by TLS.
    pub(crate) fn is_secure(&self) -> bool {
        self.server.secure
    }

    /// Whether it is sent to the server of `address`, which can be only the start of its own.
    pub(super) fn is_for_server_of(&self, address: &str) -> bool {
        read_address(address).is_ok_and(|(server, ..)| server == self.server)
    }

    /// The host and the port that it is sent to.
    pub(crate) fn sent_to(&self) -> (Host<String>, u16) {
        (self.server.host.clone(), self.server.port)
    }

    /// The host and the port that its `Host` names: a server that has several answers as the one
    /// that it is told. `None`: it is not one that can be read.
    pub(crate) fn said_to(&self) -> Option<(Host<String>, u16)> {
        let scheme = if self.server.secure { "https" } else { "http" };
        let read = Url::parse(&format!("{scheme}://{}", self.authority)).ok()?;
        Some((read.host()?.to_owned(), read.port_or_known_default()?))
    }

    /// `https://api.test:8443`: who it is sent to, with no path nor query.
    pub fn to(&self) -> String {
        let scheme = if self.server.secure { "https" } else { "http" };
        let Server { host, port, .. } = &self.server;
        let usual = if self.server.secure { 443 } else { 80 };
        if *port == usual {
            format!("{scheme}://{host}")
        } else {
            format!("{scheme}://{host}:{port}")
        }
    }

    /// The whole address that it is sent to, whatever its `Host` says.
    pub(crate) fn address(&self) -> String {
        format!("{}{}", self.to(), self.target)
    }

    /// Without `Host`. A value that is not text has what is in its place.
    pub(crate) fn sent_headers(&self) -> impl Iterator<Item = (String, String)> {
        self.headers.iter().map(|(name, value)| {
            let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
            (name.as_str().to_owned(), value)
        })
    }

    /// Whether the person says what goes in its `Cookie`, also with what is made when it is sent.
    pub(super) fn says_cookies(&self) -> bool {
        let signs = self.signs.as_ref();
        let made = signs.map_or_else(Vec::new, |signs| signs.header_names());
        self.headers.contains_key(COOKIE) || made.iter().any(|name| COOKIE == **name)
    }

    /// The headers that it is signed with, which are not among those, with `later` in the place of
    /// what is not known until it is sent.
    pub(crate) fn signed_headers(&self, later: &str) -> Vec<(String, String)> {
        let signs = self.signs.as_ref();
        signs.map_or_else(Vec::new, |signs| signs.shown_headers(self, later))
    }

    /// The same of what it is signed with at the end of its query: `&name=value`.
    pub(crate) fn signed_parameter(&self, later: &str) -> Option<String> {
        let pair = self.signs.as_ref()?.shown_parameter(later)?;
        Some(format!("{}{pair}", self.before_a_parameter()))
    }

    /// With `pair`, which is encoded, at the end of its query.
    pub(super) fn with_parameter(&self, pair: &str) -> Result<Self, hyper::http::Error> {
        let target = format!("{}{}{pair}", self.target, self.before_a_parameter());
        Ok(Self {
            target: PathAndQuery::try_from(target)?,
            ..self.clone()
        })
    }

    fn before_a_parameter(&self) -> &'static str {
        match self.target.query() {
            None => "?",
            Some(query) if query.is_empty() || query.ends_with('&') => "",
            Some(_) => "&",
        }
    }

    /// What its `Host` says.
    pub(crate) fn host(&self) -> &str {
        self.authority.as_str()
    }

    /// Its query, decoded.
    pub(crate) fn sent_query(&self) -> impl Iterator<Item = (String, String)> {
        let query = self.target.query().unwrap_or_default();
        form_urlencoded::parse(query.as_bytes()).into_owned()
    }

    /// The fields of its body, if it is a form: the ones that are written, and not a file.
    pub(crate) fn sent_fields(&self) -> Vec<(String, String)> {
        let kind = self.headers.get(CONTENT_TYPE);
        let kind = kind.map(|kind| String::from_utf8_lossy(kind.as_bytes()).to_ascii_lowercase());
        let kind = kind.unwrap_or_default();
        if kind.contains("application/x-www-form-urlencoded") {
            let written = self.body.written();
            form_urlencoded::parse(&written).into_owned().collect()
        } else if kind.contains("multipart/form-data") {
            fields_of_parts(&String::from_utf8_lossy(&self.body.written()))
        } else {
            Vec::new()
        }
    }

    pub(crate) fn body(&self) -> &Payload {
        &self.body
    }

    pub fn method(&self) -> &str {
        self.method.as_str()
    }

    #[cfg(test)]
    pub(crate) fn body_text(&self) -> String {
        String::from_utf8(self.body.read()).unwrap()
    }

    /// The whole address that it is sent to, as a proxy is asked for it.
    pub(super) fn whole_for_proxy(&self) -> Result<Uri, hyper::http::Error> {
        Ok(Uri::try_from(self.address())?)
    }

    /// The whole address, as HTTP/2 wants it.
    pub(crate) fn whole(&self) -> Result<Uri, hyper::http::Error> {
        let scheme = if self.server.secure { "https" } else { "http" };
        Uri::builder()
            .scheme(scheme)
            .authority(self.authority.clone())
            .path_and_query(self.target.clone())
            .build()
    }
}

/// Where the name of a part is, in its headers. `piece` is there in one that comes in several. Some
/// servers put a line together with the one before, though it starts in the middle of a word.
static NAME_OF_PART: LazyLock<Regex> = LazyLock::new(|| {
    let name = r"(?<name>n~a~m~e)~(?<piece>\*\d+)?\*?[ \t]*~=".replace('~', r"(?:\r?\n)?");
    Regex::new(&format!(r"(?i)[^\w\-]{name}")).expect("a regular expression")
});

/// What some servers take for the name of a part that has no other.
static ID_OF_PART: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)content-id[ \t]*:").expect("a regular expression"));

/// The line with nothing that ends the headers of a part, as each server takes it: with spaces or
/// without them, and with the same end in both lines or with any. They are looked for apart, as one
/// that some take can come before the one that others do. Only the first of each counts, so `\n\n`
/// is apart too: the others also find it, but after one that not all servers take. The last one is
/// what all of them take.
static ENDS_OF_HEADERS: LazyLock<[Regex; 8]> = LazyLock::new(|| {
    [
        r"\r?\n[ \t]*\r?\n",
        r"\r?\n\r?\n",
        r"\n[ \t]*\n",
        r"\n\n",
        r"\r[ \t]*\r",
        r"\r\r",
        r"\r\n[ \t]*\r\n",
        r"\r\n\r\n",
    ]
    .map(|end| Regex::new(end).expect("a regular expression"))
});

/// What a part has to say for a server to take a name from it.
static DISPOSITION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("(?i)content-disposition").expect("a regular expression"));

/// The name of each part of a `multipart/form-data`, and the start of the first line of what it has.
/// A person can write one with no quotes, or with `\n` alone, and servers do not agree on what they
/// take: where they may read two things, both are here. One whose name is not known is there as
/// `_method`, the name that matters.
fn fields_of_parts(body: &str) -> Vec<(String, String)> {
    /// Longer than any name that matters, however it is written. In one line there can be thousands
    /// that nothing closes, and each would have the rest of it.
    const MOST: usize = 128;
    let ends = (*ENDS_OF_HEADERS).each_ref().map(|end| {
        let all = end.find_iter(body).map(|end| end.range());
        all.collect::<Vec<_>>()
    });
    let [.., strict] = &ends;
    let dispositions = DISPOSITION.find_iter(body);
    let dispositions: Vec<_> = dispositions.map(|found| found.start()).collect();
    // The page that a field has may have names too. Only what all the servers that read it take for
    // the end of the headers counts here: in one with no `\r\n\r\n`, that is `\n\n`.
    let sure: Vec<_> = match &**strict {
        [] => body.match_indices("\n\n").map(|(at, _)| at + 2).collect(),
        strict => strict.iter().map(|end| end.end).collect(),
    };
    let is_in_headers = |at: usize| {
        let start = sure.partition_point(|end| *end <= at);
        let start = start.checked_sub(1).map_or(0, |last| sure[last]);
        let said = dispositions.partition_point(|one| *one < at);
        said.checked_sub(1)
            .is_some_and(|last| dispositions[last] >= start)
    };
    let mut fields = Vec::new();
    // Where the values start of the parts whose name is not known.
    let mut unknown = BTreeSet::new();
    let names = NAME_OF_PART.captures_iter(body).filter_map(|found| {
        let is_piece = found.name("piece").is_some();
        // Not what is before it, which can be the end of the headers.
        let start = found.name("name")?.start();
        is_in_headers(start).then_some((found.get_match(), is_piece))
    });
    // A part may have nothing but this one: it counts wherever it is.
    let ids = ID_OF_PART.find_iter(body).map(|found| (found, false));
    for (found, is_piece) in names.chain(ids) {
        let rest = body[found.end()..].trim_start_matches([' ', '\t', '=']);
        let (rest, is_end): (_, fn(char) -> bool) = match rest.strip_prefix(['"', '\'']) {
            // After `UTF-8`, `name*=` has two of the others. Only in these: many names that nothing
            // closes would each have the rest of the line.
            Some(quoted) if rest.starts_with('"') && found.as_str().contains('*') => {
                (quoted.trim_start(), |c| matches!(c, '"' | '\r' | '\n'))
            }
            Some(quoted) => (quoted.trim_start(), |c| {
                matches!(c, '"' | '\'' | '\r' | '\n')
            }),
            None => (rest, |c| c == ';' || c.is_whitespace()),
        };
        let near = rest.char_indices().nth(MOST);
        let near = &rest[..near.map_or(rest.len(), |(at, _)| at)];
        let name = near.split(is_end).next().unwrap_or_default();
        let is_whole = name.len() < near.len() || near.len() == rest.len();
        let after = body.len() - rest.len() + name.len();
        let next = |ends: &Vec<Range<usize>>| {
            let next = ends.partition_point(|end| end.start < after);
            ends.get(next).map(|end| end.end)
        };
        // After the one that all of them take there is only what the field has.
        let last = next(strict).unwrap_or(body.len());
        let ends = ends.iter().filter_map(next);
        let ends: BTreeSet<_> = ends.filter(|end| *end <= last).collect();
        // Servers do not put the pieces together alike, and nearly nobody writes one so.
        if is_piece || !is_whole {
            unknown.extend(ends);
            continue;
        }
        let mut names = names_read_in(name);
        if near[name.len()..].starts_with(['\r', '\n']) {
            match name_in_lines(near, is_end) {
                Some(joined) => names.extend(names_read_in(&joined)),
                None if near.len() < rest.len() => unknown.extend(ends.iter().copied()),
                None => {}
            }
        }
        for end in ends {
            let line = start_of_line(&body[end..]);
            fields.extend(names.iter().map(|name| (name.clone(), line.clone())));
        }
    }
    let unknown = unknown.into_iter();
    fields.extend(unknown.map(|end| ("_method".to_owned(), start_of_line(&body[end..]))));
    fields
}

/// What servers can take `written` for: as it is, and without what some take off, which is a `\` before
/// a letter, `%5F`, the `UTF-8''` of a `name*=`, and all that comes after what ends a name for them.
fn names_read_in(written: &str) -> BTreeSet<String> {
    const ENDS: [char; 5] = ['"', '\'', '[', ';', '='];
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    if written.chars().all(is_plain) {
        return BTreeSet::from([written.to_owned()]);
    }
    let plain = written.replace('\\', "");
    let own = plain.rsplit('\'').next().unwrap_or_default();
    let read = percent_decode_str(own).decode_utf8_lossy().into_owned();
    let start = |text: &str| text.split(ENDS).next().unwrap_or_default().to_owned();
    let starts = [start(&plain), start(&read)];
    let starts = starts.into_iter().filter(|start| !start.is_empty());
    let mut names = BTreeSet::from_iter(starts);
    names.extend([written.to_owned(), read]);
    names
}

/// The name that `text` starts with when its lines, up to one with nothing, are read as one. `None`:
/// it does not end there.
fn name_in_lines(text: &str, is_end: fn(char) -> bool) -> Option<String> {
    let mut name = String::new();
    let mut is_after_end = false;
    for letter in text.chars() {
        match letter {
            '\n' if is_after_end => return Some(name),
            '\n' => is_after_end = true,
            '\r' => {}
            ' ' | '\t' | '=' | '"' | '\'' if name.is_empty() => is_after_end = false,
            _ if is_end(letter) => return Some(name),
            _ => {
                is_after_end = false;
                name.push(letter);
            }
        }
    }
    None
}

/// The first line of `text` or, of a long one, its start and `…`, so that it is never taken for a
/// whole one: `GET`, many spaces and `DELETE` is no `GET`. Nothing after that is looked at, as many
/// names can have the same line.
fn start_of_line(text: &str) -> String {
    /// Longer than any method.
    const MOST: usize = 64;
    // One more may be the `\r` that ends a whole one, and another its `\n`.
    let until = |many: usize| {
        text.char_indices()
            .nth(many)
            .map_or(text.len(), |(at, _)| at)
    };
    let near = &text[..until(MOST + 2)];
    let line = near.lines().next().unwrap_or_default();
    if line.len() <= until(MOST) {
        line.to_owned()
    } else {
        format!("{}…", &text[..until(MOST)])
    }
}

pub(crate) fn read_method(method: &str) -> Result<Method, OutgoingProblem> {
    Method::from_bytes(method.as_bytes()).map_err(|_| OutgoingProblem::NotMethod)
}

/// The name of a header that a person wrote, also of one whose value is made later. None can write
/// another one, nor what says how long the body is.
pub(super) fn read_header_name(name: &str) -> Result<HeaderName, OutgoingProblem> {
    let own = || name.to_owned();
    let read = HeaderName::from_bytes(name.as_bytes())
        .map_err(|_| OutgoingProblem::NotHeaderName { name: own() })?;
    if read == CONTENT_LENGTH || read == TRANSFER_ENCODING {
        return Err(OutgoingProblem::HeaderOfTheBody { name: own() });
    }
    Ok(read)
}

/// A header that a person wrote.
pub(crate) fn read_header(
    name: &str,
    value: &str,
) -> Result<(HeaderName, HeaderValue), OutgoingProblem> {
    let read = read_header_name(name)?;
    // Bytes and not text: a value outside ASCII goes as UTF-8.
    let value =
        HeaderValue::from_bytes(value.as_bytes()).map_err(|_| OutgoingProblem::NotHeaderValue {
            name: name.to_owned(),
        })?;
    Ok((read, value))
}

/// Adds the ones that every request has, when they are not there.
pub(super) fn usual_headers(headers: &mut HeaderMap) {
    for (name, value) in [
        (USER_AGENT, OUR_NAME),
        (ACCEPT, "*/*"),
        (ACCEPT_ENCODING, DECODED),
    ] {
        headers
            .entry(name)
            .or_insert_with(|| HeaderValue::from_static(value));
    }
}

pub(super) fn read_address(
    address: &str,
) -> Result<(Server, Authority, PathAndQuery), OutgoingProblem> {
    let not_address = || OutgoingProblem::NotAddress;
    let address = address.trim();
    // `localhost:3000` would be read as the scheme `localhost`, and `http:/a` corrected.
    let starts = |with: &str| {
        address
            .get(..with.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(with))
    };
    if !starts("http://") && !starts("https://") {
        return Err(not_address());
    }
    let read = Url::parse(address).map_err(|_| not_address())?;
    if !read.username().is_empty() || read.password().is_some() {
        return Err(OutgoingProblem::CredentialsInAddress);
    }
    let server = Server {
        secure: read.scheme() == "https",
        host: read.host().ok_or_else(not_address)?.to_owned(),
        port: read.port_or_known_default().ok_or_else(not_address)?,
    };
    // Without the port when it is the scheme's own, as every browser says it.
    let authority = Authority::try_from(&read[Position::BeforeHost..Position::AfterPort])
        .map_err(|_| not_address())?;
    // What is after `#` is for who reads the answer: it is never sent.
    let target = PathAndQuery::try_from(&read[Position::BeforePath..Position::AfterQuery])
        .map_err(|_| not_address())?;
    Ok((server, authority, target))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(address: &str) -> Outgoing {
        Outgoing::new("GET", address, &[], "").unwrap()
    }

    fn row(name: &str, value: &str) -> (String, String) {
        (name.to_owned(), value.to_owned())
    }

    #[test]
    fn an_address_says_who_and_what() {
        for (address, secure, host, port, authority, target) in [
            (
                "http://localhost:3000",
                false,
                "localhost",
                3000,
                "localhost:3000",
                "/",
            ),
            (
                " HTTPS://API.example.com:443/v1/a b?q=ñ&r={x}#part ",
                true,
                "api.example.com",
                443,
                "api.example.com",
                "/v1/a%20b?q=%C3%B1&r={x}",
            ),
            (
                "http://[::1]:8080/x",
                false,
                "::1",
                8080,
                "[::1]:8080",
                "/x",
            ),
            (
                "http://127.0.0.1/?",
                false,
                "127.0.0.1",
                80,
                "127.0.0.1",
                "/?",
            ),
        ] {
            let read = to(address);
            assert_eq!(read.server.secure, secure, "{address}");
            assert_eq!(read.server.name(), host, "{address}");
            assert_eq!(read.server.port, port, "{address}");
            assert_eq!(read.authority, authority, "{address}");
            assert_eq!(read.target, target, "{address}");
        }
    }

    #[test]
    fn what_is_not_a_whole_address_is_refused() {
        for address in [
            "",
            "localhost:3000",
            "/v1/users",
            "ftp://example.com",
            "http:/example.com",
            "http://",
            "http://a b/",
            "http://example.com:99999/",
            "file:///etc/passwd",
        ] {
            assert_eq!(
                Outgoing::new("GET", address, &[], "").unwrap_err(),
                OutgoingProblem::NotAddress,
                "{address}"
            );
        }
        for address in ["http://ana@example.com", "https://ana:hunter2@example.com/"] {
            assert_eq!(
                Outgoing::new("GET", address, &[], "").unwrap_err(),
                OutgoingProblem::CredentialsInAddress
            );
        }
    }

    #[test]
    fn a_header_cannot_write_another_one_nor_the_body_s() {
        let refused = |name: &str, value: &str| {
            Outgoing::new("GET", "http://a", &[row(name, value)], "").unwrap_err()
        };
        assert_eq!(
            refused("X-A", "1\r\nAuthorization: x"),
            OutgoingProblem::NotHeaderValue { name: "X-A".into() }
        );
        assert_eq!(
            refused("X-A: 1\r\nX-B", "2"),
            OutgoingProblem::NotHeaderName {
                name: "X-A: 1\r\nX-B".into()
            }
        );
        assert_eq!(
            refused("Host", "a/b"),
            OutgoingProblem::NotHeaderValue {
                name: "Host".into()
            }
        );
        for name in ["content-length", "Transfer-Encoding"] {
            assert_eq!(
                refused(name, "3"),
                OutgoingProblem::HeaderOfTheBody { name: name.into() }
            );
        }
        assert_eq!(
            Outgoing::new("GET /x HTTP/1.1\r\n", "http://a", &[], "").unwrap_err(),
            OutgoingProblem::NotMethod
        );
    }

    #[test]
    fn ours_are_added_only_when_they_are_not_there() {
        let read = Outgoing::new(
            "POST",
            "http://a",
            &[
                row("accept", "text/csv"),
                row("X-A", "1"),
                row("x-a", "2"),
                row("Host", "b:81"),
            ],
            "",
        )
        .unwrap();
        assert_eq!(read.headers[ACCEPT], "text/csv");
        assert_eq!(read.headers[USER_AGENT], OUR_NAME);
        assert_eq!(read.headers[CONTENT_LENGTH], "0");
        assert_eq!(
            read.headers.get_all("x-a").iter().collect::<Vec<_>>(),
            ["1", "2"]
        );
        assert_eq!(read.authority, "b:81");
        assert_eq!(read.server.name(), "a");
        assert!(!read.headers.contains_key(HOST));
        assert!(!to("http://a").headers.contains_key(CONTENT_LENGTH));
    }

    /// Servers do not agree on how strict they are with what a person wrote.
    #[test]
    fn a_field_of_a_multipart_is_found_however_it_is_written() {
        for (head, value) in [
            (
                "Content-Disposition: form-data; name=\"_method\"\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=\"_method\"\n\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=_method\r\n\r\n",
                "DELETE",
            ),
            ("content-disposition: form-data;name=_method\n\n", "DELETE"),
            (
                "Content-Disposition: form-data; NAME='_method'\n\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name = \"_method\"\n\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data;\r\n\tname=\"_method\"\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=_method; x=y\nX-A: b\n \n",
                "DELETE",
            ),
            // Its file has the name of a field.
            (
                "Content-Disposition: form-data; name=\"_method\"; filename=\"a name=b\"\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=\"_method\"\r\n\r\n\r\n",
                "",
            ),
            // In pieces, in any order.
            (
                "Content-Disposition: form-data; name*0=\"_met\"; name*1=\"hod\"\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name*1=hod; name*0*=UTF-8''%5Fmet\n\n",
                "DELETE",
            ),
            // With nothing before it that there usually is.
            ("Content-Disposition:name=_method\r\n\r\n", "DELETE"),
            (
                "Content-Disposition: form-data; x=\"\"name=\"_method\"\r\n\r\n",
                "DELETE",
            ),
            ("Content-ID: _method\r\n\r\n", "DELETE"),
            // With nothing that ends the quotes, and after another name with none.
            (
                "Content-Disposition: form-data; name=\"_method\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=\" name=\"_method\"\r\n\r\n",
                "DELETE",
            ),
            // What ends the name for some servers, and is a part of it for others.
            (
                "Content-Disposition: form-data; name=_method\"\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=_method'\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=_method[\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=_method[]\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=_method=x\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=\"_method;\"\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=\"%5Fmethod;x\"\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name==_method\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name= =\"_method\"\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name==_method; a=b\r\n\r\n",
                "DELETE",
            ),
            // A line that goes on in the next one, wherever it is cut.
            (
                "Content-Disposition: form-data; na\nme=_method\n\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; n\r\name\r\n=\"_method\"\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=\"_met\r\nhod\"\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=_met\nhod\n\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=\r\n\"_method\"\r\n\r\n",
                "DELETE",
            ),
            // What ends the headers for one server is a part of them for another.
            (
                "Content-Disposition: form-data; name=\"_method\"\n\r\nGET\n \nGET\n\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=\"_method\"\n\nGET\r\n\r\n",
                "DELETE",
            ),
            (
                "Content-Disposition: form-data; name=\"_method\"\n\nPUT\r\n\r\n",
                "PUT",
            ),
        ] {
            let body = format!(
                "--x\nContent-Disposition: form-data; name=a\n\nb\n--x\n{head}DELETE\n--x--"
            );
            let kind = row("Content-Type", "multipart/form-data; boundary=x");
            let read = Outgoing::new("GET", "http://a", &[kind], body).unwrap();
            let fields = read.sent_fields();
            assert!(fields.contains(&row("a", "b")), "{head:?}: {fields:?}");
            assert!(
                fields.contains(&row("_method", value)),
                "{head:?}: {fields:?}"
            );
        }
    }

    fn parts(body: String) -> Vec<(String, String)> {
        let kind = row("Content-Type", "multipart/form-data; boundary=x");
        let read = Outgoing::new("GET", "http://a", &[kind], body).unwrap();
        read.sent_fields()
    }

    #[test]
    fn a_name_in_what_a_field_has_is_no_field() {
        let part = |name: &str, has: &str| {
            format!("--x\r\nContent-Disposition: form-data; {name}\r\n\r\n{has}\r\n")
        };
        let page = "<form>\r\n<input name=\"_method\">\r\n</form>";
        let fields = parts(part("name=page", page) + &part("name=title", "Hello"));
        assert!(
            !fields.iter().any(|(name, _)| name == "_method"),
            "{fields:?}"
        );
        assert!(fields.contains(&row("title", "Hello")), "{fields:?}");
        let mail = "Content-ID: <a@b.test>\r\n\r\n<input name*0=\"_met\" name=\"_method\">";
        let fields = parts(part("name=mail", mail));
        assert!(
            !fields.iter().any(|(name, _)| name == "_method"),
            "{fields:?}"
        );
        // Also when it is the first that it has, and in a form written with `\n` alone.
        for text in ["name*0=\"_met\"", "name=_method", "=_method"] {
            let fields = parts(part("name=text", text) + &part("name=title", "Hello"));
            assert_eq!(fields, [row("text", text), row("title", "Hello")]);
        }
        let head = "--x\nContent-Disposition: form-data; name=page\n\n";
        let next = "--x\nContent-Disposition: form-data; name=title\n\nHello";
        let page = "<form>\n<input name=\"_method\">";
        let fields = parts(format!("{head}{page}\n{next}\n--x--"));
        assert_eq!(fields, [row("page", "<form>"), row("title", "Hello")]);
        // It is one where servers may not agree on where the headers end, or for one that reads
        // what the field has as another part.
        for body in [
            "--x\r\nContent-Disposition: form-data;\n\n name=_method\r\n\r\nDELETE".to_owned(),
            part(
                "name=page",
                "\n--x\nContent-Disposition: form-data; name=_method\n\nDELETE",
            ),
        ] {
            assert!(
                parts(body.clone()).contains(&row("_method", "DELETE")),
                "{body:?}"
            );
        }
    }

    /// Made on purpose, they would take all the memory.
    #[test]
    fn many_names_that_nothing_closes_do_not_each_have_the_rest_of_the_line() {
        const LONG: usize = 500_000;
        // Each name of the last one is as long as one that is read can be.
        let nearly = format!("{};", "content-id:".repeat(11));
        for name in [
            "content-id:",
            "=name=",
            "=name*0=",
            "=name*=",
            "content-id:'",
            "content-id:%41",
            "name*=\"'",
            &nearly,
        ] {
            let line = name.repeat(LONG / name.len());
            let body = format!("--x\r\nContent-Disposition: {line}\r\n\r\nDELETE\r\n--x--");
            let fields = parts(body);
            let all: usize = fields
                .iter()
                .map(|(name, line)| name.len() + line.len())
                .sum();
            assert!(all < 10 * LONG, "{name}: {all}");
            assert!(fields.iter().any(|(_, line)| line == "DELETE"), "{name}");
        }
    }

    #[test]
    fn a_name_that_is_too_long_to_be_read_is_taken_for_the_one_that_matters() {
        let named = |name: &str| {
            let says = format!("Content-Disposition: form-data; name=\"{name}\"");
            parts(format!("--x\r\n{says}\r\n\r\nDELETE\r\n--x--"))
        };
        let most = "a".repeat(128);
        assert_eq!(named(&most[1..]), [row(&most[1..], "DELETE")]);
        for long in [format!("{most}a"), format!("_method\0{most}")] {
            assert_eq!(named(&long), [row("_method", "DELETE")], "{long}");
        }
        let far = format!("name=\r\n{}_method", " ".repeat(200));
        let fields = parts(format!(
            "--x\r\nContent-Disposition: form-data; {far}\r\n\r\nDELETE\r\n--x--"
        ));
        assert_eq!(fields, [row("", "DELETE"), row("_method", "DELETE")]);
    }

    #[test]
    fn a_part_that_has_only_an_id_is_a_field() {
        for body in [
            "--x\r\nContent-ID: _method\r\n\r\nDELETE\r\n--x--",
            "--x\r\ncontent-id:\"_method\"\r\n\r\nDELETE\r\n--x--",
        ] {
            let fields = parts(body.to_owned());
            assert_eq!(fields, [row("_method", "DELETE")], "{body:?}");
        }
    }

    #[test]
    fn each_line_that_may_end_the_headers_is_looked_at() {
        for (after, values) in [
            ("\r\rGET\n\nDELETE", &["GET", "DELETE"][..]),
            ("\r\rGET\r\n\r\nDELETE", &["GET", "DELETE"]),
            ("\n \nGET\n\nDELETE", &["GET", "DELETE"]),
            ("\r\n\t\r\nGET\r\n\r\nDELETE", &["GET", "DELETE"]),
            ("\n\nGET\r\n\r\nDELETE", &["GET", "DELETE"]),
            ("\r\rA\n \nB\n\nC\r\n\r\nD", &["A", "B", "C", "D"]),
            // One that takes only two that are the same.
            ("\n\r\nGET\n\nDELETE", &["GET", "DELETE"]),
            (
                "\r \rGET\r\rDELETE\r\n\r\nGET",
                &["GET\r\rDELETE", "DELETE", "GET"],
            ),
            ("\n \r\nA\n \nB\r\n \r\nC", &["A", "B", "C"]),
            // After the one that all of them take there is only what the field has.
            ("\r\n\r\nGET\r\n\r\rDELETE", &["GET"]),
            ("\r\n\r\nGET\n\nDELETE", &["GET"]),
        ] {
            let head = "Content-Disposition: form-data; name=\"_method\"";
            let fields = parts(format!("{head}{after}"));
            let read: Vec<_> = fields.iter().map(|(_, value)| value.as_str()).collect();
            assert_eq!(read, values, "{after:?}");
        }
    }

    /// A team's folder can bring the body, of any length. All of its names have the same line after
    /// them: with a copy for each, one of 1 MB took 85 GB.
    #[test]
    fn many_names_before_one_line_do_not_fill_the_memory() {
        let names = 2_000;
        for (name, line) in [
            (";name=a", "x"),
            (";name=\"a\"", "ñ"),
            // Quotes that nothing closes before the next one.
            (";name*='", "x"),
            (";name*=\"", "x"),
            (";name*=\"'", "x"),
            // As an XML has them, with a JSON in one line after.
            ("<a name=\"a\"/>", "{\"a\":1},"),
        ] {
            let body = format!(
                "Content-Disposition: {};\r\n\r\n{}",
                name.repeat(names),
                line.repeat(64 * 1024 / line.len())
            );
            let len = body.len();
            let fields = parts(body);
            assert!(fields.len() >= names, "{name}: {}", fields.len());
            let kept: usize = fields
                .iter()
                .map(|(name, value)| name.len() + value.len())
                .sum();
            assert!(kept < 10 * len, "{name}: {kept} bytes of a body of {len}");
        }
    }

    #[test]
    fn a_long_value_is_cut_and_says_so() {
        let value_of = |value: &str| {
            let head = "--x\r\nContent-Disposition: form-data; name=a\r\n\r\n";
            let fields = parts(format!("{head}{value}\r\n--x--"));
            fields[0].1.clone()
        };
        for whole in ["", "DELETE", " delete ", &"x".repeat(64), &"ñ".repeat(60)] {
            assert_eq!(value_of(whole), whole);
        }
        for long in [
            "x".repeat(65),
            "ñ".repeat(1_000),
            format!("GET{}", " ".repeat(62)),
        ] {
            let start: String = long.chars().take(64).collect();
            assert_eq!(value_of(&long), format!("{start}…"));
        }
        // With no line after it, the body ends with it.
        for body in ["name=a\n\nGET", "name=a\n\nGET\r\n"] {
            assert_eq!(
                parts(format!("Content-Disposition: form-data;{body}"))[0].1,
                "GET"
            );
        }
    }

    #[test]
    fn debug_shows_nothing_that_may_be_secret() {
        let read = Outgoing::new(
            "GET",
            "http://a/hunter2?k=hunter2",
            &[row("X-Key", "hunter2")],
            "hunter2",
        )
        .unwrap();
        assert!(!format!("{read:?}").contains("hunter2"));
    }
}
