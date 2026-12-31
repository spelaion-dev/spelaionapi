//! What a cURL command asks for, as a request. What there is no place for here is said, and what
//! would be less safe is not taken over.

use std::collections::{HashSet, VecDeque};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use url::form_urlencoded;

use super::options::{Known, by_letter, by_name, is_not_of_the_request};
use super::whose::{Grade, Order, Whose, read_best};
use super::words::is_quote;
use super::{Shell, words::Words};
use crate::collections::{
    Body, Content, Part, Piece, Row, around_variables, encoded_in_path, pieces, variables_in,
};
use crate::made_up;

/// A command as a request, for a tab to show it. It may hold a secret: it has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Pasted {
    /// Who it was written for.
    pub shell: Shell,
    pub method: String,
    /// With its query.
    pub address: String,
    pub headers: Vec<Row>,
    /// The files it names are named as they were: nothing has looked at them.
    pub body: Option<Body>,
    /// What it asks for and is not there.
    pub left_out: Vec<LeftOut>,
    /// The shell's variables: they are `{{name}}` now.
    pub variables: Vec<String>,
}

/// Something of a command that the request does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    /// The option without its value, which may be secret, or what is written.
    pub what: String,
    pub why: Why,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Why {
    /// It is no option of cURL's that this version knows.
    Unknown,
    /// This version sends nothing like it.
    NotHere,
    /// It turns off a protection.
    Unsafe,
    /// A shell would have run it or worked it out. It is in the request as it is written.
    NotRun,
    /// It is another command, or another address.
    Another,
    /// It would have been read from the terminal.
    Terminal,
    /// It has line ends that are sent as LF.
    LineEnds,
}

/// Why a text is no command to paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotCurl {
    #[error("it does not start with `curl`")]
    AnotherCommand,
    #[error("the command has no address")]
    NoAddress,
    /// What may be a secret could be anywhere in it.
    #[error("no shell would read the quotes of the command")]
    NotUnderstood,
}

/// Reads a cURL command. With no `shell`, its quotes say whose it is.
pub fn read_curl(text: &str, shell: Option<Shell>) -> Result<Pasted, NotCurl> {
    // As documents write one: `$ curl …`.
    let text = text.trim();
    let text = text.strip_prefix("$ ").unwrap_or(text);
    // `(curl.exe …) | ConvertFrom-Json`
    let text = text.trim_start_matches(['(', ' ']).trim_start();
    let text = text.trim_end();
    read_best(text, Order::of(text, Whose::from(shell)), true).read
}

/// The same, of a command whose words are read, how well they say it, and how much was gone through
/// to know it.
pub(super) fn read_words(read: Words, shell: Shell) -> (Result<Pasted, NotCurl>, Grade, usize) {
    let Words {
        words,
        variables,
        not_run,
        after,
        left: _,
        is_open: _,
        is_broken: _,
        is_doubtful: _,
    } = read;
    let mut words = VecDeque::from(words);
    let program = words.pop_front().unwrap_or_default().to_lowercase();
    let own = program.rsplit(['/', '\\']).next().unwrap_or_default();
    // `CURL=/usr/bin/curl` only says where it is.
    if program.contains('=') || (own != "curl" && own != "curl.exe") {
        return (Err(NotCurl::AnotherCommand), Grade::Whole, 0);
    }
    let mut asked = Asked::default();
    asked.read(words);
    let (grade, work) = asked.grade(&not_run);
    asked
        .left_out
        .extend(not_run.into_iter().map(|what| LeftOut {
            what,
            why: Why::NotRun,
        }));
    if !after.is_empty() {
        asked.leave_out(&after, Why::Another);
    }
    (asked.into_request(shell, variables), grade, work)
}

/// How much can be gone through to know whether the addresses of a command are addresses. Each one is
/// gone through for each thing that a shell would work out: thousands of both would never end.
pub(super) const MOST_WORK: usize = 1 << 22;

/// Whether `word` could be what is asked for: a server's name has no quotes and no spaces, and what
/// is left of a header that was read wrong often does. `not_run` is what a shell would work out,
/// from the longest, and `work` goes up with what is gone through.
fn may_be_an_address(all: &str, not_run: &[String], work: &mut usize) -> bool {
    let mut word = all.to_owned();
    for one in not_run {
        *work += word.len() + 1;
        if *work > MOST_WORK {
            return false;
        }
        if word.contains(one) {
            word = word.replace(one, "0");
        }
    }
    let written: String = pieces(&word)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => text,
            Piece::Mistyped | Piece::MadeUp(_) | Piece::Variable(_) => "0",
        })
        .collect();
    // `a.example/?next=https://b.example` starts with no scheme.
    let parts = written.split_once("://");
    let parts = parts.filter(|(scheme, _)| !scheme.contains(['/', '?', '#']));
    let (scheme, after) = parts.unwrap_or(("", &written));
    let server = after.split(['/', '?', '#']).next().unwrap_or_default();
    let server = server.rsplit('@').next().unwrap_or_default();
    // `X-Api-Key:key` is no server: what is after its last `:` is a number, or many (`[80-90]`).
    let port = server.rsplit_once(':').map_or("", |(_, port)| port);
    let is_a_port = port
        .chars()
        .all(|c| c.is_ascii_digit() || "[]{}-,".contains(c));
    // `[::1]`, with letters in it.
    let is_v6 = server.starts_with('[') && server.ends_with(']');
    let is_wrong =
        |c: char| c.is_whitespace() || c.is_control() || is_quote(c) || "\\^=;".contains(c);
    // An option after it, another address or another line: a quote was not closed where it should.
    let goes_on = [" -", " http://", " https://"]
        .iter()
        .any(|one| written.contains(one))
        || written.contains(char::is_control)
        || has_a_header(all);
    !goes_on
        && !scheme.contains(|c| c == ':' || is_wrong(c))
        && !is_after_something(scheme)
        && !server.contains(is_wrong)
        && (is_a_port || is_v6)
}

/// Whether `scheme` has something else before it: a key, with no space between them.
fn is_after_something(scheme: &str) -> bool {
    let is_known = ["http", "https"].contains(&scheme);
    !is_known && (scheme.ends_with("http") || scheme.ends_with("https") || scheme.len() > 12)
}

/// Whether a header is in `address`: a `-H Name:` with nothing between them, or a ` Name: value`.
fn has_a_header(address: &str) -> bool {
    let is_of_a_name = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let is_alone = address.match_indices(": ").any(|(at, _)| {
        let name = address[..at].trim_end_matches(is_of_a_name);
        name.len() < at && name.ends_with([' ', '"', '\''])
    });
    is_alone
        || address.split("-H").skip(1).any(|after| {
            let name = after.trim_start_matches([' ', '"', '\'']);
            let len = name.find(|c: char| !is_of_a_name(c));
            len.is_some_and(|len| len > 0 && name[len..].starts_with(':'))
        })
}

/// Whether `word` goes on after what it says, up to the name of a header of the command:
/// `a https://… -H X-Api-Key:`, as a quote that is not closed leaves it. What the header says is the
/// next word.
fn ends_in_another_header(word: &str) -> bool {
    let between = [' ', '\n', '=', '"', '\''];
    let Some(word) = word.strip_suffix(':') else {
        return false;
    };
    let (before, name) = word.split_at(word.rfind(between).map_or(0, |at| at + 1));
    let is_short = |one: &str| one.starts_with('-') && !one.starts_with("--");
    if !before.is_empty() && is_short(name) && name.contains('H') {
        return true;
    }
    let before = before.trim_end_matches(between);
    let (before, option) = before.split_at(before.rfind(between).map_or(0, |at| at + 1));
    let is_a_header = option.ends_with("-H")
        || option.ends_with("header")
        || (is_short(option) && option.ends_with('H'));
    !before.is_empty() && !name.is_empty() && is_a_header
}

/// Whether `address` says by itself that it is one.
fn has_a_scheme(address: &str) -> bool {
    address.contains("://") || address.starts_with("{{")
}

/// The headers that cURL adds, or that say how it sends: people write them with nothing, for it not
/// to.
const WITH_NOTHING: [&str; 10] = [
    "accept",
    "accept-encoding",
    "connection",
    "content-length",
    "content-type",
    "expect",
    "host",
    "referer",
    "transfer-encoding",
    "user-agent",
];

/// A request as it was sent, in the way that a command says it: its body decides what it is by
/// its type, as when somebody pastes one.
pub(crate) fn sent(
    method: &str,
    address: &str,
    headers: Vec<(String, String)>,
    body: Option<String>,
) -> Result<Pasted, NotCurl> {
    let mut asked = Asked {
        method: Some(method.to_owned()),
        addresses: vec![address.to_owned()],
        says_no_type: true,
        ..Asked::default()
    };
    for (name, value) in headers {
        let is_measured = ["content-length", "transfer-encoding"];
        if !name.starts_with(':') && !is_measured.contains(&name.to_lowercase().as_str()) {
            asked.own_header(&name, value);
        }
    }
    asked.data.extend(body.map(Data::Text));
    asked.into_request(Shell::Bash, Vec::new())
}

/// What the options so far ask for.
#[derive(Default)]
struct Asked {
    method: Option<String>,
    addresses: Vec<String>,
    headers: Vec<Row>,
    /// Each `-b`.
    cookies: Vec<String>,
    data: Vec<Data>,
    is_json: bool,
    parts: Vec<Part>,
    /// Parts of the query, encoded.
    query: Vec<String>,
    upload: Option<String>,
    /// The data goes in the query.
    get: bool,
    head: bool,
    user: Option<String>,
    /// The options that ask for another way than `Basic` to say who it is.
    other_ways: Vec<String>,
    /// `Content-Type:`, so that cURL does not say one of its own.
    says_no_type: bool,
    left_out: Vec<LeftOut>,
    /// The same, to say each one once: there can be thousands.
    told: HashSet<(String, Why)>,
    /// The last option was a header with nothing after its `:`.
    ends_in_a_name: bool,
    /// A word that may be the value of a header was taken for an address.
    has_a_value_alone: bool,
}

/// What a `-d` gives.
enum Data {
    Text(String),
    File(String),
}

/// `-H`, `--request`: as it is written, without its value.
#[derive(Clone, Copy)]
struct Written<'a>(&'a str);

impl Asked {
    fn leave_out(&mut self, what: &str, why: Why) {
        if self.told.insert((what.to_owned(), why)) {
            self.left_out.push(LeftOut {
                what: what.to_owned(),
                why,
            });
        }
    }

    fn read(&mut self, mut words: VecDeque<String>) {
        // `-d 'one 'https://…' -H 'X-Api-Key: key`: with a quote less, a word has the options after
        // it, up to the name of a header, and its value is the next word.
        let pairs = words.iter().zip(words.iter().skip(1));
        self.has_a_value_alone = pairs.into_iter().any(|(word, next)| {
            ends_in_another_header(word) && !next.starts_with('-') && !has_a_scheme(next)
        });
        let mut only_addresses = false;
        while let Some(word) = words.pop_front() {
            let is_after_a_name = std::mem::take(&mut self.ends_in_a_name);
            if only_addresses || word == "-" || !word.starts_with('-') {
                // `-H X-Api-Key: key`, with no quotes.
                self.has_a_value_alone |= is_after_a_name && !has_a_scheme(&word);
                self.addresses.push(word);
                continue;
            }
            if word == "--" {
                only_addresses = true;
                continue;
            }
            if let Some(name) = word.strip_prefix("--") {
                if self.read_long(&word, name, &mut words) {
                    return;
                }
                continue;
            }
            // `-sSd text`: letters, and what is left after one with a value is its value.
            for (at, letter) in word[1..].char_indices() {
                let written = format!("-{letter}");
                let Some(known) = by_letter(letter) else {
                    self.leave_out(&written, Why::Unknown);
                    continue;
                };
                if known.name == "next" {
                    self.next(&words);
                    return;
                }
                if !known.takes_a_value {
                    self.turned_on(known.name, true, Written(&written));
                    continue;
                }
                let left = &word[1 + at + letter.len_utf8()..];
                let value = if left.is_empty() {
                    words.pop_front().unwrap_or_default()
                } else {
                    left.to_owned()
                };
                self.given(known.name, value, Written(&written));
                break;
            }
        }
    }

    /// How well these words are a command: what is left of a word that was read wrong goes to where
    /// an address is. With how much was gone through to know it.
    fn grade(&self, not_run: &[String]) -> (Grade, usize) {
        let all = &self.addresses;
        let mut not_run = not_run.to_vec();
        not_run.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        not_run.dedup();
        let mut work = 0;
        let is_another = |address: &&String| !has_a_scheme(address);
        let first_is_no_address = all.first().is_some_and(|first| is_another(&first))
            && !all.iter().all(|one| is_another(&one));
        let are_wrong = !all
            .iter()
            .all(|one| may_be_an_address(one, &not_run, &mut work));
        let is_unknown = |one: &LeftOut| one.why == Why::Unknown;
        // `-X PUT'https://…'`, with no space.
        let method = self.method.as_deref().unwrap_or_default();
        let is_glued = method.contains([':', '/', ' ']);
        let grade = if self.has_a_value_alone || first_is_no_address || are_wrong || is_glued {
            Grade::Broken
        } else if all.len() != 1 || self.left_out.iter().any(is_unknown) {
            Grade::Doubtful
        } else {
            Grade::Whole
        };
        (grade, work)
    }

    /// `true`: what is left is another request.
    fn read_long(&mut self, word: &str, name: &str, words: &mut VecDeque<String>) -> bool {
        match by_name(name) {
            Some(Known { name: "next", .. }) => {
                self.next(words);
                return true;
            }
            Some(Known {
                name,
                takes_a_value: true,
            }) => {
                let value = words.pop_front().unwrap_or_default();
                self.given(name, value, Written(word));
            }
            Some(Known { name, .. }) => self.turned_on(name, true, Written(word)),
            None => match name.strip_prefix("no-").and_then(by_name) {
                Some(Known {
                    name,
                    takes_a_value: false,
                }) => self.turned_on(name, false, Written(word)),
                Some(_) | None => {
                    // `--data=x` is no option either. What it says may be secret.
                    let what = word.split_once('=').map_or(word, |(name, _)| name);
                    self.leave_out(what, Why::Unknown);
                }
            },
        }
        false
    }

    fn next(&mut self, words: &VecDeque<String>) {
        if !words.is_empty() {
            self.leave_out("--next", Why::Another);
        }
    }

    fn turned_on(&mut self, name: &str, on: bool, written: Written<'_>) {
        if ["anyauth", "digest", "negotiate", "ntlm", "ntlm-wb"].contains(&name) {
            self.other_ways.retain(|way| way != name);
            if on {
                self.other_ways.push(name.to_owned());
            }
        }
        match name {
            "get" => self.get = on,
            "head" => self.head = on,
            "insecure" if on => self.leave_out(written.0, Why::Unsafe),
            name if !on || is_not_of_the_request(name) => {}
            _ => self.leave_out(written.0, Why::NotHere),
        }
    }

    fn given(&mut self, name: &str, value: String, written: Written<'_>) {
        match name {
            "url" => self.addresses.push(value),
            "request" => self.method = Some(value),
            "header" => self.header(&value, written),
            "user-agent" => self.own_header("User-Agent", value),
            "referer" => {
                let from = value.strip_suffix(";auto").unwrap_or(&value).to_owned();
                self.own_header("Referer", from);
            }
            "range" => self.own_header("Range", format!("bytes={value}")),
            "oauth2-bearer" => self.own_header("Authorization", format!("Bearer {value}")),
            "user" => self.user = Some(value),
            "aws-sigv4" => {
                self.other_ways.push(name.to_owned());
                self.leave_out(written.0, Why::NotHere);
            }
            "cookie" if value.contains('=') => self.cookies.push(value),
            "data" | "data-ascii" | "data-binary" => match value.strip_prefix('@') {
                Some("-") => self.leave_out(written.0, Why::Terminal),
                Some(file) => self.data.push(Data::File(file.to_owned())),
                None => self.data.push(Data::Text(value)),
            },
            "data-raw" => self.data.push(Data::Text(value)),
            "data-urlencode" => match encoded(&value) {
                Some(text) => self.data.push(Data::Text(text)),
                None => self.leave_out(written.0, Why::NotHere),
            },
            "json" => {
                self.is_json = true;
                match value.strip_prefix('@') {
                    Some("-") => self.leave_out(written.0, Why::Terminal),
                    Some(file) => self.data.push(Data::File(file.to_owned())),
                    None => self.data.push(Data::Text(value)),
                }
            }
            "url-query" => {
                let part = match value.strip_prefix('+') {
                    Some(raw) => Some(raw.to_owned()),
                    None => encoded(&value),
                };
                match part {
                    Some(part) => self.query.push(part),
                    None => self.leave_out(written.0, Why::NotHere),
                }
            }
            "form" => self.part(&value, written),
            "form-string" => {
                let (name, value) = value.split_once('=').unwrap_or((&value, ""));
                self.parts.push(part(name, Some(value.to_owned()), None));
            }
            "upload-file" if value == "-" || value == "." => {
                self.leave_out(written.0, Why::Terminal);
            }
            "upload-file" => self.upload = Some(value),
            name if is_not_of_the_request(name) => {}
            _ => self.leave_out(written.0, Why::NotHere),
        }
    }

    fn own_header(&mut self, name: &str, value: String) {
        self.headers.push(Row::new(name, value));
    }

    fn has_header(&self, name: &str) -> bool {
        self.headers
            .iter()
            .any(|row| row.name.eq_ignore_ascii_case(name))
    }

    /// `Name: value`; `Name;`, one with nothing; `Name:`, one that cURL would add and does not.
    fn header(&mut self, written: &str, option: Written<'_>) {
        // `:authority` is what HTTP/2 has instead of an address, and browsers copy it.
        if written.starts_with(':') {
            return;
        }
        if written.starts_with('@') {
            return self.leave_out(option.0, Why::NotHere);
        }
        let Some((name, value)) = written.split_once(':') else {
            return match written.strip_suffix(';') {
                Some(name) => self.own_header(name.trim(), String::new()),
                None => self.leave_out(option.0, Why::NotHere),
            };
        };
        let (name, value) = (name.trim(), value.trim());
        if value.is_empty() {
            self.ends_in_a_name = !WITH_NOTHING.contains(&name.to_lowercase().as_str());
            self.says_no_type |= name.eq_ignore_ascii_case("content-type");
            // Ours has no such header to begin with, except these.
            let is_added = ["accept", "user-agent"].contains(&name.to_lowercase().as_str());
            if is_added {
                self.leave_out(&format!("{} {name}:", option.0), Why::NotHere);
            }
            return;
        }
        // They say how long the body is and are written with it.
        let is_of_the_body = ["content-length", "transfer-encoding"];
        if !is_of_the_body.contains(&name.to_lowercase().as_str()) {
            self.own_header(name, value.to_owned());
        }
    }

    /// `name=value`, `name=@file` and `name=<file`, with `;type=…` and the like after.
    fn part(&mut self, written: &str, option: Written<'_>) {
        let Some((name, value)) = written.split_once('=') else {
            return self.leave_out(option.0, Why::NotHere);
        };
        let (is_file, value) = match value.strip_prefix('@') {
            Some(file) => (true, file),
            None => (false, value),
        };
        if value.starts_with(['<', '(', ')']) && !is_file {
            return self.leave_out(option.0, Why::NotHere);
        }
        let (says, after) = first_word(value, is_file);
        if after.starts_with(',') {
            self.leave_out(option.0, Why::NotHere);
        }
        if is_file && says == "-" {
            return self.leave_out(option.0, Why::Terminal);
        }
        let mut content_type: Option<String> = None;
        let mut in_type = false;
        for piece in after.split(';').skip(1) {
            let piece = piece.trim();
            if let Some(says) = piece.strip_prefix("type=") {
                content_type = Some(says.to_owned());
                in_type = true;
            } else if let Some((field, _)) = piece
                .split_once('=')
                .filter(|(field, _)| ["filename", "headers", "encoder"].contains(field))
            {
                in_type = false;
                self.leave_out(&format!("{} {field}=", option.0), Why::NotHere);
            } else if let Some(says) = content_type.as_mut().filter(|_| in_type) {
                // `text/plain; charset=utf-8`.
                says.push_str("; ");
                says.push_str(piece);
            }
        }
        let (value, file) = if is_file {
            (None, Some(says))
        } else {
            (Some(says), None)
        };
        self.parts.push(Part {
            content_type,
            ..part(name, value, file)
        });
    }

    fn into_request(mut self, shell: Shell, variables: Vec<String>) -> Result<Pasted, NotCurl> {
        let mut addresses = std::mem::take(&mut self.addresses).into_iter();
        let first = addresses.next().filter(|address| !address.is_empty());
        let mut address = first.ok_or(NotCurl::NoAddress)?;
        for other in addresses {
            self.leave_out(&other, Why::Another);
        }
        // `[1-9]` and `{a,b}` are several addresses. A `{name}` is a value of the path here.
        let after_host = address.find("://").map_or(0, |at| at + 3);
        let path = address[after_host..].find('/').map(|at| after_host + at);
        let is_several = path.is_some_and(|at| {
            let braces = address[at..].split('{').skip(1);
            let has_comma = |inside: &str| inside.split('}').next().unwrap_or("").contains(',');
            address[at..].contains('[') || braces.into_iter().any(has_comma)
        });
        if is_several {
            self.leave_out("[…] {…}", Why::NotHere);
        }
        if !address.contains("://") && !address.starts_with("{{") {
            address.insert_str(0, "http://");
        }
        if let Some((user, rest)) = user_of(&address) {
            self.user.get_or_insert(user);
            address = rest;
        }
        if let Some(user) = self.user.take() {
            self.basic(&user);
        }
        if let Some(file) = &self.upload {
            address = with_file_name(&address, file);
        }
        if !self.cookies.is_empty() {
            let cookies = std::mem::take(&mut self.cookies).join("; ");
            self.own_header("Cookie", cookies);
        }

        let has_body = !self.parts.is_empty() || !self.data.is_empty();
        let usual = match () {
            () if self.head => "HEAD",
            () if self.get => "GET",
            () if has_body => "POST",
            () if self.upload.is_some() => "PUT",
            () => "GET",
        };
        let method = self.method.take().unwrap_or_else(|| usual.to_owned());
        let body = self.body();
        if !self.query.is_empty() {
            let (whole, after) = address.split_at(address.find('#').unwrap_or(address.len()));
            let sign = match whole.split_once('?') {
                None => "?",
                Some((_, "")) => "",
                Some(_) => "&",
            };
            address = format!("{whole}{sign}{}{after}", self.query.join("&"));
        }
        let ends_as_lf = match &body {
            Some(Body::Json(content) | Body::Xml(content) | Body::Text(content)) => {
                matches!(content, Content::Text { text, .. } if text.contains("\r\n"))
            }
            Some(Body::Form { .. } | Body::Multipart { .. } | Body::File { .. }) | None => false,
        };
        if ends_as_lf {
            self.leave_out("CRLF", Why::LineEnds);
        }
        Ok(Pasted {
            shell,
            method,
            address,
            headers: self.headers,
            body,
            left_out: self.left_out,
            variables,
        })
    }

    /// `user:password`.
    fn basic(&mut self, user: &str) {
        if self.has_header("authorization") {
            return;
        }
        // `Basic` sends the password itself: it does not take the place of what signs with it or
        // proves it. cURL would ask for one that is not there, and what a variable is worth is
        // not known.
        if !self.other_ways.is_empty() || !user.contains(':') || variables_in(user).0 > 0 {
            return self.leave_out("--user", Why::NotHere);
        }
        let value = format!("Basic {}", STANDARD.encode(user));
        self.own_header("Authorization", value);
    }

    fn body(&mut self) -> Option<Body> {
        let data = std::mem::take(&mut self.data);
        if !self.parts.is_empty() {
            if !data.is_empty() {
                self.leave_out("--data", Why::NotHere);
            }
            let parts = std::mem::take(&mut self.parts);
            // The one that is sent says what separates its parts.
            self.headers.retain(|row| {
                let is_type = row.name.eq_ignore_ascii_case("content-type");
                let value = row.value.as_deref().unwrap_or_default();
                !(is_type && value.trim().eq_ignore_ascii_case("multipart/form-data"))
            });
            return Some(Body::Multipart { parts });
        }
        if let Some(file) = self.upload.take() {
            if !data.is_empty() {
                self.leave_out("--data", Why::NotHere);
            }
            return Some(Body::File { file });
        }
        if data.is_empty() {
            return None;
        }
        let mut texts = Vec::new();
        let mut files = Vec::new();
        for one in data {
            match one {
                Data::Text(text) => texts.push(text),
                Data::File(file) => files.push(file),
            }
        }
        if self.get {
            if !files.is_empty() {
                self.leave_out("--data @", Why::NotHere);
            }
            self.query
                .extend(texts.into_iter().filter(|text| !text.is_empty()));
            return None;
        }
        if self.is_json && !self.has_header("accept") {
            self.own_header("Accept", "application/json".into());
        }
        // A body is a text or a file, and not one after the other.
        if texts.is_empty() && files.len() == 1 {
            return files.pop().map(|file| self.of_a_file(file));
        }
        if !files.is_empty() {
            self.leave_out("--data @", Why::NotHere);
        }
        let text = texts.join(if self.is_json { "" } else { "&" });
        Some(self.of_a_text(text))
    }

    /// What `Content-Type` says, and whether it is written as `usual` is and can go.
    fn content_type(&self) -> Option<String> {
        let is_type = |row: &&Row| row.name.eq_ignore_ascii_case("content-type");
        let row = self.headers.iter().find(is_type)?;
        Some(row.value.as_deref().unwrap_or_default().to_lowercase())
    }

    /// Without the `Content-Type` that a body of its kind has anyway.
    fn without_type(&mut self, usual: &str) {
        self.headers.retain(|row| {
            let is_type = row.name.eq_ignore_ascii_case("content-type");
            let value = row.value.as_deref().unwrap_or_default();
            !(is_type && value.trim().eq_ignore_ascii_case(usual))
        });
    }

    fn of_a_file(&mut self, file: String) -> Body {
        if self.is_json {
            self.without_type("application/json");
            return Body::Json(Content::File { file });
        }
        if self.content_type().is_none() && !self.says_no_type {
            self.own_header("Content-Type", FORM.into());
        }
        Body::File { file }
    }

    fn of_a_text(&mut self, text: String) -> Body {
        let said = self.content_type();
        let media = said.as_deref().unwrap_or(FORM);
        let media = media
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if media == "multipart/form-data"
            && let Some(parts) = parts_of(said.as_deref().unwrap_or_default(), &self.headers, &text)
        {
            self.headers
                .retain(|row| !row.name.eq_ignore_ascii_case("content-type"));
            return Body::Multipart { parts };
        }
        if media == FORM
            && !self.is_json
            && let Some(fields) = fields_of(&text)
        {
            self.without_type(FORM);
            return Body::Form { fields };
        }
        let start = text.trim_start();
        let looks_like_json = start.starts_with(['{', '[']);
        let is_of = |kind: &str| {
            media == format!("application/{kind}")
                || media == format!("text/{kind}")
                || media.ends_with(&format!("+{kind}"))
        };
        let content = Content::Text {
            variables: !has_other_braces(&text),
            text: text.clone(),
        };
        if self.is_json || is_of("json") {
            self.without_type("application/json");
            return Body::Json(content);
        }
        if is_of("xml") {
            self.without_type("application/xml");
            return Body::Xml(content);
        }
        if said.is_none() && !self.says_no_type {
            // What cURL says of a body when nobody else does, whatever it is.
            self.own_header("Content-Type", FORM.into());
        }
        if looks_like_json && !start.starts_with("{{") {
            Body::Json(content)
        } else {
            Body::Text(content)
        }
    }
}

const FORM: &str = "application/x-www-form-urlencoded";

/// Whether `text` has braces that are of another program, as `{{ x }}` or the `{{$json.a}}` of
/// n8n: it goes as it is.
fn has_other_braces(text: &str) -> bool {
    pieces(text).into_iter().any(|piece| match piece {
        Piece::Mistyped => true,
        Piece::MadeUp(name) => !made_up::is_one(name),
        Piece::Text(_) | Piece::Variable(_) => false,
    })
}

fn part(name: &str, value: Option<String>, file: Option<String>) -> Part {
    Part {
        name: name.to_owned(),
        value,
        file,
        content_type: None,
        enabled: true,
        description: None,
    }
}

/// The content of a `-F`, which can be between quotes, and what is after it.
fn first_word(text: &str, is_file: bool) -> (String, &str) {
    let ends = |c: char| c == ';' || (is_file && c == ',');
    let Some(inside) = text.strip_prefix('"') else {
        let len = text.find(ends).unwrap_or(text.len());
        return (text[..len].to_owned(), &text[len..]);
    };
    let mut word = String::new();
    let mut letters = inside.char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '"' => {
                let after = &inside[at + 1..];
                let len = after.find(ends).unwrap_or(after.len());
                return (word, &after[len..]);
            }
            '\\' => match letters.clone().next() {
                Some((_, escaped @ ('"' | '\\'))) => {
                    letters.next();
                    word.push(escaped);
                }
                Some(_) | None => word.push('\\'),
            },
            letter => word.push(letter),
        }
    }
    // Never closed: it was no quote.
    let len = text.find(ends).unwrap_or(text.len());
    (text[..len].to_owned(), &text[len..])
}

/// What `--data-urlencode` makes of `text`, `=text` or `name=text`. `None`: it is of a file.
fn encoded(text: &str) -> Option<String> {
    let equals = text.find('=');
    let is_file = text
        .find('@')
        .is_some_and(|at| equals.is_none_or(|e| at < e));
    if is_file {
        return None;
    }
    let (name, value) = match equals {
        Some(at) => (&text[..at], &text[at + 1..]),
        None => ("", text),
    };
    let written = around_variables(value, |text| {
        form_urlencoded::byte_serialize(text.as_bytes()).collect()
    });
    Some(if name.is_empty() {
        written
    } else {
        format!("{name}={written}")
    })
}

/// `address` with the name of the `file` that is sent to it, as cURL adds it when the path does
/// not end in one. With a query it adds nothing.
fn with_file_name(address: &str, file: &str) -> String {
    let (whole, after) = address.split_at(address.find('#').unwrap_or(address.len()));
    let (path, query) = whole.split_once('?').unwrap_or((whole, ""));
    let name = file.rsplit(['/', '\\']).next().unwrap_or_default();
    let host = path.find("://").map(|at| at + 3);
    let sign = match path[host.unwrap_or_default()..].find('/') {
        Some(_) if path.ends_with('/') => "",
        // `{{url}}` may have a path or not.
        None if host.is_some() => "/",
        Some(_) | None => return address.to_owned(),
    };
    if !query.is_empty() || name.is_empty() {
        return address.to_owned();
    }
    let name = around_variables(name, encoded_in_path);
    format!("{path}{sign}{name}{after}")
}

/// The `user:password` of an address, decoded, and the address without it.
fn user_of(address: &str) -> Option<(String, String)> {
    let (scheme, after) = address.split_once("://")?;
    let len = after.find(['/', '?', '#']).unwrap_or(after.len());
    let (user, host) = after[..len].rsplit_once('@')?;
    // What means something in a form is one more letter here.
    let letters = [('+', "%2B"), ('&', "%26"), ('=', "%3D")];
    let user = letters
        .iter()
        .fold(user.to_owned(), |user, (sign, is)| user.replace(*sign, is));
    let (decoded, _) = form_urlencoded::parse(user.as_bytes()).next()?;
    Some((
        decoded.into_owned(),
        format!("{scheme}://{host}{}", &after[len..]),
    ))
}

/// The rows that `text` is made of, if it is a form.
fn fields_of(text: &str) -> Option<Vec<Row>> {
    let is_field = |piece: &str| {
        let name = piece.split_once('=').map(|(name, _)| name);
        name.is_some_and(|name| {
            !name.is_empty() && !name.contains(|c: char| c.is_whitespace() || "{}\"<>".contains(c))
        })
    };
    let text = text.trim_end_matches(['\r', '\n']);
    if text.is_empty() || !text.split('&').all(is_field) {
        return None;
    }
    let rows: Vec<Row> = form_urlencoded::parse(made_up::for_a_form(text).as_bytes())
        .map(|(name, value)| Row::new(name, value))
        .collect();
    // Bytes that are no text would be others.
    let is_whole = |row: &Row| {
        let value = row.value.as_deref().unwrap_or_default();
        !row.name.contains('\u{fffd}') && !value.contains('\u{fffd}')
    };
    rows.iter().all(is_whole).then_some(rows)
}

/// The parts that `text` is made of, if they are as `Content-Type` says: a browser copies a form
/// with them written. A file is only named there, and not what it has.
fn parts_of(said: &str, headers: &[Row], text: &str) -> Option<Vec<Part>> {
    // As it is written: `said` is in lower case.
    let is_type = |row: &&Row| row.name.eq_ignore_ascii_case("content-type");
    let written = headers.iter().find(is_type)?.value.as_deref()?;
    let at = said.find("boundary=")? + "boundary=".len();
    let boundary = written
        .get(at..)?
        .split(';')
        .next()?
        .trim()
        .trim_matches('"');
    let text = text.replace("\r\n", "\n");
    let line = format!("--{boundary}");
    let inside = text.strip_prefix(&line)?;
    let end = inside.rfind(&format!("\n{line}--"))?;
    let mut parts = Vec::new();
    for written in inside[..end].split(&format!("\n{line}\n")) {
        let written = if parts.is_empty() {
            written.strip_prefix('\n')?
        } else {
            written
        };
        let (says, value) = match written.strip_prefix('\n') {
            Some(_) => return None,
            None => written.split_once("\n\n").or_else(|| {
                // With nothing in it.
                written.strip_suffix('\n').map(|says| (says, ""))
            })?,
        };
        let mut one = part("", Some(value.to_owned()), None);
        let mut has_name = false;
        for line in says.lines() {
            let (name, value) = line.split_once(':')?;
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-type") {
                one.content_type = Some(value.to_owned());
            } else if name.eq_ignore_ascii_case("content-disposition") {
                one.name = parameter(value, "name")?;
                has_name = true;
                if let Some(file) = parameter(value, "filename") {
                    (one.value, one.file) = (None, Some(file));
                }
            }
        }
        if !has_name {
            return None;
        }
        parts.push(one);
    }
    Some(parts)
}

/// `form-data; name="this"`.
fn parameter(value: &str, name: &str) -> Option<String> {
    let start = format!("; {name}=\"");
    let inside = &value[value.find(&start)? + start.len()..];
    let written = &inside[..inside.find('"')?];
    Some(
        written
            .replace("%22", "\"")
            .replace("%0D", "\r")
            .replace("%0A", "\n"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Pasted {
        read_curl(text, None).unwrap_or_else(|error| panic!("{text}: {error}"))
    }

    fn headers(pasted: &Pasted) -> Vec<String> {
        let row = |row: &Row| format!("{}: {}", row.name, row.value.as_deref().unwrap());
        pasted.headers.iter().map(row).collect()
    }

    fn left_out(pasted: &Pasted) -> Vec<(&str, Why)> {
        let one = |one: &'_ LeftOut| (one.what.clone(), one.why);
        let all: Vec<(String, Why)> = pasted.left_out.iter().map(one).collect();
        all.into_iter()
            .map(|(what, why)| (&*what.leak(), why))
            .collect()
    }

    fn json(text: &str) -> Option<Body> {
        Some(Body::Json(Content::Text {
            text: text.into(),
            variables: true,
        }))
    }

    fn form(fields: &[(&str, &str)]) -> Option<Body> {
        let fields = fields.iter().map(|&(name, value)| Row::new(name, value));
        Some(Body::Form {
            fields: fields.collect(),
        })
    }

    #[test]
    fn what_is_copied_from_a_browser_is_the_same_request_in_every_shell() {
        for text in [
            "curl 'https://api.test/v1/users?q=a%20b' \\\n  -X 'PUT' \\\n  -H 'accept: */*' \\\n  -H 'content-type: application/json' \\\n  -b 'sid=1; theme=dark' \\\n  --data-raw $'{\"name\":\"it\\'s \\\\\"ana\\\\\"\"}' \\\n  --compressed",
            "curl --request PUT --url \"https://api.test/v1/users?q=a%20b\" -H \"accept: */*\" -H \"content-type: application/json\" --cookie \"sid=1; theme=dark\" -d \"{\\\"name\\\":\\\"it's \\\\\\\"ana\\\\\\\"\\\"}\" -sS",
            "curl ^\"https://api.test/v1/users?q=a^%^20b^\" ^\n  -X ^\"PUT^\" ^\n  -H ^\"accept: */*^\" ^\n  -H ^\"content-type: application/json^\" ^\n  -b ^\"sid=1; theme=dark^\" ^\n  --data-raw ^\"^{^\\^\"name^\\^\":^\\^\"it's ^\\^\\^\\^\"ana^\\^\\^\\^\"^\\^\"^}^\" ^\n  --compressed",
            "curl.exe 'https://api.test/v1/users?q=a%20b' `\n  -X PUT `\n  -H 'accept: */*' -H 'content-type: application/json' `\n  -b 'sid=1; theme=dark' `\n  --data-raw '{\\\"name\\\":\\\"it''s \\\\\\\"ana\\\\\\\"\\\"}'",
        ] {
            let pasted = read(text);
            assert_eq!(pasted.method, "PUT", "{text}");
            assert_eq!(pasted.address, "https://api.test/v1/users?q=a%20b");
            assert_eq!(
                headers(&pasted),
                ["accept: */*", "Cookie: sid=1; theme=dark"]
            );
            let body = json(r#"{"name":"it's \"ana\""}"#);
            assert!(pasted.body == body, "{text}");
            assert_eq!(pasted.left_out, []);
        }
    }

    #[test]
    fn a_method_is_what_the_options_make_it() {
        for (text, method) in [
            ("curl a", "GET"),
            ("curl -I a", "HEAD"),
            ("curl -d x=1 a", "POST"),
            ("curl -F x=1 a", "POST"),
            ("curl -T f a", "PUT"),
            ("curl -G -d x=1 a", "GET"),
            ("curl -XPATCH -d x=1 a", "PATCH"),
            ("$ curl a", "GET"),
            ("/usr/bin/curl a", "GET"),
        ] {
            assert_eq!(read(text).method, method, "{text}");
        }
        assert_eq!(read("curl a.test/x").address, "http://a.test/x");
        assert_eq!(read("curl '{{base}}/x'").address, "{{base}}/x");
        for text in ["", "wget a", "curlie a", "echo curl a", "$ ", "curling a"] {
            let error = read_curl(text, None).map(|_| ()).unwrap_err();
            assert_eq!(error, NotCurl::AnotherCommand, "{text}");
        }
        for text in ["curl", "curl -s", "curl ''", "curl -H a:b"] {
            let error = read_curl(text, None).map(|_| ()).unwrap_err();
            assert_eq!(error, NotCurl::NoAddress, "{text}");
        }
    }

    #[test]
    fn headers_are_the_ones_that_curl_would_send() {
        let pasted = read(
            "curl a -H 'X-A:1' -H 'X-Empty;' -H 'Accept:' -H 'X-None:' -H 'Content-Length: 3' \
             -H ':authority: a' -A me -e 'http://b;auto' -b a=1 -b b=2 --oauth2-bearer t -r 0-9",
        );
        assert_eq!(
            headers(&pasted),
            [
                "X-A: 1",
                "X-Empty: ",
                "User-Agent: me",
                "Referer: http://b",
                "Authorization: Bearer t",
                "Range: bytes=0-9",
                "Cookie: a=1; b=2"
            ]
        );
        assert_eq!(left_out(&pasted), [("-H Accept:", Why::NotHere)]);
        for (text, address) in [
            ("curl -u ana:p@ss https://a/x", "https://a/x"),
            ("curl https://ana:p%40ss@a/x", "https://a/x"),
        ] {
            let pasted = read(text);
            assert_eq!(headers(&pasted), ["Authorization: Basic YW5hOnBAc3M="]);
            assert_eq!(
                (pasted.address.as_str(), &*pasted.left_out),
                (address, &[][..])
            );
        }
        for (address, header) in [
            ("ana:p&ss=1+2%25@a", "YW5hOnAmc3M9MSsyJQ=="),
            ("ana:=&=@a", "YW5hOj0mPQ=="),
            ("ana:&@a", "YW5hOiY="),
        ] {
            let pasted = read(&format!("curl 'https://{address}/x'"));
            assert_eq!(
                headers(&pasted),
                [format!("Authorization: Basic {header}")],
                "{address}"
            );
            assert_eq!(pasted.address, "https://a/x");
        }
        // Without its password, or with one that is not known.
        for text in ["curl -u ana a", "curl -u \"ana:$PASSWORD\" a"] {
            let pasted = read(text);
            assert_eq!(headers(&pasted), [""; 0]);
            assert_eq!(left_out(&pasted), [("--user", Why::NotHere)]);
        }
    }

    /// `Basic` sends the password, or the key that signs, to whoever answers there.
    #[test]
    fn a_user_for_another_way_to_say_who_it_is_is_not_sent() {
        for way in [
            "--digest",
            "--ntlm",
            "--ntlm-wb",
            "--negotiate",
            "--anyauth",
            "--aws-sigv4 aws:amz:eu-west-1:s3",
            "--digest --basic",
        ] {
            let option = way.split(' ').next().unwrap();
            for text in [
                format!("curl {way} -u ana:hunter2 https://a.test/"),
                format!("curl -u ana:hunter2 https://a.test/ {way}"),
                format!("curl {way} https://ana:hunter2@a.test/"),
            ] {
                let pasted = read(&text);
                assert_eq!(headers(&pasted), [""; 0], "{text}");
                assert_eq!(pasted.address, "https://a.test/");
                let said = [(option, Why::NotHere), ("--user", Why::NotHere)];
                assert_eq!(left_out(&pasted), said, "{text}");
            }
        }
        for way in ["--basic", "--digest --no-digest", "--proxy-digest"] {
            let pasted = read(&format!("curl {way} -u ana:x https://a.test/"));
            assert_eq!(headers(&pasted), ["Authorization: Basic YW5hOng="], "{way}");
        }
    }

    /// Each one is what cURL 8.21 sends.
    #[test]
    fn a_file_that_is_uploaded_to_a_folder_goes_to_its_name() {
        for (address, sent) in [
            ("https://a.test", "https://a.test/a%20b%26%7Bc%7D.txt"),
            ("https://a.test/", "https://a.test/a%20b%26%7Bc%7D.txt"),
            ("https://a.test/dir", "https://a.test/dir"),
            (
                "https://a.test/dir/",
                "https://a.test/dir/a%20b%26%7Bc%7D.txt",
            ),
            (
                "https://a.test/dir/?",
                "https://a.test/dir/a%20b%26%7Bc%7D.txt",
            ),
            ("https://a.test/dir/?q=1", "https://a.test/dir/?q=1"),
            ("https://a.test?q=1", "https://a.test?q=1"),
            ("{{base}}/dir/", "{{base}}/dir/a%20b%26%7Bc%7D.txt"),
            ("{{url}}", "{{url}}"),
        ] {
            for file in ["a b&{c}.txt", "../x/a b&{c}.txt", "C:\\x\\a b&{c}.txt"] {
                let pasted = read(&format!("curl -T '{file}' '{address}'"));
                assert_eq!(pasted.address, sent, "{file}");
                assert!(pasted.body == Some(Body::File { file: file.into() }));
            }
        }
        let pasted = read("curl -T \"x/$NAME (1).txt\" https://a.test/ --url-query q=1");
        assert_eq!(pasted.address, "https://a.test/{{NAME}}%20%281%29.txt?q=1");
    }

    #[test]
    fn a_value_with_a_variable_is_encoded_around_it() {
        let pasted = read("curl a --data-urlencode \"note=R&D 100% $X\" -d b=1");
        let fields = [("note", "R&D 100% {{X}}"), ("b", "1")];
        assert!(pasted.body == form(&fields));
        let pasted = read("curl a -G --data-urlencode \"q=a&b $X\"");
        assert_eq!(pasted.address, "http://a?q=a%26b+{{X}}");
    }

    #[test]
    fn data_is_a_form_a_text_or_a_file_as_its_type_says() {
        let pasted = read("curl a -d 'a=1' -d 'b=x%20y+z' --data-urlencode 'c=ñ&='");
        assert!(pasted.body == form(&[("a", "1"), ("b", "x y z"), ("c", "ñ&=")]));
        assert_eq!(headers(&pasted), [""; 0], "a form says so itself");

        // With no type, what cURL says of it, though it is something else.
        let pasted = read(r#"curl a -d '{"a":"b=c"}'"#);
        assert!(pasted.body == json(r#"{"a":"b=c"}"#));
        let says = "Content-Type: application/x-www-form-urlencoded";
        assert_eq!(headers(&pasted), [says]);

        let pasted = read(r#"curl a -H 'Content-Type:' -d '{"a":1}' "#);
        assert!(pasted.body == json(r#"{"a":1}"#));
        assert_eq!(headers(&pasted), [""; 0]);

        let pasted = read(r#"curl a --json '{"a":' --json '1}'"#);
        assert!(pasted.body == json(r#"{"a":1}"#));
        assert_eq!(headers(&pasted), ["Accept: application/json"]);

        let pasted = read("curl a -H 'content-type: application/vnd.a+json' -d '[]'");
        assert!(pasted.body == json("[]"));
        assert_eq!(headers(&pasted), ["content-type: application/vnd.a+json"]);

        let pasted = read("curl a -H 'Content-Type: text/xml' -d '<a/>'");
        assert!(matches!(pasted.body, Some(Body::Xml(_))));

        // A `{{` that is no variable of ours, nor made up, is a text.
        for (text, variables) in [
            ("{{ x }}", false),
            ("{{$json.a}} {{$guid}}", false),
            ("{{$index}}", false),
            ("{{$guid}} {{x}}", true),
        ] {
            let pasted = read(&format!("curl a -H 'Content-Type: text/plain' -d '{text}'"));
            let text = text.to_owned();
            assert!(pasted.body == Some(Body::Text(Content::Text { text, variables })));
        }

        for (text, body) in [
            (
                "curl a --data-binary @f.bin",
                Body::File {
                    file: "f.bin".into(),
                },
            ),
            (
                "curl a -T f.bin",
                Body::File {
                    file: "f.bin".into(),
                },
            ),
            (
                "curl a --json @f.json",
                Body::Json(Content::File {
                    file: "f.json".into(),
                }),
            ),
        ] {
            assert!(read(text).body == Some(body), "{text}");
        }
        assert!(read("curl a --data-raw @f=1").body == form(&[("@f", "1")]));
        // A `+` is a space there, but not the one of what is made up.
        let body = read("curl a -d 'a=b+c&d={{$date:+2d}}+{{e}}'").body;
        assert!(body == form(&[("a", "b c"), ("d", "{{$date:+2d}} {{e}}")]));

        let pasted =
            read("curl 'a?x=1#top' -G -d 'q=a b' --data-urlencode 'r=c d' --url-query s=1");
        assert_eq!(pasted.address, "http://a?x=1&s=1&q=a b&r=c+d#top");
        assert!(pasted.body.is_none());
    }

    #[test]
    fn a_form_in_parts_is_read_from_its_options_and_from_what_a_browser_writes() {
        let pasted = read(
            r#"curl a -H 'Content-Type: multipart/form-data' -F 'a=1;type=text/plain; charset=utf-8' -F 'b=@"C:\\x;y.png";type=image/png' -F 'c="x;\"y"' --form-string 'd=@e;f' -F g=@h.txt"#,
        );
        let Some(Body::Multipart { parts }) = &pasted.body else {
            panic!("no parts");
        };
        let shown: Vec<String> = parts
            .iter()
            .map(|p| {
                let says = p.value.as_ref().or(p.file.as_ref()).unwrap();
                let kind = if p.file.is_some() { "@" } else { "" };
                let content_type = p.content_type.as_deref().unwrap_or("-");
                format!("{}={kind}{says} {content_type}", p.name)
            })
            .collect();
        assert_eq!(
            shown,
            [
                "a=1 text/plain; charset=utf-8",
                "b=@C:\\x;y.png image/png",
                "c=x;\"y -",
                "d=@e;f -",
                "g=@h.txt -"
            ]
        );
        assert_eq!(headers(&pasted), [""; 0]);
        assert_eq!(pasted.left_out, []);

        let pasted = read(
            r#"curl a -H 'content-type: multipart/form-data; boundary=----WebKitX' --data-raw $'------WebKitX\r\nContent-Disposition: form-data; name="one"\r\n\r\ntwo\r\nlines\r\n------WebKitX\r\nContent-Disposition: form-data; name="none"\r\n\r\n\r\n------WebKitX\r\nContent-Disposition: form-data; name="f"; filename="a.png"\r\nContent-Type: image/png\r\n\r\n\r\n------WebKitX--\r\n'"#,
        );
        let file = Part {
            content_type: Some("image/png".into()),
            ..part("f", None, Some("a.png".into()))
        };
        let parts = vec![
            part("one", Some("two\nlines".into()), None),
            part("none", Some(String::new()), None),
            file,
        ];
        assert!(pasted.body == Some(Body::Multipart { parts }));
        assert_eq!((headers(&pasted).len(), pasted.left_out.len()), (0, 0));
    }

    #[test]
    fn everything_that_is_not_understood_is_said() {
        let pasted = read(
            "curl -kL --proxy http://u:hunter2@p --cert c.pem:hunter2 --frobnicate=hunter2 -8 \
             -K cfg -b jar.txt -H @h.txt -F a -d @- --max-time 5 https://a https://b --no-alpn \
             -sSvi -o out.txt --compressed -w '%{http_code}' --no-progress-meter -H \"D: $(date)\" \
             | jq .",
        );
        assert_eq!(
            left_out(&pasted),
            [
                ("-k", Why::Unsafe),
                ("-L", Why::NotHere),
                ("--proxy", Why::NotHere),
                ("--cert", Why::NotHere),
                ("--frobnicate", Why::Unknown),
                ("-8", Why::Unknown),
                ("-K", Why::NotHere),
                ("-b", Why::NotHere),
                ("-H", Why::NotHere),
                ("-F", Why::NotHere),
                ("-d", Why::Terminal),
                ("--max-time", Why::NotHere),
                ("$(date)", Why::NotRun),
                ("| jq .", Why::Another),
                ("https://b", Why::Another),
            ]
        );
        assert_eq!(pasted.address, "https://a");
        assert!(!format!("{:?}", pasted.left_out).contains("hunter2"));

        let pasted = read("curl a --next -d x b");
        assert_eq!(left_out(&pasted), [("--next", Why::Another)]);
        assert_eq!(
            (pasted.method.as_str(), &*pasted.address),
            ("GET", "http://a")
        );
        let pasted = read("curl 'https://a/{b,c}/[1-3]'");
        assert_eq!(left_out(&pasted), [("[…] {…}", Why::NotHere)]);
        assert_eq!(read("curl 'https://[::1]/{id}'").left_out, []);
        let pasted = read("curl a -H 'Content-Type: text/plain' -d $'a\\r\\nb'");
        assert_eq!(left_out(&pasted), [("CRLF", Why::LineEnds)]);
        let pasted = read("curl \"https://$HOST/x\" -H \"Authorization: Bearer $TOKEN\"");
        assert_eq!(pasted.address, "https://{{HOST}}/x");
        assert_eq!(headers(&pasted), ["Authorization: Bearer {{TOKEN}}"]);
        assert_eq!(pasted.variables, ["HOST", "TOKEN"]);
    }

    #[test]
    fn a_command_that_is_cut_anywhere_is_read_or_refused_and_never_panics() {
        for whole in [
            r#"curl 'https://ana:b@á.test/{a,b}?x=[1]#y' -H 'a: "b\"' -F 'c=@"d\"e";type=x' -d $'\xc3\u00f1' --data-urlencode "$(x)" -b ñ=1"#,
            "curl.exe \"$env:A${b}\" @'\nx\n'@ `\n -d '{\\\"a\\\":1}'",
            "curl ^\"a^%^20^\" ^\n -d ^\"b^\n\nc^\" %A% \"\\\\\"",
        ] {
            let ends = whole.char_indices().map(|(at, _)| at).chain([whole.len()]);
            for end in ends {
                for shell in [None].into_iter().chain(Shell::ALL.map(Some)) {
                    let _ = read_curl(&whole[..end], shell);
                    let _ = read_curl(&format!("curl {}", &whole[end..]), shell);
                }
            }
        }
    }
}
