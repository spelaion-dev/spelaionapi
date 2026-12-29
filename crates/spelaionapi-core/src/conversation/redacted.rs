//! A conversation without its secrets: the ones that the send had, wherever they are, and what may
//! be one in what either side says. Only what is made here can be seen or copied. Kept apart so
//! that a change here needs a person (`.github/CODEOWNERS`).

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use sha2::{Digest as _, Sha256};
use url::form_urlencoded;

use super::{
    Certificate, CertificateSays, Conversation, Exchange, Head, Opened, Piece, SentBody, Text, Tls,
};
use crate::known_secrets::{HIDDEN, KnownSecrets, MOST_PLACES};
use crate::secrets::{
    Found, by_shape, in_address, in_order, may_be_secret, pairs_of, places_in_text,
    places_in_value, replaced, said_alone, value_of_cookie,
};
use crate::send::{self, Agreed, Line, Lines, Overheard, Reached, SentSecrets, Way, says};

/// What is shown of a body, in bytes. What is kept past it lets what has the shape of a secret there
/// be known for one.
const MOST_BODY: usize = 64 * 1024;

/// How many texts are looked for because a server gave them. It decides how many there are, and
/// each one is looked for in all that it says.
const MOST_GIVEN: usize = 2_000;

/// The longest name that is told of what is hidden. Whoever writes a text decides how long it is.
const LONGEST_NAME: usize = 100;

impl Conversation {
    /// What was `overheard` in a send that had the secrets that are `known`, and the ones that were
    /// `sent` with it or told on its way.
    pub(crate) fn of(overheard: &Overheard, known: &KnownSecrets, sent: &SentSecrets) -> Self {
        let exchanges = overheard.exchanges();
        let mut known = known.clone();
        sent.add_told_to(&mut known);

        // What is said by the name of a header may come back in another place, as it went.
        let lower = known.in_lower();
        for line in exchanges.iter().flat_map(|exchange| &exchange.sent.lines) {
            if let Line::Header { name, .. } = line
                && says_one(&lower, name)
            {
                known.add_written("", name);
            }
        }
        let are_all = learn_given(&mut known, &exchanges, &sent.cookies());
        let mut hiding = Hiding {
            can_tell: are_all && known.can_be_found(),
            lower: known.in_lower(),
            known,
            left: MOST_PLACES,
            is_theirs: false,
            is_cut: false,
            names: HashMap::new(),
            secrets: Vec::new(),
        };
        let exchanges = exchanges
            .into_iter()
            .map(|one| hiding.exchange(one))
            .collect();
        Self {
            exchanges,
            secrets: hiding.secrets,
        }
    }
}

/// Adds what the servers gave to what is `known`: the code of a redirect, a cookie or a token goes
/// on to the next address, and can be said again with no name. `kept` is the cookies that they had
/// given and went. `false` when they gave so much that not all of it is there.
fn learn_given(known: &mut KnownSecrets, exchanges: &[send::Exchange], kept: &[String]) -> bool {
    let most = known.len() + MOST_GIVEN;
    let servers: Vec<String> = exchanges.iter().map(|one| one.to.to_lowercase()).collect();
    let is_server = |word: &str| {
        let word = word.to_lowercase();
        servers.iter().any(|server| server.contains(&word))
    };
    let mut learn = |value: &str| {
        known.add_given(value, is_server);
        known.len() <= most
    };
    let mut cookies = kept.iter().flat_map(|cookies| cookies.split(';'));
    if !cookies.all(|pair| learn(&pair[value_of_cookie(pair)..])) {
        return false;
    }
    let mut lines = exchanges.iter().flat_map(|exchange| &exchange.came.lines);
    lines.all(|line| {
        let (name, text) = match line {
            Line::Header { name, value } => (name.trim(), &**value),
            Line::Whole(text) | Line::More(text) | Line::Half(text) => ("", &**text),
        };
        let of_queries = in_queries(text).into_iter().all(|at| {
            let query = text[at].replace(['?', '#'], "&");
            let mut pairs = form_urlencoded::parse(query.as_bytes());
            // One with no `=` is all in its name.
            pairs.all(|(name, value)| learn(if value.is_empty() { &name } else { &value }))
        });
        of_queries
            && if name.eq_ignore_ascii_case("set-cookie") {
                // The rest is how it is kept.
                let cookie = text.split(';').next().unwrap_or_default();
                learn(&cookie[value_of_cookie(cookie)..])
            } else {
                let mut found = places_in_value(name, text);
                found.extend(places_in_text(text));
                let mut found = found.into_iter();
                found.all(|one| one.is_around || learn(&text[one.at]))
            }
    })
}

struct Hiding {
    known: KnownSecrets,
    /// The same, for the names of headers.
    lower: BTreeSet<String>,
    /// Whether every secret can be looked for. One that is too short can be anywhere: then no text
    /// that has a value is told.
    can_tell: bool,
    /// In how many places more it is looked for: a server can make a text that has millions.
    left: usize,
    /// Whether what is read now was said by the server.
    is_theirs: bool,
    /// Whether what is read now is only the start of what there was.
    is_cut: bool,
    /// How each name is told, once it is known.
    names: HashMap<String, String>,
    secrets: Vec<String>,
}

/// The methods and the names of headers that almost every request and answer has: they say nothing
/// of a secret, not even of one that is too short to be looked for.
const COMMON: [&str; 27] = [
    "get",
    "head",
    "post",
    "put",
    "patch",
    "delete",
    "options",
    "accept",
    "accept-encoding",
    "authorization",
    "cache-control",
    "connection",
    "content-encoding",
    "content-length",
    "content-type",
    "cookie",
    "date",
    "etag",
    "host",
    "last-modified",
    "location",
    "server",
    "set-cookie",
    "transfer-encoding",
    "user-agent",
    "vary",
    "www-authenticate",
];

fn is_common(name: &str) -> bool {
    COMMON.iter().any(|one| one.eq_ignore_ascii_case(name))
}

/// Whether the name of a header, or a method, is or has a secret. Its capitals are not the ones
/// that were written.
fn says_one(lower: &BTreeSet<String>, name: &str) -> bool {
    let has_shape = |name: &str| by_shape(name).next().is_some();
    !is_common(name)
        && (has_shape(name)
            || has_shape(&name.to_ascii_lowercase())
            || has_shape(&name.to_ascii_uppercase())
            || is_any_in(lower, name))
}

fn is_any_in(lower: &BTreeSet<String>, name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    lower.iter().any(|one| name.contains(one))
}

/// Whether `name` can be the one of a header, or a method. A server can write anything there.
fn is_token(name: &str) -> bool {
    let is_of_one = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte);
    name.bytes().all(is_of_one)
}

/// `HTTP/1.1`, and nothing else after its `/`.
fn is_version(word: &str) -> bool {
    word.strip_prefix("HTTP/").is_some_and(|version| {
        version.len() <= 3
            && version
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'.')
    })
}

/// Whether the header `name` is where to go next.
fn is_location(name: &str) -> bool {
    let all = ["location", "content-location", "refresh"];
    all.iter().any(|one| one.eq_ignore_ascii_case(name.trim()))
}

/// What goes after the `?` or the `#` of each address that `text` has. A code that gives a session
/// has any name there.
fn in_queries(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(len) = text[from..].find(['?', '#']) {
        let start = from + len + 1;
        // `Link: <https://a.test/?page=2>; rel="next"`.
        let end = text[start..].find(|c: char| c.is_whitespace() || c == '>');
        let end = end.map_or(text.len(), |len| start + len);
        if start < end {
            found.push(start..end);
        }
        from = end;
    }
    found
}

/// Where the query of an address starts, or what is after its `#`.
fn end_of_path(address: &str) -> usize {
    address.find(['?', '#']).unwrap_or(address.len())
}

fn whole(name: &str, at: Range<usize>) -> Found {
    Found {
        name: name.to_owned(),
        at,
        is_around: false,
    }
}

/// `found`, which was looked for from `start`.
fn moved(found: Vec<Found>, start: usize) -> impl Iterator<Item = Found> {
    found.into_iter().map(move |one| Found {
        at: one.at.start + start..one.at.end + start,
        ..one
    })
}

/// In the pairs of a query or of a form, by the name of each one.
fn in_pairs(text: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let mut from = 0;
    let mut is_after_one = false;
    for (pair, sign) in pairs_of(text) {
        let before = found.len();
        let equals = pair.find('=');
        // After a secret, what has no name may be the rest of it, which has a `&`.
        let is_rest = is_after_one && equals.is_none();
        let is_one = |said: String| is_rest || !places_in_text(&said).is_empty();
        if said_alone(pair).is_some_and(is_one) {
            found.push(whole("", from..from + pair.len()));
        }
        let decoded = form_urlencoded::parse(pair.as_bytes()).next();
        if let (Some(equals), Some((name, value))) = (equals, decoded) {
            let at = from + equals + 1..from + pair.len();
            if !value.is_empty()
                && (may_be_secret(&name, &value) || !places_in_text(&value).is_empty())
            {
                found.push(whole(&name, at));
            }
            // One that is pasted as the name.
            if by_shape(&name).next().is_some() {
                found.push(whole("", from..from + equals));
            }
        }
        is_after_one = found.len() > before;
        from += pair.len() + sign.len();
    }
    found
}

/// In an address without its query: some have a session there, as `/cart;session=…`.
fn in_path(address: &str) -> Vec<Found> {
    let mut found = in_address(address);
    found.extend(places_in_text(address));
    found
}

/// In an address, or in the path and the query of one.
fn in_target(address: &str) -> Vec<Found> {
    let end = end_of_path(address);
    let mut found = in_path(&address[..end]);
    // What has the shape of one can go past the `?`.
    found.extend(in_address(address));
    found.extend(moved(in_pairs(&address[end..]), end));
    found
}

/// In the value of a header.
fn in_header(name: &str, value: &str) -> Vec<Found> {
    if is_location(name) {
        // All that there is after, spaces too.
        let end = end_of_path(value);
        let mut found = in_path(&value[..end]);
        if end + 1 < value.len() {
            found.push(whole("", end + 1..value.len()));
        }
        return found;
    }
    let mut found = places_in_value(name, value);
    // The name says that all of it is one, and by the name of a cookie each value is.
    if !may_be_secret(name, value) {
        found.extend(places_in_text(value));
        found.extend(in_target(value));
    }
    found
}

/// In each part of a body of several, by its name.
fn in_parts(text: &str, content_type: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let boundary = content_type.split(';').find_map(|one| {
        let (name, value) = one.trim().split_once('=')?;
        name.eq_ignore_ascii_case("boundary")
            .then(|| value.trim_matches('"'))
    });
    let Some(boundary) = boundary.filter(|boundary| !boundary.is_empty()) else {
        return found;
    };
    let between = format!("--{boundary}");
    let mut from = 0;
    for part in text.split(&between) {
        if let Some(end) = part.find("\r\n\r\n") {
            let (head, value) = part.split_at(end + 4);
            let value = value.strip_suffix("\r\n").unwrap_or(value);
            let name = head
                .split_once("name=\"")
                .and_then(|(_, rest)| rest.split_once('"'));
            let name = name.map_or("", |(name, _)| name);
            if !value.is_empty() {
                found.extend(moved(places_in_value(name, value), from + end + 4));
            }
        }
        from += part.len() + between.len();
    }
    found
}

impl Hiding {
    /// Where `text` has one that is known.
    fn known_in(&mut self, text: &str) -> Vec<Found> {
        self.known.places_in(text, self.is_cut, &mut self.left)
    }

    /// What it is called, if that says nothing itself.
    fn called(&mut self, name: &str) -> String {
        if name.len() > LONGEST_NAME || (!self.can_tell && !is_common(name)) {
            return String::new();
        }
        if let Some(told) = self.names.get(name) {
            return told.clone();
        }
        let is_one = says_one(&self.lower, name) || !self.known_in(name).is_empty();
        let told = if is_one { "" } else { name };
        self.names.insert(name.to_owned(), told.to_owned());
        told.to_owned()
    }

    /// The name of a header, or a method.
    fn name(&mut self, name: &str) -> Text {
        let is_told = || self.can_tell && is_token(name) && !says_one(&self.lower, name);
        if is_common(name) || is_told() {
            vec![Piece::Said(name.to_owned())]
        } else {
            self.taken_out(name, vec![whole("", 0..name.len())], "")
        }
    }

    /// The name of a server, which is never sent anything with a secret in it, or what a
    /// certificate says before anything is sent: one that is too short is not there.
    fn place(&mut self, text: &str) -> Text {
        let mut found = places_in_text(text);
        found.extend(in_target(text));
        found.extend(self.known_in(text));
        self.taken_out(text, found, "")
    }

    /// `text` without what was `found` in it, nor anything that is known. `called` is what it is
    /// called when nothing else says it.
    fn without(&mut self, text: &str, mut found: Vec<Found>, called: &str) -> Text {
        if self.can_tell {
            found.extend(self.known_in(text));
            if self.is_theirs {
                found.extend(in_queries(text).into_iter().map(|at| whole("", at)));
            }
        } else {
            found = vec![whole(called, 0..text.len())];
        }
        self.taken_out(text, found, called)
    }

    /// `text` without those places.
    fn taken_out(&mut self, text: &str, found: Vec<Found>, called: &str) -> Text {
        let mut pieces = Text::new();
        let mut from = 0;
        for Found { name, at, .. } in in_order(found) {
            if at.is_empty() {
                continue;
            }
            if from < at.start {
                pieces.push(Piece::Said(text[from..at.start].to_owned()));
            }
            from = at.end;
            let name = self.called(if name.is_empty() { called } else { &name });
            let id = u32::try_from(self.secrets.len()).unwrap_or(u32::MAX);
            self.secrets.push(text[at].to_owned());
            pieces.push(Piece::Hidden { id, name });
        }
        if from < text.len() {
            pieces.push(Piece::Said(text[from..].to_owned()));
        }
        pieces
    }

    /// A text that has no name.
    fn text(&mut self, text: &str) -> Text {
        let mut found = places_in_text(text);
        found.extend(in_target(text));
        self.without(text, found, "")
    }

    fn exchange(&mut self, exchange: send::Exchange) -> Exchange {
        let send::Exchange {
            to,
            reached,
            sent,
            body,
            follows,
            came,
        } = exchange;
        let content_type = sent.lines.iter().find_map(|line| match line {
            Line::Header { name, value } if name.eq_ignore_ascii_case("content-type") => {
                Some(value.trim().to_owned())
            }
            Line::Header { .. } | Line::Whole(_) | Line::More(_) | Line::Half(_) => None,
        });
        let has_gone = !sent.lines.is_empty();
        let to = self.place(&to);
        let opened = self.opened(reached);
        let sent = self.head(sent, follows);
        let body =
            (has_gone && body.len > 0).then(|| self.body(&body, &content_type.unwrap_or_default()));
        self.is_theirs = true;
        let came = self.head(came, false);
        self.is_theirs = false;
        Exchange {
            to,
            opened,
            sent,
            body,
            came,
        }
    }

    fn opened(&mut self, reached: Reached) -> Opened {
        let Reached {
            was_open,
            way,
            name,
            addresses,
            connected,
            shown,
            tls,
        } = reached;
        Opened {
            was_open,
            way: way.map(|way| self.way(way)),
            name: name.map(|name| self.place(&name)),
            addresses: addresses
                .iter()
                .map(|address| self.place(&address.ip().to_string()))
                .collect(),
            connected: connected.map(|address| self.place(&address.to_string())),
            tls: tls.map(
                |Agreed {
                     version,
                     cipher,
                     protocol,
                     is_verified,
                 }| Tls {
                    version,
                    cipher,
                    protocol,
                    is_verified,
                },
            ),
            certificates: shown.iter().map(|one| self.certificate(one)).collect(),
        }
    }

    /// What the person calls it, or where it is. Nobody asks for what is hidden there.
    fn way(&mut self, mut way: Way) -> Way {
        way.each_text(&mut |text| *text = replaced(text, &self.known_in(text), HIDDEN));
        way
    }

    fn certificate(&mut self, certificate: &[u8]) -> Certificate {
        let bytes: Vec<String> = Sha256::digest(certificate)
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect();
        Certificate {
            says: says(certificate).map(|says| CertificateSays {
                subject: self.place(&says.subject),
                issuer: self.place(&says.issuer),
                names: says.names.iter().map(|name| self.place(name)).collect(),
                from: says.from,
                until: says.until,
            }),
            fingerprint: bytes.join(":"),
        }
    }

    /// `follows`: its address was said by a server.
    fn head(&mut self, Lines { lines, is_cut, .. }: Lines, follows: bool) -> Head {
        let mut before = String::new();
        let mut is_start = true;
        let mut told = Vec::new();
        let mut lines = lines.into_iter().peekable();
        while let Some(line) = lines.next() {
            told.push(match line {
                Line::Whole(line) => {
                    let line = self.first_line(&line, follows && is_start);
                    before.clear();
                    line
                }
                // A secret can start in one line and end in the next one: neither is told.
                Line::Header { name, value } if matches!(lines.peek(), Some(Line::More(_))) => {
                    let mut line = self.name(&name);
                    line.push(Piece::Said(":".to_owned()));
                    line.extend(self.taken_out(&value, vec![whole("", 0..value.len())], &name));
                    before = name;
                    joined(line)
                }
                Line::Header { name, value } => {
                    let line = self.header(&name, &value, follows);
                    before = name;
                    line
                }
                Line::More(value) => {
                    self.taken_out(&value, vec![whole("", 0..value.len())], &before)
                }
                Line::Half(line) => self.taken_out(&line, vec![whole("", 0..line.len())], ""),
            });
            is_start = false;
        }
        Head {
            lines: told,
            is_cut,
        }
    }

    /// `GET /v1?token=… HTTP/1.1`, or `HTTP/1.1 200 OK`.
    fn first_line(&mut self, line: &str, follows: bool) -> Text {
        let mut words = line.splitn(3, ' ');
        let (Some(first), Some(second), last) = (words.next(), words.next(), words.next()) else {
            return self.text(line);
        };
        let is_answer = is_version(first);
        if !is_answer && !last.is_some_and(is_version) {
            return self.text(line);
        }
        let mut told = if is_answer {
            vec![Piece::Said(first.to_owned())]
        } else {
            self.name(first)
        };
        told.push(Piece::Said(" ".to_owned()));
        if is_answer {
            // Its status is a number, and how it is said can be anything.
            let is_status = second.len() == 3 && second.bytes().all(|byte| byte.is_ascii_digit());
            told.extend(if is_status {
                vec![Piece::Said(second.to_owned())]
            } else {
                self.text(second)
            });
        } else {
            told.extend(self.target(second, follows));
        }
        if let Some(last) = last {
            told.push(Piece::Said(" ".to_owned()));
            told.extend(if is_answer {
                self.text(last)
            } else {
                vec![Piece::Said(last.to_owned())]
            });
        }
        joined(told)
    }

    /// The path of an `address`, if none of it can be told.
    fn path_of(&self, address: &str) -> Option<Found> {
        let is_hidden = self.known.hides_path();
        is_hidden.then(|| whole("", 0..end_of_path(address)))
    }

    /// The path and the query that were asked for.
    fn target(&mut self, target: &str, follows: bool) -> Text {
        // What a server said that comes next is as its `Location`.
        let mut found = if follows {
            in_header("location", target)
        } else {
            in_target(target)
        };
        found.extend(self.path_of(target));
        self.without(target, found, "")
    }

    fn header(&mut self, name: &str, value: &str, follows: bool) -> Text {
        // What starts so is ours, and no secret.
        let mut told = if name.starts_with(':') {
            vec![Piece::Said(name.to_owned())]
        } else {
            self.name(name)
        };
        let start = value.len() - value.trim_start().len();
        let (space, value) = value.split_at(start);
        told.push(Piece::Said(format!(":{space}")));
        told.extend(match name {
            ":scheme" | ":status" => vec![Piece::Said(value.to_owned())],
            ":method" => self.name(value),
            _ if name.eq_ignore_ascii_case("cookie") && self.can_tell => self.cookies(value),
            ":path" => self.target(value, follows),
            // All of it but its scheme, as `Bearer`, which the person may have written with it.
            _ if may_be_secret(name, value) && self.can_tell => {
                self.taken_out(value, places_in_value(name, value), name)
            }
            _ => {
                let mut found = in_header(name, value);
                // A server that sends to another path says the one that was asked for too.
                if is_location(name) {
                    found.extend(self.path_of(value));
                }
                self.without(value, found, name)
            }
        });
        joined(told)
    }

    /// The value of each cookie is hidden, and what each one is called is told: all of it was
    /// written together, and is known as one.
    fn cookies(&mut self, value: &str) -> Text {
        let mut found = places_in_value("cookie", value);
        let mut from = 0;
        for pair in value.split_inclusive(';') {
            let written = pair.strip_suffix(';').unwrap_or(pair);
            let name = &written[..value_of_cookie(written).saturating_sub(1)];
            let start = from + name.len() - name.trim_start().len();
            let name = name.trim();
            if says_one(&self.lower, name) || !self.known_in(name).is_empty() {
                found.push(whole("", start..start + name.len()));
            }
            from += pair.len();
        }
        // One of the environment can be several of them.
        let known = self.known_in(value).into_iter();
        found.extend(known.filter(|one| !one.name.is_empty()));
        if self.left == 0 {
            // Any place may have one.
            found.push(whole("", 0..value.len()));
        }
        self.taken_out(value, found, "Cookie")
    }

    fn body(&mut self, body: &send::SentBody, content_type: &str) -> SentBody {
        let told = |text, is_cut| SentBody {
            text,
            is_cut,
            len: body.len,
            is_whole: body.is_whole(),
        };
        let mut bytes = &body.start[..];
        // The end can be in the middle of a character.
        if let Err(error) = std::str::from_utf8(bytes)
            && body.is_cut
            && error.error_len().is_none()
        {
            bytes = &bytes[..error.valid_up_to()];
        }
        // Other encodings have secrets too, and none would be found there.
        let text = std::str::from_utf8(bytes)
            .ok()
            .filter(|text| !text.contains('\0'));
        let Some(text) = text else {
            return told(None, false);
        };
        let mut found = places_in_text(text);
        found.extend(in_parts(text, content_type));
        if content_type
            .to_ascii_lowercase()
            .contains("form-urlencoded")
        {
            found.extend(in_pairs(text));
        }
        self.is_cut = body.is_cut;
        let pieces = self.without(text, found, "");
        self.is_cut = false;
        self.cut(pieces, body, told)
    }

    /// The start of a body, with its files in their places.
    fn cut(
        &self,
        pieces: Text,
        body: &send::SentBody,
        told: impl Fn(Option<Text>, bool) -> SentBody,
    ) -> SentBody {
        let mut files = body.files.iter().peekable();
        let mut shown = Text::new();
        let mut at = 0;
        let mut is_cut = body.is_cut;
        for piece in pieces {
            if at >= MOST_BODY {
                is_cut = true;
                break;
            }
            match piece {
                Piece::Said(said) => {
                    let mut said = &said[..];
                    if at + said.len() > MOST_BODY {
                        let mut end = MOST_BODY - at;
                        while !said.is_char_boundary(end) {
                            end -= 1;
                        }
                        said = &said[..end];
                        is_cut = true;
                    }
                    while let Some((place, bytes)) =
                        files.next_if(|(place, _)| *place <= at + said.len())
                    {
                        let (before, after) = said.split_at(place.saturating_sub(at));
                        if !before.is_empty() {
                            shown.push(Piece::Said(before.to_owned()));
                        }
                        shown.push(Piece::File { bytes: *bytes });
                        at += before.len();
                        said = after;
                    }
                    at += said.len();
                    if !said.is_empty() {
                        shown.push(Piece::Said(said.to_owned()));
                    }
                }
                Piece::Hidden { id, name } => {
                    at += usize::try_from(id)
                        .ok()
                        .and_then(|id| self.secrets.get(id))
                        .map_or(0, String::len);
                    shown.push(Piece::Hidden { id, name });
                }
                Piece::File { bytes } => shown.push(Piece::File { bytes }),
            }
        }
        if !is_cut {
            shown.extend(files.map(|(_, bytes)| Piece::File { bytes: *bytes }));
        }
        told(Some(shown), is_cut)
    }
}

/// What is said together, as one piece.
fn joined(pieces: Text) -> Text {
    let mut all = Text::new();
    for piece in pieces {
        match (all.last_mut(), piece) {
            (Some(Piece::Said(before)), Piece::Said(said)) => before.push_str(&said),
            (_, piece) => all.push(piece),
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All of the header can be one secret, with its names.
    #[test]
    fn with_no_places_left_nothing_of_a_cookie_is_told() {
        let mut known = KnownSecrets::default();
        known.add("session", "sid=abc; x=1");
        for left in [MOST_PLACES, 1, 0] {
            let mut hiding = Hiding {
                can_tell: true,
                lower: BTreeSet::new(),
                known: known.clone(),
                left,
                is_theirs: false,
                is_cut: false,
                names: HashMap::new(),
                secrets: Vec::new(),
            };
            let told = hiding.header("Cookie", "sid=abc; x=1", false);
            let [Piece::Said(name), Piece::Hidden { .. }] = &told[..] else {
                panic!("{left}: {told:?}");
            };
            assert_eq!(name, "Cookie:");
            assert_eq!(hiding.secrets, ["sid=abc; x=1"]);
        }
    }
}
