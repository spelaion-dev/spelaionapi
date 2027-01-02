//! Where the server of an address is, and who sends to it, as the `url` crate finds them: the app
//! reads an address with it, and `https:ana:my pass@a.test` has a user, a password and a server.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use url::Url;

use crate::collections::split_address;

/// What a text is, by where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// It can be a whole address, and it says so itself.
    Any,
    /// What a variable of an environment is worth. It is `Any`, and it can also be what goes after
    /// a scheme: `ana:hunter2@a.test`. Anywhere else that is `user:ana@a.test`, whose email it is.
    Variable,
    /// Of a request or of a folder: a variable can start it.
    Address,
    /// A host, with its port or not, or what a variable gives to one.
    Server,
    /// For people: `https://a.test, or ana@b.test` says whom to write to, and has no user.
    Note,
}

/// `{{name}}`, or `${env:NAME}` in an environment: what it is worth is not known here.
static VARIABLES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{\{[^{}/\\?#@]*\}\}|\$\{[^{}/\\?#@]*\}").expect("a regular expression")
});

/// What is before the server of an address, however whoever reads it finds it: `https:\\a.test`
/// says one too, and an end of line is taken out wherever it is.
static BEFORE_SERVER: LazyLock<Regex> = LazyLock::new(|| {
    // `~` is any end of line, or a tab.
    let written = concat!(
        r"^\s*(?:(?i:h~t~t~p~(?:s~)?:)[/\\\t\r\n]*",
        r"|(?:[A-Za-z][0-9A-Za-z_+.-]*|\{\{[\w.-]+\}\}):[/\\]{2,})",
    );
    Regex::new(&written.replace('~', r"[\t\r\n]*")).expect("a regular expression")
});

/// What can be between a scheme and a server, however many there are.
const SLASHES: [char; 5] = ['/', '\\', '\t', '\r', '\n'];

/// `text` with each of its variables as a word as long: all the rest is where it was.
fn with_words(text: &str) -> Cow<'_, str> {
    VARIABLES.replace_all(text, |variable: &Captures<'_>| {
        "x".repeat(variable[0].len())
    })
}

/// The same, in what a variable gives to a server: another one can have what is before it, as in
/// `s://a.test`, `//a.test` or `/a.test`.
static BEFORE_HALF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?i:(?:(?:(?:h?t)?t)?p)?s?:)?[/\\\t\r\n]*").expect("a regular expression")
});

/// The same, with what the computer gives to it in between: `${env:NAME}/a.test`.
static BEFORE_HALF_WITH_REFERENCES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^[\s\x00-\x20]*(?i:(?:(?:(?:h?t)?t)?p)?s?:)?(?:[/\\\s\x00-\x20]*\$\{[^{}]*\})+[/\\\s\x00-\x20]*",
    )
    .expect("a regular expression")
});

/// Past what is before the server in `text`, which a variable gives to one, when each
/// `${env:NAME}` there is worth nothing: `https://${env:NAME}/a.test` goes to `a.test` then. 0: it
/// has none there.
pub(crate) fn start_after_references(text: &str) -> usize {
    let before = BEFORE_HALF_WITH_REFERENCES.find(text);
    before.map_or(0, |before| before.end())
}

/// Where the server of `text` is, with who sends to it, when it has one.
pub(crate) fn server_in(text: &str, kind: Kind) -> Option<Range<usize>> {
    let before = BEFORE_SERVER.find(text).map(|before| before.end());
    let start = match kind {
        Kind::Any | Kind::Variable | Kind::Note => before?,
        Kind::Address => before.or_else(|| split_address(text).map(|_| 0))?,
        Kind::Server => before.unwrap_or(0).max(start_of_half(text)),
    };
    let len = text[start..].find(['/', '\\', '?', '#', ' ']);
    Some(start..len.map_or(text.len(), |len| start + len))
}

/// Past what is before the server in `text`, which a variable gives to one.
fn start_of_half(text: &str) -> usize {
    BEFORE_HALF.find(text).map_or(0, |before| before.end())
}

/// Whether `url`, which says where a request goes, finds a server in `address`, whatever its
/// variables are worth; and then, whether a `\` is a `/` in it.
fn read_by_url(address: &str) -> Option<bool> {
    let mut whole = String::with_capacity(address.len());
    let mut is_in_port = false;
    let mut is_first = true;
    let mut from = 0;
    for variable in VARIABLES.find_iter(address) {
        let written = &address[from..variable.start()];
        from = variable.end();
        is_first &= written.trim().is_empty();
        whole.push_str(written);
        let before_digits = written.trim_end_matches(|c: char| c.is_ascii_digit());
        if !before_digits.is_empty() {
            is_in_port = before_digits.ends_with(':');
        }
        // A port has no letters, and can be left out.
        if !is_in_port {
            let left = &address[from..];
            let is_scheme = is_first && (left.starts_with("://") || left.starts_with(":\\\\"));
            whole.push_str(if is_scheme { "https" } else { "x" });
        }
        is_first = false;
    }
    whole.push_str(&address[from..]);
    // Whoever sends takes out more spaces than `url` does.
    let read = Url::parse(whole.trim()).ok()?;
    read.host_str().filter(|host| !host.is_empty())?;
    let of_the_web = ["http", "https", "ws", "wss", "ftp", "file"];
    Some(of_the_web.contains(&read.scheme()))
}

/// Where who sends to the server of `text` starts and where the server is, as `url` finds them:
/// `https:// x@a.test` goes to `a.test`, and `ws:a.test` too.
pub(crate) fn server_read_in(text: &str, kind: Kind) -> Option<(usize, Range<usize>)> {
    let words = with_words(text);
    // `s://a.test` is of the web, where a `\` ends the server: what is before it can be `http`.
    let is_half = kind == Kind::Server && text[..start_of_half(text)].contains(':');
    let read = if is_half { None } else { read_by_url(text) };
    let (start, is_of_the_web) = if let Some(is_of_the_web) = read {
        let scheme = words.find(':')? + 1;
        let rest = words[scheme..].trim_start_matches(SLASHES);
        (words.len() - rest.len(), is_of_the_web)
    } else {
        let is_whole = || BEFORE_SERVER.is_match(text);
        let start = match kind {
            Kind::Any | Kind::Variable | Kind::Note => return None,
            Kind::Address if is_whole() || split_address(text).is_none() => return None,
            Kind::Address => 0,
            Kind::Server => match start_of_half(text) {
                start if text[..start].trim().is_empty() && is_whole() => return None,
                start => start,
            },
        };
        (start, read_by_url(&format!("https://{}", &text[start..]))?)
    };
    let rest = &words[start..];
    let ends = |c: char| matches!(c, '/' | '?' | '#') || (c == '\\' && is_of_the_web);
    let whole = &rest[..rest.find(ends).unwrap_or(rest.len())];
    // Who sends can have spaces, and an `@`.
    let at = whole.rfind('@').map_or(0, |at| at + 1);
    let server = &whole[at..];
    // What is taken out at the end of an address, and nowhere else.
    let is_last = whole.len() == rest.len();
    let is_blank = |c: char| c <= ' ' || c.is_whitespace();
    let len = server.trim_end_matches(|c| is_last && is_blank(c)).len();
    (len > 0).then_some((start, start + at..start + at + len))
}

/// `ana:hunter2@a.test`, which a variable gives to a server: a user, a password and a server, with
/// no spaces and nothing else.
static USER_OF_SERVER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^\s*(([^\s:/\\?#]+):[^\s/\\?#]+)@",
        r"(?:\[[0-9A-Fa-f:.]+\]|(?:[\w.-]|\{\{[\w.-]+\}\}|\$\{[^{}\s]+\})+)(?::\d*)?(?:[/?#]\S*)?\s*$",
    ))
    .expect("a regular expression")
});

/// What is written before somebody's address, and is no user: `mailto:ana@a.test`.
const NO_USERS: [&str; 9] = [
    "mailto", "sip", "sips", "xmpp", "acct", "im", "pres", "cid", "mid",
];

/// Where the user and the password of `text` are, when it is a server with no scheme.
fn user_of_server(text: &str) -> Option<Range<usize>> {
    let found = USER_OF_SERVER.captures(text)?;
    let name = found.get(2)?.as_str().to_lowercase();
    let user = found.get(1).filter(|_| !NO_USERS.contains(&&*name));
    user.map(|user| user.range())
}

/// The same, when it is what is after a scheme: `//ana:my pass@a.test/x`.
fn user_after_slashes(text: &str) -> Option<Range<usize>> {
    let start = text.len() - text.trim_start().len();
    text[start..].strip_prefix("//")?;
    let user = user_as_read(text, Kind::Server)?;
    let (name, password) = text[user.clone()].split_once(':')?;
    (!name.is_empty() && !password.is_empty()).then_some(user)
}

/// Where the user and the password of `text` are, however they are written, without their `@`.
/// `None`: it has none, or nothing before its `@`.
pub(crate) fn user_read_in(text: &str, kind: Kind) -> Option<Range<usize>> {
    let user = user_as_read(text, kind);
    user.or_else(|| match kind {
        Kind::Any => user_after_slashes(text),
        Kind::Variable => user_of_server(text).or_else(|| user_after_slashes(text)),
        Kind::Address | Kind::Server | Kind::Note => None,
    })
}

fn user_as_read(text: &str, kind: Kind) -> Option<Range<usize>> {
    if kind == Kind::Note {
        return None;
    }
    let user = |(start, server): (usize, Range<usize>)| {
        (start + 1 < server.start).then(|| start..server.start - 1)
    };
    if let Some(read) = server_read_in(text, kind) {
        return user(read);
    }
    // One that is half written, as `https://ana:my pass@`, or whose server is none, has a user
    // all the same: with another server, `url` would read it.
    let words = with_words(text);
    let is_scheme = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    let scheme = words.find(':').filter(|at| {
        let scheme = words[..*at].trim_start();
        scheme.chars().all(is_scheme)
    });
    let rest = words[scheme.map_or(0, |at| at + 1)..].trim_start_matches(SLASHES);
    let whole = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let end = words.len() - rest.len() + whole.rfind('@')? + 1;
    // In a text that may be no address, what follows it is more of the text.
    if kind != Kind::Address && !text[end..].trim().is_empty() {
        return None;
    }
    user(server_read_in(&format!("{}x", &text[..end]), kind)?)
}
