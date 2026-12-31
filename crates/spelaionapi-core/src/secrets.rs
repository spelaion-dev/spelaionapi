//! Which values of a request may be a secret that somebody typed, and where they are. What this
//! finds is not copied, is not written without being asked for, and does not follow a request to
//! another server. Kept apart so that a change here needs a person (`.github/CODEOWNERS`).
//!
//! It errs on the side of finding too much: hiding a value that was no secret costs a click, and
//! showing one costs a password. It is no proof: a secret with a common name and no shape of its
//! own, in a body of plain text, is not found.

mod address;
pub(crate) mod keys;

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, LazyLock};

use regex::Regex;

use url::form_urlencoded;

use crate::collections::{
    Auth, Body, Content, GraphQl, GraphQlDocument, Piece, Row, pieces, variables_in,
};

pub(crate) use address::{Kind, server_in, server_read_in, user_read_in};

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

/// The user and the password of an address that is anywhere in a text. Its slashes may be escaped,
/// as a JSON can have them: `\/`, `\u002F`, and with more `\` when it was inside another one.
static USERS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:\\*/|\\+u002[Ff]){2}([^/?#\s"'<>@]+:[^/?#\s"'<>]*)@"#)
        .expect("a regular expression")
});

/// `name=` or `name: `, in a text that says nothing else of itself. Its quotes may be escaped.
static NAMES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"([\w.\[\]%-]+)["'\\]*[ \t]*([=:])[ \t]*"#).expect("a regular expression")
});

/// What ends the value of a `name=`: the next one.
static NEXT_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"&[\w.\[\]%-]+=").expect("a regular expression"));

/// The same in a list of them, as in `Server=a;User Id=b`, or the end of the list.
static NEXT_IN_LIST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"&[\w.\[\]%-]+=|;\s*(?:[\w.-]+(?: +[\w.-]+)*\s*=|$)").expect("a regular expression")
});

/// How a GraphQL document starts, after its comments.
static GRAPHQL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?:\s|#[^\n]*\n)*(?:(?:query|mutation|subscription)\s*\w*\s*[({@]",
        r"|fragment\s+\w+\s+on\s|\{\s*\w+\s*\()",
    ))
    .expect("a regular expression")
});

/// The same, when it is known that it should be one: in its shortest form it says nothing before
/// what it asks for, and it can be half written.
static QUERY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?:[\s,\x{feff}]|#[^\n]*\n)*",
        r"(?:\{|(?:query|mutation|subscription|fragment)\b)",
    ))
    .expect("a regular expression")
});

/// A tag, with whether it closes, its name and its attributes. What is in a `CDATA` or in a
/// comment is no tag.
static MARKUP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?s)<!\[CDATA\[.*?(?:\]\]>|\z)|<!--.*?(?:-->|\z)",
        r#"|<(/?)([\w:.-]+)((?:[^<>"']|"[^"<]*"|'[^'<]*')*|[^<>]*)>"#,
    ))
    .expect("a regular expression")
});

static ATTRIBUTES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"([\w:.-]+)\s*=\s*("[^"]*"|'[^']*')"#).expect("a regular expression")
});

/// What the user and the password of an address are told by.
pub(crate) const USER: &str = "user:password";

/// How many texts are read, each one inside another: a JSON in a string of a JSON in an XML.
/// Whoever writes a text decides how many it has, and each one takes stack and time. What is
/// further in is not looked at: it is taken for a secret.
pub(crate) const DEEPEST: usize = 8;

/// A value that may be secret: what it is called, and where it is in its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub name: String,
    pub at: Range<usize>,
    /// It is no secret itself, but a text that has one: a JSON in a string of another one.
    pub is_around: bool,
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

/// The names that something else says that are of a secret, whatever they look like: the schema
/// of a field. Capitals do not matter.
#[derive(Debug, Default, Clone)]
pub(crate) struct Said(BTreeSet<String>);
/// Nothing says it of any other.
static NONE: Said = Said(BTreeSet::new());

impl Said {
    pub fn contains(&self, name: &str) -> bool {
        !self.0.is_empty() && self.0.contains(&name.to_lowercase())
    }

    /// Whether it was not there.
    pub fn insert(&mut self, name: &str) -> bool {
        self.0.insert(name.to_lowercase())
    }

    pub fn remove(&mut self, name: &str) {
        self.0.remove(&name.to_lowercase());
    }

    /// The variables of a GraphQL `document` that it gives to something whose name says that it
    /// is a secret: `$p`, in `login(password: $p)` or in `login(tokens: [$p])`.
    pub fn add_of_graphql(&mut self, document: &str) {
        let mut given = Vec::new();
        in_brackets(document, Notation::GraphQl, 0, &NONE, &mut given);
        for name in given {
            self.insert(&name);
        }
    }
}

impl<'s> FromIterator<&'s String> for Said {
    fn from_iter<I: IntoIterator<Item = &'s String>>(names: I) -> Self {
        Self(names.into_iter().map(|name| name.to_lowercase()).collect())
    }
}

fn is_one(name: &str, said: &Said) -> bool {
    is_secret_name(name) || said.contains(name)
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

/// The same for what is after a name in a text, where the marks of a JSON may be around it:
/// `"{{token}}",`.
fn is_left_to_variables_in_marks(value: &str) -> bool {
    let (variables, rest) = variables_in(value);
    let rest = rest.replace(['"', '\'', ',', ']', '}'], "");
    let rest = rest.trim().to_lowercase();
    variables > 0 && (rest.is_empty() || SCHEMES.contains(&rest.as_str()))
}

/// Whether `value`, called `name`, may be a secret that is written there.
pub(crate) fn may_be_secret(name: &str, value: &str) -> bool {
    if SHAPES.is_match(value) {
        return true;
    }
    if name.eq_ignore_ascii_case("cookie") {
        // One with no `=` is all value.
        let worth = |pair: &str| pair.find('=').map_or(0, |at| at + 1);
        return !value
            .split(';')
            .all(|pair| is_left_to_variables(&pair[worth(pair)..]));
    }
    is_secret_name(name) && !is_left_to_variables(value)
}

/// What `text` has with the shape of a secret, whatever it is, and who sends an address in it.
pub(crate) fn by_shape(text: &str) -> impl Iterator<Item = Found> {
    let shapes = SHAPES.find_iter(text).map(|found| Found {
        name: String::new(),
        at: found.range(),
        is_around: false,
    });
    let users = USERS.captures_iter(text).filter_map(|found| {
        let user = found.get(1)?;
        let is_one = !is_left_to_variables(&user.as_str().replace(':', ""));
        is_one.then(|| Found {
            name: USER.to_owned(),
            at: user.range(),
            is_around: false,
        })
    });
    shapes.chain(users)
}

/// The `?` that `query` starts with, and each of its parameters, with the `&` that is after it. An
/// address that is inside it has a `?` too, and what is after that one is another parameter; but
/// what is worth a secret can have one, and is a secret to its end.
pub(crate) fn parameters(query: &str) -> Vec<&str> {
    let is_of_a_secret = |part: &str| {
        let name = part.split_once('=').map(|(name, _)| name);
        let read = name.and_then(|name| form_urlencoded::parse(name.as_bytes()).next());
        read.is_some_and(|(name, _)| is_secret_name(&name))
    };
    let mut all = Vec::new();
    for mut piece in query.split_inclusive('&') {
        while let Some(at) = piece.find('?').filter(|at| at + 1 < piece.len()) {
            let (part, rest) = piece.split_at(at + 1);
            if is_of_a_secret(part) {
                break;
            }
            all.push(part);
            piece = rest;
        }
        all.push(piece);
    }
    all
}

/// In an address, without its query: who sends it, and what has the shape of a secret.
pub(crate) fn in_address(address: &str) -> Vec<Found> {
    let user = USER_INFO
        .captures(address)
        .and_then(|found| found.get(1))
        .filter(|user| !is_left_to_variables(&user.as_str().replace(':', "")))
        .map(|user| Found {
            name: USER.to_owned(),
            at: user.range(),
            is_around: false,
        });
    in_order(user.into_iter().chain(by_shape(address)).collect())
}

/// Who sends `text`, when it is an address, as `url` finds them: with spaces, and with no `//`.
fn who_sends(text: &str, kind: Kind) -> Option<Found> {
    let at = user_read_in(text, kind)?;
    let user = &text[at.clone()];
    let is_left = is_left_to_variables(&user.replace(':', ""));
    let after = text.get(at.end + 1..).unwrap_or_default();
    let is_none =
        is_left || (matches!(kind, Kind::Any | Kind::Variable) && is_for_people(user, after));
    (!is_none).then(|| Found {
        name: USER.to_owned(),
        at,
        is_around: false,
    })
}

/// The same, when it has a password. Without one, a text with an address and an email in it reads
/// the same.
fn who_sends_with_password(text: &str, kind: Kind) -> Option<Found> {
    who_sends(text, kind).filter(|user| text[user.at.clone()].contains(':'))
}

/// Whether `user`, which is what is before an `@` in a text that starts with an address, are
/// words and not who sends: `https://a.test:80 is down, tell ana@b.test`. `after` is what follows
/// that `@`. A password can have spaces, and a user a dot: only a sentence that starts with a
/// server and ends with an email is taken for words.
fn is_for_people(user: &str, after: &str) -> bool {
    /// With whom the email is of. With fewer, `john.doe:1234 my pass` would be a sentence.
    const FEWEST: usize = 3;
    let mut words = user.split(' ').filter(|word| !word.trim().is_empty());
    let (server, port) = words
        .next()
        .map(|first| first.split_once(':').unwrap_or((first, "")))
        .unwrap_or_default();
    let is_server =
        (server.contains('.') || server == "localhost") && port.chars().all(|c| c.is_ascii_digit());
    // `is down: tell` has its `:` at the end of a word, and `ana:pass` does not.
    let is_word = |word: &&str| !word.strip_suffix(':').unwrap_or(word).contains(':');
    let rest: Vec<&str> = words.collect();
    let is_sentence = rest.len() >= FEWEST && rest.iter().all(is_word);
    // An email has no path and no port.
    let ends_as_email = after
        .find(['/', '\\', '?', '#', ':'])
        .is_none_or(|at| after[at..].trim() == ":");
    is_server && is_sentence && ends_as_email
}

/// Past the `{{name}}`, or the `{{$name}}`, that starts at `at`.
fn variable_at(text: &str, at: usize) -> Option<usize> {
    let after = text.get(at..)?.strip_prefix("{{")?;
    let end = after.find(['{', '}'])?;
    let whole = &text[at..at + 2 + end + after[end..].starts_with("}}").then_some(2)?];
    let is_one = matches!(pieces(whole)[..], [Piece::Variable(_) | Piece::MadeUp(_)]);
    is_one.then_some(at + whole.len())
}

/// Where `text` starts to say what it is: after its first spaces and variables.
fn start_of(text: &str) -> &str {
    let mut start = text.trim_start();
    while let Some(end) = variable_at(start, 0) {
        start = start[end..].trim_start();
    }
    start
}

/// Whether `text` is a JSON, an XML or a GraphQL document, or starts as one.
pub(crate) fn is_document(text: &str) -> bool {
    let start = start_of(text);
    start.starts_with(['{', '[', '<']) || GRAPHQL.is_match(start)
}

/// Whether `text` is one JSON or several, one after another. It may have variables, and be half
/// written: then all that it has until its end is of a JSON.
fn is_json(text: &str) -> bool {
    let mut json = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(len) = text[from..].find("{{") {
        let at = from + len;
        json.push_str(&text[from..at]);
        // `{{{a}}: 1}` has its variable after the first `{`.
        (from, json) = match variable_at(text, at) {
            Some(end) => (end, json + "0"),
            None => (at + 1, json + "{"),
        };
    }
    json.push_str(&text[from..]);
    serde_json::Deserializer::from_str(&json)
        .into_iter::<serde::de::IgnoredAny>()
        .all(|one| one.map_or_else(|error| error.is_eof(), |_| true))
}

/// Whether `text` is a string of a JSON, and nothing else.
fn is_one_string(text: &str) -> bool {
    let text = text.trim().as_bytes();
    text.len() > 1 && text[0] == b'"' && end_of_string(text, 0) == Some(text.len())
}

/// What may be secret in `text`, and whether each place has its quotes too. What a text says of
/// itself decides how it is read, not what it is said to be.
fn found_in(text: &str) -> (Vec<Found>, bool) {
    found_at(text, 0, &NONE)
}

/// The same, of a text that is inside `depth` others, with the names that are `said` too.
fn found_at(text: &str, depth: usize, said: &Said) -> (Vec<Found>, bool) {
    let start = start_of(text);
    if GRAPHQL.is_match(start) {
        let given = &mut Vec::new();
        (
            in_brackets(text, Notation::GraphQl, depth, said, given),
            true,
        )
    } else if start.starts_with(['{', '[']) && !is_json(start) {
        // A log, an INI file or what a program prints of itself start so too.
        let mut found = in_brackets(text, Notation::Json, depth, said, &mut Vec::new());
        found.extend(in_text(text, said));
        (in_order(found), true)
    } else if start.starts_with(['{', '[']) || is_one_string(start) {
        let given = &mut Vec::new();
        (in_brackets(text, Notation::Json, depth, said, given), true)
    } else if start.starts_with('<') {
        (in_xml(text, depth, said), false)
    } else {
        (in_text(text, said), false)
    }
}

/// The same, of what is written where a GraphQL document goes. If it does not start as one, it is
/// read as any other text.
fn found_in_query(text: &str, said: &Said) -> (Vec<Found>, bool) {
    let start = start_of(text);
    if !start.contains('{') || !QUERY.is_match(start) || is_json(start) {
        return found_at(text, 0, said);
    }
    let mut found = in_brackets(text, Notation::GraphQl, 0, said, &mut Vec::new());
    found.extend(by_shape(text));
    (in_order(found), true)
}

/// What makes secret a text that is a value inside another one, which is inside `depth` more: a
/// JSON in a string of a JSON, or a GraphQL document. It is the only way from one text to the
/// next, so all of them end at `DEEPEST`.
fn secret_inside(text: &str, depth: usize, said: &Said) -> Option<String> {
    let depth = depth + 1;
    if depth > DEEPEST && (is_document(text) || is_one_string(start_of(text))) {
        return Some(String::new());
    }
    let (found, _) = found_at(text, depth, said);
    let found = found.into_iter().next();
    let found = found.or_else(|| who_sends_with_password(text, Kind::Any));
    found.map(|found| found.name)
}

/// How a text that has names, values and brackets is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Notation {
    /// Whatever it has of it: it may be half written, have variables, or names without quotes.
    Json,
    /// Its own variables (`$password`), the types they have and the other names that it gives to
    /// what it asks for are no values.
    GraphQl,
}

/// What is in a bracket of a GraphQL document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holds {
    /// The variables that it has, each with its type.
    Variables,
    /// What it asks for.
    Fields,
    /// What a field is given. In a JSON, everything.
    Values,
}

/// The name of a value, as it is told of each place that it makes secret. Whoever writes a text
/// decides how long it is: of a long one, how it starts is enough.
#[derive(Clone)]
struct Name {
    told: Arc<str>,
    is_secret: bool,
}

impl Name {
    const LONGEST: usize = 100;

    fn new(name: &str, said: &Said) -> Self {
        let is_secret = is_one(name, said);
        let mut told = Cow::Borrowed(name);
        if name.len() > Self::LONGEST {
            told = Cow::Owned(name_to_tell(name));
            while told.len() > Self::LONGEST {
                told.to_mut().pop();
            }
        }
        let told = told.into();
        Self { told, is_secret }
    }
}

/// How `name` is told, when what it has is a secret.
fn secret_name(name: &str, said: &Said) -> Option<Arc<str>> {
    let name = Name::new(name, said);
    name.is_secret.then_some(name.told)
}

/// A name can be a secret too: it is told as one that has none.
fn name_to_tell(name: &str) -> String {
    match SHAPES.find(name) {
        Some(secret) => start_of_secret(secret.as_str()),
        None => name.to_owned(),
    }
}

/// In a JSON or a GraphQL text, inside `depth` others. Each place is a whole value, with its
/// quotes when it has them. The variables that a GraphQL one gives to what is a secret go in
/// `given`.
fn in_brackets(
    text: &str,
    notation: Notation,
    depth: usize,
    said: &Said,
    given: &mut Vec<String>,
) -> Vec<Found> {
    let bytes = text.as_bytes();
    let is_graphql = notation == Notation::GraphQl;
    let mut found = Vec::new();
    // For each bracket that is open, the name that makes secret all that is in it.
    let mut open: Vec<(Option<Arc<str>>, Holds)> = Vec::new();
    // Until the next comma or the next name: a value without quotes can have several words.
    let mut key: Option<Name> = None;
    // The last variable that a GraphQL one has: its type can have brackets before what it is worth.
    let mut variable: Option<Name> = None;
    let mut has_value = false;
    // Where the last line that is of no GraphQL document ends.
    let mut pasted = 0;
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        if let Some(end) = variable_at(text, at) {
            has_value = true;
            at = end;
            continue;
        }
        let holds = open.last().map(|(_, holds)| *holds);
        match byte {
            b'{' | b'[' => {
                let above = open.last().and_then(|(secret, _)| secret.clone());
                let own = key.take().filter(|key| key.is_secret).map(|key| key.told);
                let first = if is_graphql {
                    Holds::Fields
                } else {
                    Holds::Values
                };
                open.push((own.or(above), holds.unwrap_or(first)));
                at += 1;
            }
            b'(' if is_graphql => {
                let above = open.last().and_then(|(secret, _)| secret.clone());
                let first = Holds::Variables;
                open.push((above, holds.map_or(first, |_| Holds::Values)));
                key = None;
                at += 1;
            }
            b'}' | b']' => {
                open.pop();
                key = match open.last() {
                    Some((_, Holds::Variables)) => variable.clone(),
                    Some((_, Holds::Fields | Holds::Values)) | None => None,
                };
                at += 1;
            }
            b')' if is_graphql => {
                open.pop();
                key = None;
                at += 1;
            }
            b',' => {
                key = None;
                at += 1;
            }
            b'!' | b'=' | b'|' | b'&' if is_graphql => at += 1,
            b'#' if is_graphql => {
                let end = end_of_line(text, at);
                found.extend(in_text_at(text, at..end, said));
                at = end;
            }
            b':' => at += 1,
            byte if byte.is_ascii_whitespace() => at += 1,
            _ => {
                let quoted = quoted_at(text, at, notation);
                let is_quoted = quoted.is_some();
                let (end, says) = quoted.unwrap_or_else(|| {
                    let end = end_of_word(bytes, at, notation);
                    (end, Cow::Borrowed(&text[at..end]))
                });
                let place = at..end;
                at = end;
                let secret_key = key.as_ref().filter(|key| key.is_secret);
                let next = (end..bytes.len()).find(|at| !bytes[*at].is_ascii_whitespace());
                if is_graphql
                    && place.start >= pasted
                    && matches!(holds, None | Some(Holds::Fields))
                    && let Some(sign) = next
                    && match bytes[sign] {
                        b'=' => true,
                        b':' => {
                            let after = &text[sign + 1..];
                            holds.is_none() || is_quoted || !is_a_field(&says, after)
                        }
                        _ => false,
                    }
                {
                    pasted = end_of_line(text, place.start);
                    found.extend(in_text_at(text, place.start..pasted, said));
                }
                let next = next.map(|at| bytes[at]);
                // The one that is declared next: a type is no value.
                let is_declared =
                    holds == Some(Holds::Variables) && !is_quoted && says.starts_with('$');
                if next == Some(b':') && (has_value || secret_key.is_none() || is_declared) {
                    if SHAPES.is_match(&says) {
                        let name = String::new();
                        found.push(Found {
                            name,
                            at: place,
                            is_around: false,
                        });
                    }
                    let mut name = Name::new(&says, said);
                    if is_graphql && let Some(own) = says.strip_prefix('$') {
                        name.is_secret |= is_one(own, said);
                        variable = Some(name.clone());
                    }
                    key = Some(name);
                    has_value = false;
                    continue;
                }
                if is_graphql && !is_quoted {
                    let is_name = says.starts_with(|c: char| c.is_alphabetic() || c == '_');
                    let above = open.last().and_then(|(secret, _)| secret.as_ref());
                    match holds {
                        _ if let Some(own) = says.strip_prefix('$') => {
                            if holds != Some(Holds::Variables)
                                && (secret_key.is_some() || above.is_some())
                            {
                                given.push(own.to_owned());
                            }
                            has_value = true;
                            continue;
                        }
                        // What a variable is worth when nobody says it goes after its type.
                        Some(Holds::Variables) if is_name => continue,
                        Some(Holds::Fields) | None if is_name => {
                            key = None;
                            continue;
                        }
                        Some(Holds::Variables | Holds::Fields | Holds::Values) | None => {}
                    }
                }
                has_value = true;
                let is_word = !is_quoted && matches!(&*says, "null" | "true" | "false");
                let above = open.last().and_then(|(secret, _)| secret.as_ref());
                let by_name = secret_key
                    .map(|key| &key.told)
                    .or(above)
                    .filter(|_| !is_word && !is_left_to_variables(&says))
                    .map(|name| name.to_string());
                let by_shape = || {
                    let is_one = SHAPES.is_match(&says);
                    is_one.then(|| {
                        key.as_ref()
                            .map_or(String::new(), |key| key.told.to_string())
                    })
                };
                let inside = || {
                    is_quoted
                        .then(|| secret_inside(&says, depth, said))
                        .flatten()
                };
                let whole = by_name.or_else(by_shape);
                let is_around = whole.is_none();
                if let Some(name) = whole.or_else(inside) {
                    found.push(Found {
                        name,
                        at: place,
                        is_around,
                    });
                }
            }
        }
    }
    // What was pasted is read as both.
    in_order(found)
}

/// Whether `name:` and what goes `after` it can be a field of a GraphQL document with another name,
/// as in `key: name`. What was pasted among them, as a header with its credential, is none.
fn is_a_field(name: &str, after: &str) -> bool {
    const SPACES: [char; 2] = [' ', '\t'];
    const NO_FIELDS: [&str; 3] = ["basic", "bearer", "digest"];
    let is_letter = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
    let is_name = |word: &str| {
        word.bytes().all(|byte| is_letter(&byte)) && !word.starts_with(|c: char| c.is_ascii_digit())
    };
    let is_end = |rest: &str| {
        rest.is_empty()
            || rest.starts_with("...")
            || rest.starts_with(|c: char| c.is_whitespace() || "(){}@,#".contains(c))
    };
    let after = after.trim_start_matches(SPACES);
    let mut end = 0;
    loop {
        if let Some(next) = variable_at(after, end) {
            end = next;
        } else if after.as_bytes().get(end).is_some_and(is_letter) {
            end += 1;
        } else {
            break;
        }
    }
    let (word, rest) = after.split_at(end);
    if !is_name(name) || word.starts_with(|c: char| c.is_ascii_digit()) || !is_end(rest) {
        return false;
    }
    let is_before_credential = is_scheme(word)
        && (name.eq_ignore_ascii_case("authorization")
            || NO_FIELDS.contains(&word.to_lowercase().as_str()));
    let rest = rest.trim_start_matches(SPACES);
    !is_before_credential || (is_end(rest) && !rest.starts_with("{{"))
}

/// The string that starts at `at`: where it ends and what it says. One with `"` may be half
/// written; a `'` that nothing closes starts none.
fn quoted_at(text: &str, at: usize, notation: Notation) -> Option<(usize, Cow<'_, str>)> {
    let rest = &text[at..];
    if notation == Notation::GraphQl
        && let Some(long) = rest.strip_prefix("\"\"\"")
    {
        let len = long.find("\"\"\"");
        let says = &long[..len.unwrap_or(long.len())];
        let end = len.map_or(text.len(), |len| at + len + 6);
        return Some((end, Cow::Borrowed(says)));
    }
    if !rest.starts_with(['"', '\'']) {
        return None;
    }
    match end_of_string(rest.as_bytes(), 0) {
        Some(len) => Some((at + len, unescaped(&rest[1..len - 1]))),
        None if rest.starts_with('"') => Some((text.len(), unescaped(&rest[1..]))),
        None => None,
    }
}

/// Past the quote that closes the string that starts at `start`; `None` when nothing does.
fn end_of_string(bytes: &[u8], start: usize) -> Option<usize> {
    let quote = bytes.get(start)?;
    let mut at = start + 1;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 2,
            byte if byte == quote => return Some(at + 1),
            _ => at += 1,
        }
    }
    None
}

/// Past the word that starts at `at`.
fn end_of_word(bytes: &[u8], at: usize, notation: Notation) -> usize {
    let ends = |byte: &u8| {
        byte.is_ascii_whitespace()
            || b",}]:\"{[".contains(byte)
            || (notation == Notation::GraphQl && b"()=!|&".contains(byte))
    };
    let rest = &bytes[at..];
    let len = rest.iter().position(ends).unwrap_or(rest.len());
    at + len.max(1)
}

fn end_of_line(text: &str, at: usize) -> usize {
    text[at..]
        .find(['\r', '\n'])
        .map_or(text.len(), |len| at + len)
}

/// What a string of a JSON says, without its `\`.
fn unescaped(written: &str) -> Cow<'_, str> {
    if !written.contains('\\') {
        return Cow::Borrowed(written);
    }
    let mut says = String::with_capacity(written.len());
    let mut rest = written.chars();
    while let Some(letter) = rest.next() {
        if letter != '\\' {
            says.push(letter);
            continue;
        }
        match rest.next() {
            Some('n') => says.push('\n'),
            Some('r') => says.push('\r'),
            Some('t') => says.push('\t'),
            Some('b' | 'f') => says.push(' '),
            Some('u') => {
                let code = rest.as_str().get(..4);
                let code = code.and_then(|code| u32::from_str_radix(code, 16).ok());
                if let Some(code) = code {
                    rest.nth(3);
                    says.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                }
            }
            Some(other) => says.push(other),
            None => {}
        }
    }
    Cow::Owned(says)
}

/// In an XML text, inside `depth` others: what its elements, its attributes and its comments say.
/// What has a secret name makes secret all that is in it.
fn in_xml(text: &str, depth: usize, said: &Said) -> Vec<Found> {
    let mut found = Vec::new();
    // The elements that are open, each with the name that makes secret what is in it.
    let mut open: Vec<(&str, Option<Arc<str>>)> = Vec::new();
    let mut times: HashMap<&str, usize> = HashMap::new();
    let mut after = 0;
    for tag in MARKUP.captures_iter(text) {
        let (Some(whole), Some(name), Some(says)) = (tag.get(0), tag.get(2), tag.get(3)) else {
            continue;
        };
        let above = open.last().and_then(|(_, secret)| secret.clone());
        found.extend(said_in(
            text,
            after..whole.start(),
            above.as_deref(),
            depth,
            said,
        ));
        after = whole.end();
        let name = name.as_str();
        if tag.get(1).is_some_and(|sign| !sign.is_empty()) {
            // One that closes nothing leaves what is open as it is.
            while times.get(name).is_some_and(|times| *times > 0) {
                let Some((closed, _)) = open.pop() else {
                    break;
                };
                times.entry(closed).and_modify(|times| *times -= 1);
                if closed == name {
                    break;
                }
            }
            continue;
        }
        let own = name.rsplit(':').next().unwrap_or_default();
        let secret = secret_name(own, said).or(above);
        for attribute in ATTRIBUTES.captures_iter(says.as_str()) {
            let (Some(name), Some(quoted)) = (attribute.get(1), attribute.get(2)) else {
                continue;
            };
            // It says how the names are written.
            if name.as_str().starts_with("xmlns") {
                continue;
            }
            let from = says.start() + quoted.start() + 1;
            let at = from..from + quoted.len() - 2;
            let named = secret_name(name.as_str(), said);
            let secret = named.as_deref().or(secret.as_deref());
            found.extend(said_in(text, at, secret, depth, said));
        }
        if !says.as_str().trim_end().ends_with('/') {
            open.push((name, secret));
            *times.entry(name).or_default() += 1;
        }
    }
    let above = open.last().and_then(|(_, secret)| secret.as_deref());
    found.extend(said_in(text, after..text.len(), above, depth, said));
    found.extend(by_shape(text));
    in_order(found)
}

/// In a text for people, what is between a tag with a secret name and the one that closes it:
/// `Use <password>x</password> here`. One that nothing closes is a gap to fill in: `<token>`.
pub(crate) fn in_tags(text: &str, said: &Said) -> Vec<Found> {
    /// What lays out a text, which a schema can call a password too.
    const LAYOUT: [&str; 22] = [
        "a", "b", "code", "data", "em", "h1", "h2", "h3", "i", "kbd", "li", "p", "pre", "q", "s",
        "samp", "span", "strong", "td", "th", "u", "var",
    ];
    let mut found = Vec::new();
    // Where what is in each one starts: in the last that was opened.
    let mut open: HashMap<&str, usize> = HashMap::new();
    for tag in MARKUP.captures_iter(text) {
        let (Some(whole), Some(name), Some(says)) = (tag.get(0), tag.get(2), tag.get(3)) else {
            continue;
        };
        let name = name.as_str();
        if tag.get(1).is_none_or(|sign| sign.is_empty()) {
            let own = name.rsplit(':').next().unwrap_or_default();
            let is_layout = LAYOUT.contains(&own.to_ascii_lowercase().as_str());
            if !is_layout && !says.as_str().ends_with('/') && is_one(own, said) {
                open.insert(name, whole.end());
            }
        } else if let Some(start) = open.remove(name) {
            found.push(Found {
                name: name_to_tell(name),
                at: start..whole.start(),
                is_around: false,
            });
        }
    }
    found
}

/// What `at` has when it may be secret, without the spaces around it: all that it says, when
/// `secret` makes it so. `text` is inside `depth` others.
fn said_in(
    text: &str,
    at: Range<usize>,
    secret: Option<&str>,
    depth: usize,
    said: &Said,
) -> Option<Found> {
    let start = at.end - text[at.clone()].trim_start().len();
    let written = text[at].trim();
    if written.is_empty() {
        return None;
    }
    let marks = [
        ("<![CDATA[", ""),
        ("]]>", ""),
        ("<!--", ""),
        ("-->", ""),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&apos;", "'"),
        ("&amp;", "&"),
    ];
    let says = marks
        .iter()
        .filter(|(mark, _)| written.contains(mark))
        .fold(Cow::Borrowed(written), |says, (mark, is)| {
            Cow::Owned(says.replace(mark, is))
        });
    let name = match secret {
        Some(name) => (!is_left_to_variables(&says)).then(|| name.to_owned()),
        // Something that is no tag, as `<?xml …?>` or `{{a}} < 3`: it would be read here again,
        // the same.
        None if says.len() == written.len() && start_of(written).starts_with('<') => {
            in_text(written, said)
                .into_iter()
                .next()
                .map(|found| found.name)
        }
        None => secret_inside(&says, depth, said),
    };
    name.map(|name| Found {
        name,
        at: start..start + written.len(),
        is_around: false,
    })
}

/// In a text of which nothing is known: what is after a secret name, and what has the shape of
/// a secret. After `name:` it is the rest of the line, and after `name=` all until the next one:
/// a password can have spaces, commas and quotes.
fn in_text(text: &str, said: &Said) -> Vec<Found> {
    after_names(text, Reading::Text, said)
}

/// The same, of a part of `text`.
fn in_text_at(text: &str, part: Range<usize>, said: &Said) -> impl Iterator<Item = Found> {
    let from = part.start;
    in_text(&text[part], said)
        .into_iter()
        .map(move |one| Found {
            at: from + one.at.start..from + one.at.end,
            ..one
        })
}

/// How what is after a name is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// Of a body, or of anything else that can be long.
    Text,
    /// Of the value of a variable, a header or a field that has a plain name: an address with its
    /// query, or how to connect to a database. `name:` says nothing there, as in
    /// `urn:ietf:params:oauth:token-type:jwt`.
    Value,
}

fn after_names(text: &str, reading: Reading, said: &Said) -> Vec<Found> {
    let is_address = reading == Reading::Value && text.contains("://");
    let mut found = Vec::new();
    let mut at = 0;
    let mut line_end = 0;
    while let Some(pair) = NAMES.captures_at(text, at) {
        let (Some(whole), Some(name), Some(sign)) = (pair.get(0), pair.get(1), pair.get(2)) else {
            break;
        };
        let before = &text[at..name.start()];
        let is_first = at == 0;
        at = whole.end();
        if reading == Reading::Value && sign.as_str() == ":" {
            continue;
        }
        let name = form_urlencoded::parse(name.as_str().as_bytes()).next();
        let name = name.map(|(name, _)| name).unwrap_or_default();
        if !is_one(&name, said) {
            continue;
        }
        // A line can be long, and have many.
        if line_end < at {
            line_end = end_of_line(text, at);
        }
        let line = &text[at..line_end];
        let value = match (sign.as_str(), reading) {
            ("=", Reading::Text) => &line[..end_of_pair(line, &NEXT_NAME)],
            ("=", Reading::Value) => match before.ends_with(['?', '&', '#']) {
                true if is_address => &line[..line.find(['&', '#']).unwrap_or(line.len())],
                true => &line[..end_of_pair(line, &NEXT_NAME)],
                false => &line[..end_in_value(line, before, is_first)],
            },
            _ => line,
        };
        let value = value.trim_end();
        let quoted = ['"', '\'']
            .into_iter()
            .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote));
        let start = at + usize::from(quoted.is_some());
        let inside = quoted.unwrap_or(value);
        at = start + inside.len();
        let is_written = if said.contains(&name) {
            !is_left_to_variables(inside)
        } else {
            may_be_secret(&name, inside)
        };
        if is_written && !is_left_to_variables_in_marks(inside) {
            found.push(Found {
                name: name.into_owned(),
                at: start..at,
                is_around: false,
            });
        }
    }
    found.extend(by_shape(text));
    in_order(found)
}

/// Where the value that starts `line` ends: at what `next` finds after its quotes.
fn end_of_pair(line: &str, next: &Regex) -> usize {
    let mut quoted = 0;
    // `"a"";b"` is one: a quote is written twice inside its own.
    while line[quoted..].starts_with(['"', '\'']) {
        match end_of_string(&line.as_bytes()[quoted..], 0) {
            Some(len) => quoted += len,
            None => break,
        }
    }
    let next = next.find_at(line, quoted);
    next.map_or(line.len(), |next| next.start())
}

/// The same in a value, by what is `before` the name since the last one, or since the start when
/// it `is_first`. A `;` ends it only in a list of them: in a query, it is of the password.
fn end_in_value(line: &str, before: &str, is_first: bool) -> usize {
    let since = before.rsplit_once(';').map(|(_, since)| since);
    // `Access Key=` has two words.
    let is_name = |text: &str| text.chars().all(|c| c.is_alphanumeric() || c == ' ');
    if !since.or(is_first.then_some(before)).is_some_and(is_name) {
        return end_of_pair(line, &NEXT_NAME);
    }
    // ODBC has its own quotes: `Pwd={a;b=c}`. Without the last one, all is of it.
    let has_braces = line.starts_with('{') && variable_at(line, 0).is_none();
    let braces = if has_braces {
        line.find('}').map_or(line.len(), |at| at + 1)
    } else {
        0
    };
    braces + end_of_pair(&line[braces..], &NEXT_IN_LIST)
}

/// In the value of a parameter of an address, as it is `written` and as it `says` once decoded: an
/// address too, with who sends it or with a secret of its own. One that is encoded goes whole, and
/// so does what is inside too many others.
fn in_parameter(written: &str, says: &str, said: &Said, depth: usize) -> Option<Found> {
    if let Some(user) = who_sends_with_password(written, Kind::Any) {
        return Some(user);
    }
    if written == says || !written.contains('%') {
        return None;
    }
    let name = if depth >= DEEPEST {
        String::new()
    } else {
        let found = in_plain_value(says, said, depth + 1).into_iter().next();
        found
            .or_else(|| who_sends_with_password(says, Kind::Any))?
            .name
    };
    Some(Found {
        name,
        at: 0..written.len(),
        is_around: true,
    })
}

/// In `value`, which has a plain name: a secret with its own name, and one in a JSON that is a
/// parameter of an address. It is inside `depth` others.
fn in_plain_value(value: &str, said: &Said, depth: usize) -> Vec<Found> {
    let mut found = after_names(value, Reading::Value, said);
    let query = value.find('?').map_or(value.len(), |at| at + 1);
    let mut from = query;
    for piece in value[query..].split_inclusive(['&', '#']) {
        let part = piece.trim_end_matches(['&', '#']);
        if let Some(equals) = part.find('=')
            && let Some((name, says)) = form_urlencoded::parse(part.as_bytes()).next()
        {
            let start = from + equals + 1;
            if is_document(&says) && !places_in_text_with(&says, said).is_empty() {
                found.push(Found {
                    name: name.into_owned(),
                    at: start..from + part.len(),
                    is_around: false,
                });
            } else {
                let inside = in_parameter(&part[equals + 1..], &says, said, depth).into_iter();
                found.extend(inside.map(|one| Found {
                    at: start + one.at.start..start + one.at.end,
                    ..one
                }));
            }
        }
        from += piece.len();
    }
    in_order(found)
}

/// Whether `word` is before a credential, and is none.
pub(crate) fn is_scheme(word: &str) -> bool {
    SCHEMES.contains(&word.to_lowercase().as_str())
}

/// Each place once: what is inside another one, or goes on from it, is with it.
pub(crate) fn in_order(mut found: Vec<Found>) -> Vec<Found> {
    found.sort_by_key(|one| (one.at.start, std::cmp::Reverse(one.at.end)));
    let mut apart: Vec<Found> = Vec::new();
    for one in found {
        match apart.last_mut() {
            Some(last) if one.at.start < last.at.end => {
                // More than one says it, or it goes on: it is taken as a whole.
                last.is_around &= one.is_around && one.at.end <= last.at.end;
                last.at.end = last.at.end.max(one.at.end);
            }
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

/// All that `text` could give a name to: the elements and the attributes of an XML, and what is
/// before a `:` or a `=` in any other.
pub(crate) fn names_in(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for tag in MARKUP.captures_iter(text) {
        let own = tag.get(2).map(|name| name.as_str());
        found.extend(
            own.and_then(|name| name.rsplit(':').next())
                .map(str::to_owned),
        );
    }
    for pair in NAMES.captures_iter(text) {
        let Some(name) = pair.get(1) else { continue };
        let read = form_urlencoded::parse(name.as_str().as_bytes()).next();
        found.extend(read.map(|(name, _)| name.into_owned()));
    }
    found
}

/// What may be secret in `text`, whatever it is. A place that is a string has its quotes.
pub(crate) fn places_in_text(text: &str) -> Vec<Found> {
    places_in_text_with(text, &NONE)
}

/// The same, with the names that are `said` too.
pub(crate) fn places_in_text_with(text: &str, said: &Said) -> Vec<Found> {
    found_at(text, 0, said).0
}

/// What there is to look for elsewhere of the places `found` in `text`: of one that only has a
/// secret inside, as `"https://ana:x@a.test"`, what is secret in it. The server is in any answer.
pub(crate) fn secrets_of(text: &str, found: &[Found]) -> Vec<String> {
    let mut secrets = Vec::new();
    for one in found {
        add_secrets(&text[one.at.clone()], one.is_around, 0, &mut secrets);
    }
    secrets
}

fn add_secrets(place: &str, is_around: bool, depth: usize, secrets: &mut Vec<String>) {
    let says = if !is_around || depth >= DEEPEST {
        Cow::Borrowed("")
    } else if is_one_string(place) {
        let place = place.trim();
        unescaped(&place[1..place.len() - 1])
    } else {
        // It is the value of a parameter.
        let parameter = format!("x={place}");
        let decoded = form_urlencoded::parse(parameter.as_bytes()).next();
        Cow::Owned(decoded.map_or_else(String::new, |(_, says)| says.into_owned()))
    };
    let mut inside = places_in_body(&says);
    if !is_document(&says) {
        inside.extend(in_plain_value(&says, &NONE, 0));
        inside = in_order(inside);
    }
    if inside.is_empty() {
        secrets.push(place.to_owned());
    }
    for one in inside {
        add_secrets(&says[one.at], one.is_around, depth + 1, secrets);
    }
}

/// The same in `text`, a whole body: it can be an address, and nothing else.
pub(crate) fn places_in_body(text: &str) -> Vec<Found> {
    places_in_body_with(text, &NONE)
}

/// The same, with the names that are `said` too.
pub(crate) fn places_in_body_with(text: &str, said: &Said) -> Vec<Found> {
    let mut found = places_in_text_with(text, said);
    if !is_document(text) {
        found.extend(who_sends_with_password(text, Kind::Any));
    }
    in_order(found)
}

/// The same, of what is written where a GraphQL document goes.
pub(crate) fn places_in_query_with(text: &str, said: &Said) -> Vec<Found> {
    let mut found = found_in_query(text, said).0;
    if !is_document(text) {
        found.extend(who_sends_with_password(text, Kind::Any));
    }
    in_order(found)
}

/// What may be secret in `value`, which is called `name`: each place without what is before a
/// credential and is none (`Bearer `), and with its quotes when it is a string of a JSON.
pub(crate) fn places_in_value(name: &str, value: &str) -> Vec<Found> {
    places_in_value_with(name, value, &NONE)
}

/// The same, with the names that are `said` in the texts that it has.
pub(crate) fn places_in_value_with(name: &str, value: &str, said: &Said) -> Vec<Found> {
    places_of_kind(name, value, Kind::Any, said)
}

/// The same, of what the variable `name` of an environment is worth.
pub(crate) fn places_in_variable(name: &str, value: &str) -> Vec<Found> {
    places_in_variable_with(name, value, &NONE)
}

/// The same, with the names that are `said` in the texts that it has.
pub(crate) fn places_in_variable_with(name: &str, value: &str, said: &Said) -> Vec<Found> {
    places_of_kind(name, value, Kind::Variable, said)
}

fn places_of_kind(name: &str, value: &str, kind: Kind, said: &Said) -> Vec<Found> {
    if !may_be_secret(name, value) {
        if is_document(value) {
            return places_in_text_with(value, said);
        }
        let user = who_sends_with_password(value, kind);
        return in_order(
            in_plain_value(value, said, 0)
                .into_iter()
                .chain(user)
                .collect(),
        );
    }
    if name.eq_ignore_ascii_case("cookie") {
        let mut found = Vec::new();
        let mut from = 0;
        for pair in value.split_inclusive(';') {
            let written = pair.strip_suffix(';').unwrap_or(pair);
            let start = written.find('=').map_or(0, |at| at + 1);
            if !is_left_to_variables(&written[start..]) {
                found.push(Found {
                    name: written[..start.saturating_sub(1)].trim().to_owned(),
                    at: from + start..from + written.len(),
                    is_around: false,
                });
            }
            from += pair.len();
        }
        return found;
    }
    let start = value.len() - value.trim_start().len();
    let scheme = value[start..].split_once(' ').map(|(scheme, _)| scheme);
    let scheme = scheme.filter(|scheme| is_scheme(scheme));
    vec![Found {
        name: name.to_owned(),
        at: start + scheme.map_or(0, |scheme| scheme.len() + 1)..value.len(),
        is_around: false,
    }]
}

/// Whether `value`, called `name`, is a secret or has one inside: `https://a/?token=x` has it
/// under any name.
pub(crate) fn may_have_secret(name: &str, value: &str) -> bool {
    !places_in_value(name, value).is_empty()
}

/// The names of the headers and parameters of `rows` that have a credential written in them, and
/// not left to a variable. In a file, whoever reads the file has it (ADR-002).
pub fn literal_credentials<'a>(rows: impl IntoIterator<Item = &'a Row>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for Row { name, value, .. } in rows {
        let value = value.as_deref().unwrap_or_default();
        if may_have_secret(name, value) && !names.contains(name) {
            names.push(name.clone());
        }
    }
    names
}

/// What a secret that has no name is told by.
fn start_of_secret(secret: &str) -> String {
    let secret = secret.trim_start_matches(['"', '\'']);
    let start: String = secret.chars().take(4).collect();
    format!("{start}…")
}

/// Takes out of a request what may be secret.
pub(crate) struct Hiding {
    /// What goes in its place. With nothing, a value that has a secret goes whole.
    instead: &'static str,
    /// What was taken out, by its name, once each. A secret that has none, by how it starts.
    pub hidden: Vec<String>,
    /// The names that are there: a text can have thousands.
    named: HashSet<String>,
    /// The same, as it was written: what came back may have it too.
    taken: Vec<String>,
}

impl Hiding {
    pub fn new(instead: &'static str) -> Self {
        let hidden = Vec::new();
        let taken = Vec::new();
        Self {
            instead,
            hidden,
            named: HashSet::new(),
            taken,
        }
    }

    /// What was taken out of what it was given, as it was written there.
    pub fn taken(&self) -> &[String] {
        &self.taken
    }

    fn told(&mut self, name: &str) {
        let name = name_to_tell(name);
        if self.named.insert(name.clone()) {
            self.hidden.push(name);
        }
    }

    fn told_all(&mut self, text: &str, found: &[Found]) {
        self.taken.extend(secrets_of(text, found));
        for Found { name, at, .. } in found {
            if name.is_empty() {
                self.told(&start_of_secret(&text[at.clone()]));
            } else {
                self.told(name);
            }
        }
    }

    /// The value of what is called `name`: a header, a parameter or a field.
    pub fn value(&mut self, name: &str, value: &str) -> String {
        self.value_of_kind(name, value, Kind::Any)
    }

    /// What the variable `name` of an environment is worth.
    pub fn variable(&mut self, name: &str, value: &str) -> String {
        self.value_of_kind(name, value, Kind::Variable)
    }

    fn value_of_kind(&mut self, name: &str, value: &str, kind: Kind) -> String {
        if !may_be_secret(name, value) {
            // A field can be a whole JSON.
            let is_document = is_document(value);
            let now = if is_document {
                self.text(value)
            } else {
                value.to_owned()
            };
            // Where somebody comes from: `Referer: https://a/?token=…`.
            let is_address = value.contains("://") && !start_of(value).starts_with(['{', '[']);
            let now = if now == value && (is_address || user_read_in(value, kind).is_some()) {
                self.address_in(value, kind)
            } else {
                now
            };
            return if is_document { now } else { self.plain(now) };
        }
        self.told(name);
        self.taken.push(value.to_owned());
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

    /// `value`, which has a plain name, without the secrets that it still has inside.
    fn plain(&mut self, value: String) -> String {
        let mut found = in_plain_value(&value, &NONE, 0);
        found.retain(|one| value[one.at.clone()] != *self.instead);
        self.told_all(&value, &found);
        replaced(&value, &found, self.instead)
    }

    /// The value of an API key called `name`: a secret, whatever its name says.
    pub fn key(&mut self, name: &str, value: &str) -> String {
        if is_left_to_variables(value) {
            return value.to_owned();
        }
        self.told(name);
        self.taken.push(value.to_owned());
        self.instead.to_owned()
    }

    /// Who sends a request.
    pub fn auth(&mut self, auth: &mut Auth) {
        match auth {
            Auth::None => {}
            Auth::Basic { username, password } => {
                *username = if password.is_empty() {
                    // Some services have their key as the user.
                    self.key("username", username)
                } else {
                    self.name(username, username)
                };
                *password = self.value("password", password);
            }
            Auth::Bearer { token } => *token = self.value("token", token),
            Auth::ApiKey { name, value, .. } => {
                *value = self.key(name, value);
                *name = self.name(name, name);
            }
            Auth::Aws {
                access_key,
                secret_key,
                session_token,
                region: _,
                service: _,
            } => {
                *access_key = self.key("access_key", access_key);
                *secret_key = self.key("secret_key", secret_key);
                if let Some(token) = session_token {
                    *token = self.key("session_token", token);
                }
            }
        }
    }

    /// Who sends, of an address: all that is before the `@` of its server, spaces too.
    pub fn user(&mut self, user: &str) -> String {
        if is_left_to_variables(&user.replace(':', "")) {
            return user.to_owned();
        }
        self.told(USER);
        self.taken.push(user.to_owned());
        self.instead.to_owned()
    }

    /// An address, with its query as it is written.
    pub fn address(&mut self, address: &str) -> String {
        self.address_in(address, Kind::Address)
    }

    /// `text`, which is an address if it reads as one of that `kind`.
    pub fn address_in(&mut self, text: &str, kind: Kind) -> String {
        let is_missed = |user: &Found| {
            let mut found = in_address(text).into_iter();
            !found.any(|one| one.at.start <= user.at.start && user.at.end <= one.at.end)
        };
        // `sqlserver://a.test\db;pass=p@b` has a password, and `url` takes its end for a server.
        let goes_on = |user: &Found| {
            text[user.at.clone()].contains(';')
                && places_in_text(text)
                    .iter()
                    .any(|one| one.at.start < user.at.end && one.at.end > user.at.end + 1)
        };
        match who_sends(text, kind).filter(|user| is_missed(user) || goes_on(user)) {
            Some(user) => {
                let now = self.without(text, user);
                self.address_as_written(&now)
            }
            None => self.address_as_written(text),
        }
    }

    /// `text` without `user`. `https://a.test password: x@b.test/y` is a password too, that goes
    /// on after its `@`: it is taken out here, as nothing would say so after.
    fn without(&mut self, text: &str, user: Found) -> String {
        let mut found = places_in_text(text);
        found.push(user);
        let found = in_order(found);
        self.told_all(text, &found);
        replaced(text, &found, self.instead)
    }

    /// The same, of one whose user is looked for only after its `//` and with no spaces: `url`
    /// was asked already, or it is a text for people.
    pub fn address_as_written(&mut self, address: &str) -> String {
        self.address_with(address, in_address)
    }

    /// The same, when `worth` gives a text with what its variables are worth: in
    /// `https://a.test{{path}}ana@b.test`, what is before the `@` can be a server and its path. It
    /// is one only at the start: an address that is inside another one has its own user.
    pub fn address_worth(&mut self, address: &str, worth: impl Fn(&str) -> String) -> String {
        self.address_with(address, |path| {
            let is_a_server = |one: &Found| {
                let before = worth(&path[..one.at.start]);
                let scheme = before.trim_end_matches(['/', '\\']);
                let is_start = match scheme.strip_suffix(':') {
                    Some(name) => !name.contains([':', '/', '\\']),
                    None => scheme.is_empty(),
                };
                is_start && worth(&path[one.at.clone()]).contains(['/', '\\', '?', '#'])
            };
            let all = in_address(path).into_iter();
            all.filter(|one| one.name != USER || !is_a_server(one))
                .collect()
        })
    }

    fn address_with(&mut self, address: &str, places: impl Fn(&str) -> Vec<Found>) -> String {
        let (whole, after) = address.split_at(address.find('#').unwrap_or(address.len()));
        let (path, query) = whole.split_at(whole.find('?').unwrap_or(whole.len()));
        let found = places(path);
        self.told_all(path, &found);
        let mut now = replaced(path, &found, self.instead);
        for (at, piece) in parameters(query).into_iter().enumerate() {
            let (part, sign) = match piece.strip_suffix('&') {
                Some(part) => (part, "&"),
                None => (piece, ""),
            };
            let decoded = form_urlencoded::parse(part.as_bytes()).next();
            let equals = part.find('=').filter(|_| at > 0);
            match (equals, decoded) {
                (Some(equals), Some((name, value))) if may_be_secret(&name, &value) => {
                    self.told(&name);
                    self.taken.push(value.clone().into_owned());
                    now.push_str(&self.name(&name, &part[..equals]));
                    now.push('=');
                    now.push_str(self.instead);
                }
                (Some(equals), Some((name, value)))
                    if is_document(&value) && self.is_told_inside(&value) =>
                {
                    now.push_str(&self.name(&name, &part[..equals]));
                    now.push('=');
                    now.push_str(self.instead);
                }
                (equals, Some((name, _))) if SHAPES.is_match(&name) => {
                    now.push_str(&self.name(&name, &name));
                    now.push_str(equals.map_or("", |equals| &part[equals..]));
                }
                (equals, decoded) => {
                    let mut found: Vec<Found> = by_shape(part).collect();
                    if let (Some(equals), Some((_, value))) = (equals, decoded) {
                        let start = equals + 1;
                        let inside = in_parameter(&part[start..], &value, &NONE, 0).into_iter();
                        found.extend(inside.map(|one| Found {
                            at: start + one.at.start..start + one.at.end,
                            ..one
                        }));
                    }
                    let found = in_order(found);
                    self.told_all(part, &found);
                    now.push_str(&replaced(part, &found, self.instead));
                }
            }
            now.push_str(sign);
        }
        now + &self.text(after)
    }

    /// The name `name`, as it is `written`: a token is pasted there by mistake, and sent.
    pub fn name(&mut self, name: &str, written: &str) -> String {
        if !SHAPES.is_match(name) {
            return written.to_owned();
        }
        self.told(name);
        self.taken.push(name.to_owned());
        self.instead.to_owned()
    }

    /// Whether `text` has something secret, which is told.
    fn is_told_inside(&mut self, text: &str) -> bool {
        let (found, _) = found_in(text);
        self.told_all(text, &found);
        !found.is_empty()
    }

    pub fn rows(&mut self, rows: &mut [Row]) {
        for Row { name, value, .. } in rows {
            if let Some(value) = value {
                *value = self.value(name, value);
            }
            *name = self.name(name, name);
        }
    }

    pub fn text(&mut self, text: &str) -> String {
        self.text_with(text, &NONE)
    }

    /// The same, with the names that are `said` too.
    fn text_with(&mut self, text: &str, said: &Said) -> String {
        self.without_all(text, found_at(text, 0, said))
    }

    /// `text` without what was found in it.
    fn without_all(&mut self, text: &str, (found, with_quotes): (Vec<Found>, bool)) -> String {
        self.told_all(text, &found);
        let is_quoted = |found: &Found| text[found.at.clone()].starts_with(['"', '\'']);
        if with_quotes && found.iter().any(is_quoted) {
            return replaced(text, &found, &format!("\"{}\"", self.instead));
        }
        replaced(text, &found, self.instead)
    }

    /// `text`, a whole body.
    pub fn whole_body(&mut self, text: &str) -> String {
        match who_sends_with_password(text, Kind::Any).filter(|_| !is_document(text)) {
            Some(user) => self.without(text, user),
            None => self.text(text),
        }
    }

    /// A file that it names stays: what is in it is not in the request.
    pub fn body(&mut self, body: &mut Body) {
        match body {
            Body::Json(content) | Body::Xml(content) | Body::Text(content) => match content {
                Content::Text { text, .. } => *text = self.whole_body(text),
                Content::File { .. } => {}
            },
            Body::Form { fields } => self.rows(fields),
            Body::Multipart { parts } => {
                for part in parts {
                    if let Some(value) = &mut part.value {
                        let by_name = self.value(&part.name, value);
                        *value = if by_name == *value {
                            self.text(value)
                        } else {
                            by_name
                        };
                    }
                    part.name = self.name(&part.name, &part.name);
                }
            }
            Body::File { .. } => {}
            Body::Graphql(GraphQl {
                document,
                query_variables,
                operation: _,
                variables: _,
            }) => {
                let mut said = Said::default();
                if let GraphQlDocument::Query { query } = document {
                    said.add_of_graphql(query);
                    *query = self.without_all(query, found_in_query(query, &said));
                }
                if let Some(text) = query_variables {
                    *text = self.text_with(text, &said);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::graphql::LOGIN;
    use crate::random_texts::random_texts;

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
            // With no name.
            ("Cookie", "hunter2"),
            ("cookie", "session={{session}}; hunter2"),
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

    fn in_json(text: &str) -> Vec<Found> {
        in_brackets(text, Notation::Json, 0, &NONE, &mut Vec::new())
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
            ("{'password': ñ}", "{'password': ~}"),
            (
                "{'password': 'a, b', 'c': 'd'}",
                "{'password': ~, 'c': 'd'}",
            ),
            (r#"{password: "a", b: "c"}"#, r#"{password: ~, b: "c"}"#),
            ("{password: a b, c: d}", "{password: ~ ~, c: d}"),
            ("{password: a:b, c: d}", "{password: ~:~, c: d}"),
            (r#"{"pass\u0077ord": "a"}"#, r#"{"pass\u0077ord": ~}"#),
            (
                r#"{"pin": {{pin}}, "n": {{n}}}"#,
                r#"{"pin": {{pin}}, "n": {{n}}}"#,
            ),
            (r#"{"pin": {{n}}7}"#, r#"{"pin": {{n}}~}"#),
            ("]}{{", "]}{{"),
            ("", ""),
        ] {
            assert_eq!(hidden(text, &in_json(text)), expected, "{text}");
        }
        for text in [
            format!(r#"{{"note": "{JWT}"}}"#),
            format!(r#"{{"note": "it is {JWT}"}}"#),
        ] {
            assert_eq!(hidden(&text, &in_json(&text)), r#"{"note": ~}"#);
        }
        let text = format!(r#"{{"{JWT}": 1}}"#);
        assert_eq!(hidden(&text, &in_json(&text)), "{~: 1}");
    }

    #[test]
    fn json_hides_a_string_that_has_a_secret_in_it() {
        for (text, expected) in [
            (
                r#"{"payload": "{\"password\":\"hunter2\"}", "a": 1}"#,
                r#"{"payload": ~, "a": 1}"#,
            ),
            // Twice, as what a service puts in a queue is.
            (
                r#"["{\"a\":\"{\\\"password\\\":\\\"hunter2\\\"}\"}"]"#,
                "[~]",
            ),
            (r#"{"xml": "<a><token>x</token></a>"}"#, r#"{"xml": ~}"#),
            (r#"{"log": "a\nAuthorization: Bearer x"}"#, r#"{"log": ~}"#),
            (r#"{"to": "https://a/?a=1&token=x"}"#, r#"{"to": ~}"#),
            (r#"{"db": "postgres://ana:x@a/b"}"#, r#"{"db": ~}"#),
            (
                r#"{"to": "https://a/?token={{t}}", "b": "{\"token\":\"{{t}}\"}"}"#,
                r#"{"to": "https://a/?token={{t}}", "b": "{\"token\":\"{{t}}\"}"}"#,
            ),
            (
                r#"{"note": "at 10:30, a=b"}"#,
                r#"{"note": "at 10:30, a=b"}"#,
            ),
        ] {
            assert_eq!(hidden(text, &in_json(text)), expected, "{text}");
        }
    }

    #[test]
    fn graphql_hides_what_is_written_and_not_its_variables() {
        for (text, expected) in [
            (
                r#"mutation { login(user: "ana", password: "hunter2") { id } }"#,
                r#"mutation { login(user: "ana", password: ~) { id } }"#,
            ),
            (
                r#"{ login(password: "hunter2" user: "ana") { token } }"#,
                r#"{ login(password: ~ user: "ana") { token } }"#,
            ),
            (
                r#"mutation L { login(input: {password: "x", a: 1}, pin: 12) }"#,
                "mutation L { login(input: {password: ~, a: 1}, pin: ~) }",
            ),
            (
                r#"query ($password: String = "x", $a: Int = 1) { b(a: $a) }"#,
                "query ($password: String = ~, $a: Int = 1) { b(a: $a) }",
            ),
            (
                "mutation { a(password: \"\"\"x \"y\" z\"\"\") } # token: x",
                "mutation { a(password: ~) } # token: ~",
            ),
            (
                r#"mutation { a(b: "{\"token\":\"x\"}") }"#,
                "mutation { a(b: ~) }",
            ),
            (
                "mutation { a(password: hunter2) }",
                "mutation { a(password: ~) }",
            ),
            // With no commas, a name starts what goes next.
            (
                "{ a(\n  password: $p\n  email: \"b\"\n  token: \"x\"\n  n: 1\n) }",
                "{ a(\n  password: $p\n  email: \"b\"\n  token: ~\n  n: 1\n) }",
            ),
            (
                "query (\n  $token: String! = \"x\"\n  $n: Int = 1\n  $key: ID\n  $pin: Int = 2\n) { a }",
                "query (\n  $token: String! = ~\n  $n: Int = 1\n  $key: ID\n  $pin: Int = ~\n) { a }",
            ),
            ("{ a(password: $b:hunter2) }", "{ a(password: $b:~) }"),
        ] {
            let (found, _) = found_in(text);
            assert_eq!(hidden(text, &found), expected, "{text}");
        }
        for text in [
            "mutation L($password: String!, $keys: [String!]!) {\n  login(password: $password, keys: $keys) { token: accessToken session { id } }\n}",
            "{ login(password: $password) { token } }",
            "query { a(token: \"{{token}}\") { key } }",
            "fragment A on Session { token key: id }",
            LOGIN,
            "query A($token: ID!) { a(\n  token: $token\n  first: 10\n  by: NAME\n) { id } }",
            "mutation A($p: ID!) { a(input: {\n  password: $p\n  email: \"b\"\n  on: true\n}) { id } }",
            "query A(\n  $token: String!\n  $first: Int = 10\n  $keys: [ID!]!\n  $by: By = NAME\n) { a }",
        ] {
            assert_eq!(found_in(text).0, [], "{text}");
            let text = format!(
                r#"{{"query": "{}"}}"#,
                text.replace('"', "\\\"").replace('\n', "\\n")
            );
            assert_eq!(found_in(&text).0, [], "{text}");
        }
        let query =
            r#"{"query":"mutation { login(user: \"ana\", password: \"hunter2\") { id } }"}"#;
        assert_eq!(hidden(query, &in_json(query)), r#"{"query":~}"#);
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
            ("<password> hunter2", "<password> ~"),
            (
                "<credentials>\n<user>ana</user><value>hunter2</value></credentials><a>b</a>",
                "<credentials>\n<user>~</user><value>~</value></credentials><a>b</a>",
            ),
            (
                "<secret>a<br>b</x>c<i/>d</secret>e",
                "<secret>~<br>~</x>~<i/>~</secret>e",
            ),
            (
                r#"<Password xmlns="urn:a" Type="b>c">x</Password>"#,
                r#"<Password xmlns="urn:a" Type="~">~</Password>"#,
            ),
            ("<token>{{t}}</token>", "<token>{{t}}</token>"),
            (
                "<a>{\"password\": \"x\"}</a><b><![CDATA[<c><pin>1</pin></c>]]></b>",
                "<a>~</a><b>~</b>",
            ),
            ("<a>&lt;password&gt;x&lt;/password&gt;</a>", "<a>~</a>"),
            (
                "<?xml version=\"1.0\"?><!-- password: x --><a>b</a>",
                "~<a>b</a>",
            ),
        ] {
            assert_eq!(hidden(text, &in_xml(text, 0, &NONE)), expected, "{text}");
        }
    }

    #[test]
    fn a_plain_text_hides_pairs_and_shapes() {
        for (text, expected) in [
            ("user=ana&password=x&b=1", "user=ana&password=~&b=1"),
            ("token: abc\nname: b", "token: ~\nname: b"),
            ("secret = \"a b\"", "secret = \"~\""),
            ("secret=\"a&b=c\"&d=e", "secret=\"~\"&d=e"),
            (
                "Authorization: Bearer x\r\nb: c",
                "Authorization: ~\r\nb: c",
            ),
            ("Cookie: a=x; b=y, z\nc: d", "Cookie: ~\nc: d"),
            ("Cookie: a={{b}}; c=", "Cookie: a={{b}}; c="),
            ("password: correct horse; battery, x", "password: ~"),
            (
                "user=ana&password=hun,ter2 'x;y&b=1",
                "user=ana&password=~&b=1",
            ),
            ("password=a&b&c=1", "password=~&c=1"),
            ("user%5Bpassword%5D=x&b=1", "user%5Bpassword%5D=~&b=1"),
            (
                r#"{{a}} said \"token\": \"x\""#,
                r#"{{a}} said \"token\": ~"#,
            ),
            (
                "in https://a/?b=1: password: x",
                "in https://a/?b=1: password: ~",
            ),
            ("ftp://ana:x@a/b", "ftp://~@a/b"),
            ("password={{p}}", "password={{p}}"),
            ("nothing here", "nothing here"),
        ] {
            assert_eq!(hidden(text, &in_text(text, &NONE)), expected, "{text}");
        }
        let text = format!("it is {JWT}, really");
        assert_eq!(hidden(&text, &in_text(&text, &NONE)), "it is ~, really");
        let text = format!("token={JWT}");
        assert_eq!(hidden(&text, &in_text(&text, &NONE)), "token=~", "once");
    }

    #[test]
    fn a_text_that_starts_as_a_json_and_is_none_is_read_as_a_text_too() {
        for (text, expected) in [
            (
                "[default]\naws_secret_access_key = hunter2\nregion = eu",
                "[default]\naws_secret_access_key = ~\nregion = eu",
            ),
            (
                "[INFO] GET https://b.test/?token=hunter2 200",
                "[INFO] GET https://b.test/?token=~",
            ),
            ("{user=ana, password=hunter2}", "{user=ana, password=~"),
            ("[a] ftp://ana:x@a/b", "[a] ftp://~@a/b"),
            ("[a] password: b, c; d", "[a] password: ~"),
            (
                "[2026-12-23 10:00] Cookie: a=x; b=y, z\nc: d",
                "[2026-12-23 10:00] Cookie: ~\nc: d",
            ),
            ("{\"a\": 1} token=x", "{\"a\": 1} token=~"),
            ("{{a}} [b] token=x", "{{a}} [b] token=~"),
            (
                "[a] token={{t}}\npin = {{pin}}",
                "[a] token={{t}}\npin = {{pin}}",
            ),
            // With a comma too many.
            (
                "{\n\"token\": \"Bearer {{t}}\",\n\"pin\": {{pin}},\n\"password\": \"x\"\n,}",
                "{\n\"token\": \"Bearer {{t}}\",\n\"pin\": {{pin}},\n\"password\": ~\n,}",
            ),
        ] {
            assert_eq!(hidden(text, &found_in(text).0), expected, "{text}");
        }
        // In a string of a JSON, it is hidden whole.
        let text = r#"{"log": "[INFO] token=x", "a": 1}"#;
        assert_eq!(hidden(text, &found_in(text).0), r#"{"log": ~, "a": 1}"#);
    }

    #[test]
    fn a_json_is_read_only_as_one() {
        for (text, expected) in [
            (
                r#"{"password": "x", "n": {{n}}, "b": "c"}"#,
                r#"{"password": ~, "n": {{n}}, "b": "c"}"#,
            ),
            (
                r#"{"password": "x", "to": "https://a/?token={{t}}", "b": "#,
                r#"{"password": ~, "to": "https://a/?token={{t}}", "b": "#,
            ),
            (
                "{\"token\": \"{{t}}\", \"a\": 1}\n{\"token\": \"x\", \"a\": 2}",
                "{\"token\": \"{{t}}\", \"a\": 1}\n{\"token\": ~, \"a\": 2}",
            ),
        ] {
            assert_eq!(hidden(text, &found_in(text).0), expected, "{text}");
        }
        for text in ["{", "[{{a}}", "{\"a", "[1, {{a}}] {}", "{\"a\": \"{{\"}"] {
            assert!(is_json(text), "{text}");
        }
        for text in ["[a]", "{a: 1}", "{\"a\": 1,}", "[1] a", "{{{a}}: 1}", "{{"] {
            assert!(!is_json(text), "{text}");
        }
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

    /// `url`, which an address is read with, finds a user in all of these.
    #[test]
    fn who_sends_an_address_is_hidden_however_it_is_written() {
        for (address, expected) in [
            ("https://ana:my pass@a.test/x", "https://~@a.test/x"),
            ("https:ana:hunter2@a.test/x", "https:~@a.test/x"),
            ("https:\\\\ana:my pass@a.test/x", "https:\\\\~@a.test/x"),
            ("https:///ana:hunter2@a.test", "https:///~@a.test"),
            ("https://a\tna:hunter2@a.test", "https://~@a.test"),
            ("https://a.test login@evil.test/x", "https://~@evil.test/x"),
            ("postgres://ana:my pass@a.test/db", "postgres://~@a.test/db"),
            (
                "{{scheme}}://ana:my pass@{{host}}/x?a=1",
                "{{scheme}}://~@{{host}}/x?a=1",
            ),
            ("{{base}}ana:my pass@a.test/x", "~@a.test/x"),
            (
                "https://{{user}}:my pass@a.test:{{port}}",
                "https://~@a.test:{{port}}",
            ),
            // Half written, as it is in a tab while somebody writes it.
            ("https://ana:my pass@", "https://~@"),
            ("https://ana:my pass@a.test:x/y", "https://~@a.test:x/y"),
            // A password that goes on after its `@` is hidden whole, as it was.
            ("https://a.test password: x@b.test/y", "https://~"),
            ("https://ana:my token=x y@a.test/x", "https://~"),
        ] {
            let mut hiding = Hiding::new("~");
            assert_eq!(hiding.address(address), expected, "{address}");
            assert_eq!(hiding.hidden, [USER], "{address}");
        }
        for address in [
            "https://{{user}} {{password}}@a.test/x",
            "https:{{user}}:{{password}}@a.test/x",
            "https://a.test/x y@z",
            "https://a.test/?to=a b@c.test",
            "https://a.test:80/ana:x@b",
            "{{base}}/x y@z",
            "/ana:my pass@x",
            "a b@c",
        ] {
            let mut hiding = Hiding::new("~");
            assert_eq!(hiding.address(address), address);
        }
    }

    /// A header or a variable can have an address, and only when it says so.
    #[test]
    fn who_sends_a_value_that_is_an_address_is_hidden() {
        for (value, expected) in [
            ("https://ana:my pass@a.test/x", "https://~@a.test/x"),
            ("https:ana:hunter2@a.test/x", "https:~@a.test/x"),
            ("https://ana:my pass@", "https://~@"),
            (
                "https://ana:my pass@${env:HOST}/x",
                "https://~@${env:HOST}/x",
            ),
            (
                "${env:SCHEME}://ana:my pass@a.test/x",
                "${env:SCHEME}://~@a.test/x",
            ),
            ("{{name}}, ana@b.test", "{{name}}, ana@b.test"),
            ("at 10:30, ana@b.test", "at 10:30, ana@b.test"),
            ("mailto:ana@b.test", "mailto:ana@b.test"),
            ("https://ana maria:pin@a.test/x", "https://~@a.test/x"),
            ("https://ana:1234 pin@a.test/x", "https://~@a.test/x"),
            // Whoever sends takes out this space, and `url` does not.
            (
                "\u{a0}https://ana:my pass@a.test/x",
                "\u{a0}https://~@a.test/x",
            ),
            // A tab is no word: `url` takes it out.
            ("https:ana \t : pin@a.test", "https:~@a.test"),
            // For people, with an address and somebody's at the end.
            (
                "https://a.test is down, tell ana@b.test",
                "https://a.test is down, tell ana@b.test",
            ),
            (
                "https://a.test is down: tell ana@b.test",
                "https://a.test is down: tell ana@b.test",
            ),
            (
                "https://a.test:8080 is down, tell ana@b.test",
                "https://a.test:8080 is down, tell ana@b.test",
            ),
            (
                "http://localhost:80 is down, tell ana@b.test",
                "http://localhost:80 is down, tell ana@b.test",
            ),
            // What follows is no server: they are words.
            (
                "https://a.test, or ana@b.test if it is closed",
                "https://a.test, or ana@b.test if it is closed",
            ),
        ] {
            assert_eq!(Hiding::new("~").value("X-From", value), expected);
            let places = in_order(places_in_value("X-From", value));
            assert_eq!(replaced(value, &places, "~"), expected);
        }
        // With no password it is not taken out of what is imported.
        assert!(places_in_value("note", "https://a.test, ana@b.test").is_empty());
    }

    /// `value` without its secrets, as an importer and as a tab leave it. They have to agree.
    fn without_secrets(value: &str) -> String {
        let places = in_order(places_in_value("note", value));
        let left = replaced(value, &places, "~");
        assert_eq!(Hiding::new("~").value("note", value), left, "{value}");
        assert_eq!(may_have_secret("note", value), left != value, "{value}");
        left
    }

    /// The same, of a variable.
    fn variable_without_secrets(value: &str) -> String {
        let left = replaced(value, &places_in_variable("note", value), "~");
        assert_eq!(Hiding::new("~").variable("note", value), left, "{value}");
        left
    }

    /// `john.doe` can be a server, and `1234` its port.
    #[test]
    fn a_password_with_spaces_is_no_sentence() {
        for (value, expected) in [
            ("https://john.doe:1234 pass@a.test/x", "https://~@a.test/x"),
            ("https://john.doe:1234 pass@a.test", "https://~@a.test"),
            ("https://john.doe:1234 my pass@a.test", "https://~@a.test"),
            ("https://john.doe: my pass@a.test", "https://~@a.test"),
            ("https://ana maria: pin@a.test", "https://~@a.test"),
            (
                "https://ana maria lopez: the pin@a.test",
                "https://~@a.test",
            ),
            ("https://localhost:1 pin@a.test", "https://~@a.test"),
            (
                "https://john.doe one two:hunter2 x@a.test",
                "https://~@a.test",
            ),
            // As long as a sentence, and what follows is no email.
            (
                "https://john.doe:12 a long pass@a.test/x",
                "https://~@a.test/x",
            ),
            (
                "https://john.doe:12 a long pass@a.test:80",
                "https://~@a.test:80",
            ),
            (
                "https://john.doe:12 a long pass@a.test?a=1",
                "https://~@a.test?a=1",
            ),
        ] {
            assert_eq!(without_secrets(value), expected);
        }
        for value in [
            "https://a.test is down, tell ana@b.test",
            "https://a.test: is down, tell ana@b.test",
            "https://a.test is down: tell ana@b.test",
            "https://a.test:80 is down, tell ana@b.test",
            "http://localhost:80 is down, tell ana@b.test",
        ] {
            assert_eq!(without_secrets(value), value);
        }
    }

    #[test]
    fn a_secret_inside_a_value_with_a_plain_name_is_found_alone() {
        for (value, expected) in [
            ("https://a/?token=hunter2", "https://a/?token=~"),
            (
                "https://a/?a=1&api%5Fkey=x;y=1&b=2",
                "https://a/?a=1&api%5Fkey=~&b=2",
            ),
            (
                "https://a/#access_token=x&b=1",
                "https://a/#access_token=~&b=1",
            ),
            ("https://a/?token=x#top", "https://a/?token=~#top"),
            ("{{base}}/?a=1&token=x&b=1", "{{base}}/?a=1&token=~&b=1"),
            (
                "https://a/?q=%7B%22token%22%3A%22x%22%7D&b=1",
                "https://a/?q=~&b=1",
            ),
            ("Server=x;Password=hunter2", "Server=x;Password=~"),
            (
                "Server=x; User Id=sa; Password=a b,c; Timeout=3;",
                "Server=x; User Id=sa; Password=~; Timeout=3;",
            ),
            ("Pwd=x;Server=y", "Pwd=~;Server=y"),
            ("Server=x;Pwd=a;b;Timeout=3", "Server=x;Pwd=~;Timeout=3"),
            // What has its own quotes ends where they do.
            (r#"Pwd="a;b=c";Server=y"#, r#"Pwd="~";Server=y"#),
            (r#"Pwd="a"";b=c";Server=y"#, r#"Pwd="~";Server=y"#),
            ("Pwd={a;b=c};Server=y", "Pwd=~;Server=y"),
            (
                "DefaultEndpointsProtocol=https;AccountKey=YWJj==;EndpointSuffix=a.test",
                "DefaultEndpointsProtocol=https;AccountKey=~;EndpointSuffix=a.test",
            ),
            (
                "Endpoint=sb://a.test/;SharedAccessKeyName=;SharedAccessKey=YWJj=",
                "Endpoint=sb://a.test/;SharedAccessKeyName=;SharedAccessKey=~",
            ),
            (
                "jdbc:sqlserver://a.test:1433;user=sa;password=x;encrypt=true",
                "jdbc:sqlserver://a.test:1433;user=sa;password=~;encrypt=true",
            ),
            (
                "jdbc:postgresql://a.test/db?user=ana&password=x&ssl=true",
                "jdbc:postgresql://a.test/db?user=ana&password=~&ssl=true",
            ),
            // Nothing says where it ends.
            ("host=a password=x user=ana", "host=a password=~"),
            // With what a variable is not.
            ("Server=x;Password={{a}}b;c=1", "Server=x;Password=~;c=1"),
        ] {
            assert_eq!(without_secrets(value), expected);
        }
        for value in [
            "https://a/?q=tokens&page=2",
            "https://a/?token={{token}}&b=1",
            "https://a/?token=",
            "Server=x;Password={{password}};Timeout=3",
            "Server=x;Password=",
            "Server=x;Integrated Security=true",
            // The name of a type, and no secret.
            "urn:ietf:params:oauth:token-type:access_token",
            "urn:ietf:params:oauth:grant-type:token-exchange",
            "multipart/form-data; boundary=x",
            "text/html;q=0.8, */*",
            "max-age=0",
            "at 10:30, ana@b.test",
        ] {
            assert_eq!(without_secrets(value), value);
        }
        let row = Row::new("X-From", "https://a/?token=hunter2");
        assert_eq!(literal_credentials([&row]), ["X-From"]);
    }

    #[test]
    fn who_sends_an_address_inside_a_body_is_hidden() {
        for text in [
            r#"{"a": "https://ana:my hunter2@a.test/x"}"#,
            r#"{"a": ["https:ana:hunter2@a.test"]}"#,
            r#"{"a": "{\"b\": \"https://ana:my hunter2@a.test/x\"}"}"#,
            "<a>https://ana:my hunter2@a.test/x</a>",
            "<a b='https://ana:my hunter2@a.test/x'/>",
            "https://ana:my hunter2@a.test/x",
        ] {
            let left = replaced(text, &places_in_body(text), "");
            assert!(!left.contains("hunter2"), "{text}: {left}");
            let mut body = Body::Json(Content::Text {
                text: text.to_owned(),
                variables: false,
            });
            Hiding::new("").body(&mut body);
            assert!(!format!("{body:?}").contains("hunter2"), "{text}: {body:?}");
        }
        for text in [
            r#"{"a": "https://a.test is down: tell ana@b.test", "b": "at 10:30, ana@b.test"}"#,
            r#"{"a": "mailto:ana@b.test", "b": "https://ana@a.test/x"}"#,
            "<a>https://a.test:80 is down, tell ana@b.test</a>",
        ] {
            assert_eq!(places_in_body(text), [], "{text}");
        }
    }

    /// Whoever writes a JSON may escape each `/`, and a line of a log or a part of an answer has
    /// it so, with no document around it that says how to read it.
    #[test]
    fn who_sends_an_address_with_its_slashes_escaped_is_hidden() {
        for (text, expected) in [
            (
                r#"10:30 sent {"to":"https:\/\/ana:hunter2@a.test\/x"} ok"#,
                r#"10:30 sent {"to":"https:\/\/~@a.test\/x"} ok"#,
            ),
            // The end of an answer, and a JSON that was in another one.
            (
                r#"b","to":"https:\/\/ana:hunter2@a.test"}]"#,
                r#"b","to":"https:\/\/~@a.test"}]"#,
            ),
            (
                r#"got {\"to\":\"https:\\/\\/ana:hunter2@a.test\"}"#,
                r#"got {\"to\":\"https:\\/\\/~@a.test\"}"#,
            ),
            // How the script of a page has it.
            (
                r#"window.a={to:"https:\u002F\u002Fana:hunter2@a.test"}"#,
                r#"window.a={to:"https:\u002F\u002F~@a.test"}"#,
            ),
            (
                r#"a https:\/\/b.test,https:\/\/ana:hunter2@a.test"#,
                r#"a https:\/\/b.test,https:\/\/~@a.test"#,
            ),
        ] {
            assert_eq!(hidden(text, &places_in_body(text)), expected);
            assert_eq!(Hiding::new("~").whole_body(text), expected);
        }
        for text in [
            r#"10:30 sent {"to":"https:\/\/a.test:80\/x","of":"ana@b.test"}"#,
            r"at C:\ana\/b:c@d and https:\/\/{{user}}:{{password}}@a.test",
        ] {
            assert_eq!(places_in_body(text), [], "{text}");
        }
    }

    /// What a variable gives to the server of an address.
    #[test]
    fn who_sends_to_a_server_with_no_scheme_is_hidden() {
        for (value, expected) in [
            ("ana:hunter2@a.test", "~@a.test"),
            (" ana:hunter2@a.test:80/x", " ~@a.test:80/x"),
            ("ana:hunter2@${env:HOST}", "~@${env:HOST}"),
            ("ana:p@ss@[::1]:80", "~@[::1]:80"),
            ("//ana:my pw@a.test/x", "//~@a.test/x"),
        ] {
            assert_eq!(variable_without_secrets(value), expected);
        }
        assert_eq!(without_secrets("//ana:my pw@a.test/x"), "//~@a.test/x");
        for value in [
            "{{user}}:{{password}}@a.test",
            "mailto:ana@b.test",
            "sip:ana@b.test:5060",
            "ana@b.test",
            "git@a.test:ana/x.git",
            "a.test:80",
            "note: ana@b.test",
            "//a.test/ana:x@b",
            "nginx:1.25@sha256:0123abcd",
            "a/nginx:1.25@b",
        ] {
            assert_eq!(variable_without_secrets(value), value);
            assert_eq!(without_secrets(value), value);
        }
    }

    /// Many services write what an email is of before it.
    #[test]
    fn an_email_with_what_it_is_of_is_no_user() {
        for text in [
            "user:ana@example.com",
            "serviceAccount:x@p.iam.gserviceaccount.com",
            "serviceAccount:{{sa}}@p.iam.gserviceaccount.com",
            "SMTP:ana@contoso.com",
            "AROAEXAMPLE:ana@empresa.com",
            "accounts.google.com:ana@example.com",
            "time=10:30&to=ana@b.test",
        ] {
            assert_eq!(without_secrets(text), text);
            let encoded: String = form_urlencoded::byte_serialize(text.as_bytes()).collect();
            for address in [text, &encoded].map(|one| format!("https://a.test/?q={one}&b=1")) {
                assert_eq!(Hiding::new("~").address(&address), address);
                assert_eq!(without_secrets(&address), address);
            }
            let json = serde_json::json!({ "members": [text, text], "a": text }).to_string();
            for body in [text.to_owned(), json, format!("<a b='{text}'>{text}</a>")] {
                assert_eq!(places_in_body(&body), [], "{body}");
                let mut hiding = Hiding::new("");
                assert_eq!(hiding.whole_body(&body), body);
                assert!(hiding.taken().is_empty(), "{body}");
            }
        }
    }

    /// Of a string with an address, each secret of it is looked for in what comes back.
    #[test]
    fn each_secret_of_an_address_inside_a_body_is_known() {
        let text = concat!(
            r#"{"a": "https://b.test/?token=abc12345"#,
            r#"&next=https%3A%2F%2Fc.test%2F%3Fsig%3Dhunter2xyz"}"#
        );
        let secrets = secrets_of(text, &places_in_body(text));
        assert_eq!(secrets, ["abc12345", "hunter2xyz"]);
    }

    #[test]
    fn who_sends_an_address_inside_a_query_is_hidden() {
        for (address, expected) in [
            (
                "https://a.test/?next=https:ana:hunter2@b.test/x&b=1",
                "https://a.test/?next=https:~@b.test/x&b=1",
            ),
            (
                "https://a.test/?next=https%3Aana%3Ahunter2%40b.test%2Fx&b=1",
                "https://a.test/?next=~&b=1",
            ),
            (
                "https://a.test/?next=https%3A%2F%2Fana%3Amy+hunter2%40b.test&b=1",
                "https://a.test/?next=~&b=1",
            ),
            (
                "https://a.test/?next=https%3A%2F%2Fb.test%2F%3Ftoken%3Dhunter2&b=1",
                "https://a.test/?next=~&b=1",
            ),
        ] {
            assert_eq!(Hiding::new("~").address(address), expected);
            assert_eq!(without_secrets(address), expected);
        }
        for address in [
            "https://a.test/?next=https%3A%2F%2Fb.test%2Fx%3Fpage%3D2",
            "https://a.test/?to=mailto%3Aana%40b.test",
            "https://a.test/?at=10:30&to=ana@b.test",
        ] {
            assert_eq!(Hiding::new("~").address(address), address);
            assert_eq!(without_secrets(address), address);
        }
    }

    /// What is after the `?` of an address inside another one is a parameter too, but one of a
    /// secret is a part of it.
    #[test]
    fn a_secret_with_a_question_mark_is_hidden_whole() {
        for (address, expected) in [
            (
                "https://a.test/?token=hunt?er2&b=1",
                "https://a.test/?token=~&b=1",
            ),
            (
                "https://a.test/?b=1&password=?hunt?er2?",
                "https://a.test/?b=1&password=~",
            ),
            (
                "https://a.test/?next=https://b.test/?token=hunt?er2&b=1",
                "https://a.test/?next=https://b.test/?token=~&b=1",
            ),
            ("https://a.test/?q=who?&b=1?", "https://a.test/?q=who?&b=1?"),
        ] {
            assert_eq!(Hiding::new("~").address(address), expected);
        }
    }

    /// `url` takes `7hunt` for a server, and it is the end of the password.
    #[test]
    fn a_password_of_a_list_that_has_an_at_sign_is_hidden_whole() {
        let address = "sqlserver://a.test\\db;pass=p@7hunt";
        assert!(
            !Hiding::new("~")
                .address_in(address, Kind::Any)
                .contains("hunt")
        );
        let places = places_in_value("note", address);
        assert!(!replaced(address, &places, "").contains("hunt"));
        // This one has a user, whatever it is called.
        let address = "https://token=x@a.test/y";
        assert_eq!(Hiding::new("~").address(address), "https://~@a.test/y");
    }

    /// Whoever writes a value decides how long it is and what it has.
    #[test]
    fn a_long_value_is_read_in_the_time_of_reading_it() {
        let start = std::time::Instant::now();
        for piece in [
            ";token={",
            ";token=\"",
            "&token='",
            "?token=x",
            "token=",
            "a=",
            "a b ",
            ";",
            "&",
            "?a={",
            "https://a.test ",
            "a:b ",
            "{{a}};pwd=",
        ] {
            for before in ["", "https://a.test/?"] {
                let value = format!("{before}{}", piece.repeat(50_000 / piece.len()));
                places_in_value("note", &value);
                Hiding::new("~").value("note", &value);
            }
        }
        // One that is encoded inside another, and so on.
        let deep = (0..200).fold("https://a.test/?a=1".to_owned(), |inside, _| {
            format!(
                "https://a.test/?next={}",
                inside.replace('%', "%25").replace('?', "%3F")
            )
        });
        let deepest = format!("https://a.test/?a=%{}", "25".repeat(50_000));
        assert!(may_have_secret("note", &deep));
        for value in [deep, deepest] {
            Hiding::new("~").value("note", &value);
        }
        // It takes about two seconds in a debug build; each one again from its start, minutes.
        assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
    }

    /// What is taken out is what is looked for in the answers, and never a mark of its own.
    #[test]
    fn a_secret_inside_a_value_is_taken_once_and_alone() {
        for (value, secret) in [
            ("https://a.test/?token=hunter2&b=1", "hunter2"),
            ("Server=a.test;Password=hunter2;b=1", "hunter2"),
        ] {
            let mut hiding = Hiding::new("•••");
            hiding.value("note", value);
            assert_eq!(hiding.taken(), [secret]);
            assert_eq!(hiding.hidden.len(), 1);
        }
    }

    /// Whether who sends, as `url` reads it, are words: `https://a.test: ask for ana@b.test`.
    pub(crate) fn is_for_people(read: &url::Url) -> bool {
        let user = format!(
            "{} {}",
            read.username(),
            read.password().unwrap_or_default()
        );
        let user = user.replace("%20", " ");
        let words: Vec<&str> = user.split_whitespace().collect();
        let is_address = read.port().is_some() || read.path().len() > 1 || read.query().is_some();
        words.first().is_some_and(|first| first.contains('.')) && words.len() > 3 && !is_address
    }

    /// In a tab, in the history and in a copied command, and in what is imported.
    #[test]
    fn who_sends_as_url_reads_it_is_never_written() {
        const PIECES: [&str; 28] = [
            "http", "https", "ws", "x-y", ":", ":", ":", "//", "//", "/", "\\", "?", "#", "@", "@",
            "@", "@a.test", "@a.test", " ", "\t", "a.test", "a.test", ":80", "7hunt", "7hunt",
            "7hunt", "pass: ", "token=",
        ];
        let times = |text: &str| text.matches("7hunt").count();
        let (mut hidden, mut inside) = (0, 0);
        for start in ["", "https:", "https://7hunt", "https://a.test "] {
            for text in random_texts(&PIECES, 7, 3_000) {
                let text = format!("{start}{text}");
                let Ok(read) = url::Url::parse(&text) else {
                    continue;
                };
                let password = times(read.password().unwrap_or_default());
                let who = times(read.username()) + password;
                let address = Hiding::new("").address(&text);
                assert!(
                    times(&address) + who <= times(&text),
                    "{text:?}: {address:?}"
                );
                hidden += who;
                if is_for_people(&read) {
                    continue;
                }
                let value = Hiding::new("").value("X-From", &text);
                assert!(times(&value) + who <= times(&text), "{text:?}: {value:?}");
                let places = in_order(places_in_value("X-From", &text));
                let left = replaced(&text, &places, "");
                assert!(
                    times(&left) + password <= times(&text),
                    "{text:?}: {left:?}"
                );
                // And inside another text.
                if password == 0 {
                    continue;
                }
                let encoded: String = form_urlencoded::byte_serialize(text.as_bytes()).collect();
                let of_an_address = format!("https://b.test/?next={encoded}&b=1");
                let json = serde_json::json!({ "a": [text] }).to_string();
                for (left, whole) in [
                    (Hiding::new("").address(&of_an_address), &of_an_address),
                    (Hiding::new("").value("a", &of_an_address), &of_an_address),
                    (Hiding::new("").text(&json), &json),
                    (Hiding::new("").whole_body(&text), &text),
                    (replaced(&json, &places_in_body(&json), ""), &json),
                    (replaced(&text, &places_in_body(&text), ""), &text),
                ] {
                    assert!(
                        times(&left) + password <= times(whole),
                        "{whole:?}: {left:?}"
                    );
                    inside += 1;
                }
            }
        }
        assert!(hidden > 500 && inside > 300, "{hidden} {inside}");
    }

    /// What a variable is worth, when `https:` or `https://` is before it.
    #[test]
    fn who_sends_to_a_server_of_a_variable_is_never_written() {
        const PIECES: [&str; 13] = [
            ":", ":", "@", "@a.test", "@a.test", "/", "?", "#", " ", "a.test", ":80", "7hunt",
            "7hunt",
        ];
        let times = |text: &str| text.matches("7hunt").count();
        let mut hidden = 0;
        for (before, start) in [
            ("https:", "//"),
            ("https://", "ana:7hunt"),
            ("https://", ""),
        ] {
            for text in random_texts(&PIECES, 7, 4_000) {
                let text = format!("{start}{text}");
                let Ok(read) = url::Url::parse(&format!("{before}{text}")) else {
                    continue;
                };
                let password = times(read.password().unwrap_or_default());
                // With spaces and no `//` it is a text as any other, and with one `/` a path.
                let is_text = start != "//" && (text.contains(' ') || text.starts_with('/'));
                if password == 0 || read.username().is_empty() || is_text {
                    continue;
                }
                hidden += password;
                let value = Hiding::new("").variable("host", &text);
                let left = replaced(&text, &places_in_variable("host", &text), "");
                for left in [value, left] {
                    assert!(
                        times(&left) + password <= times(&text),
                        "{text:?}: {left:?}"
                    );
                }
            }
        }
        assert!(hidden > 300, "{hidden}");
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
            (
                "https://a?a=%7B%22token%22%3A%22x%22%7D&b={\"c\":1}",
                "https://a?a=HIDDEN&b={\"c\":1}",
            ),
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

    #[test]
    fn a_graphql_body_is_told_without_its_secrets() {
        let asked = |query: &str, variables: &str| {
            Body::Graphql(GraphQl {
                document: GraphQlDocument::Query {
                    query: query.into(),
                },
                query_variables: Some(variables.into()),
                operation: None,
                variables: true,
            })
        };
        for (query, variables, query_now, variables_now) in [
            (
                "mutation { login(user: \"ana\", password: \"x y\") { id } }",
                "{\"password\": \"z\", \"n\": 1}",
                "mutation { login(user: \"ana\", password: \"HIDDEN\") { id } }",
                "{\"password\": \"HIDDEN\", \"n\": 1}",
            ),
            // One with a plain name that is given to a secret.
            (
                "mutation($p: String, $n: Int) { login(password: $p, n: $n) }",
                "{\"p\": \"x y\", \"n\": 1}",
                "mutation($p: String, $n: Int) { login(password: $p, n: $n) }",
                "{\"p\": \"HIDDEN\", \"n\": 1}",
            ),
            (
                "mutation($a: ID, $b: ID, $n: Int) { login(tokens: [$a], by: {secret: {is: $b}}, n: $n) }",
                "{\"a\": \"x\", \"b\": \"y\", \"n\": 1}",
                "mutation($a: ID, $b: ID, $n: Int) { login(tokens: [$a], by: {secret: {is: $b}}, n: $n) }",
                "{\"a\": \"HIDDEN\", \"b\": \"HIDDEN\", \"n\": 1}",
            ),
            // What it is worth when nobody says it.
            (
                "mutation($p: String! = \"x y\", $l: [ID!]! = [\"z\"], $n: [Int] = [1]) { login(password: $p, tokens: $l, n: $n) }",
                "{}",
                "mutation($p: String! = \"HIDDEN\", $l: [ID!]! = [\"HIDDEN\"], $n: [Int] = [1]) { login(password: $p, tokens: $l, n: $n) }",
                "{}",
            ),
            (
                LOGIN,
                "{\"password\": \"x\", \"email\": \"a@b.test\"}",
                LOGIN,
                "{\"password\": \"HIDDEN\", \"email\": \"a@b.test\"}",
            ),
            (
                "mutation($p: ID, $e: ID) { login(\n  password: $p\n  email: $e\n) }",
                "{\"p\": \"x\", \"e\": \"a@b.test\"}",
                "mutation($p: ID, $e: ID) { login(\n  password: $p\n  email: $e\n) }",
                "{\"p\": \"HIDDEN\", \"e\": \"a@b.test\"}",
            ),
        ] {
            let mut body = asked(query, variables);
            Hiding::new("HIDDEN").body(&mut body);
            assert_eq!(body, asked(query_now, variables_now));
        }
    }

    /// A field can be called as a secret is, and be given another name: neither is a value.
    #[test]
    fn a_graphql_document_is_read_as_one_however_it_starts() {
        const TOKEN: &str = "ghp_0123456789abcdefghij";
        let told = |query: &str| {
            let mut body = Body::Graphql(GraphQl {
                document: GraphQlDocument::Query {
                    query: query.into(),
                },
                query_variables: None,
                operation: None,
                variables: true,
            });
            Hiding::new("HIDDEN").body(&mut body);
            match body {
                Body::Graphql(GraphQl {
                    document: GraphQlDocument::Query { query },
                    ..
                }) => query,
                other => panic!("{other:?}"),
            }
        };
        for query in [
            "{ users { id key: name } }",
            "{ viewer { apiTokens(first: 10) { nodes { id token: name } } } }",
            "# who\n{ users { id key: name } }",
            "\u{feff}, { users { id key: name } }",
            "{{start}} { users { id key: name } }",
            "query { users { id key: name } }",
            "query Users { users { ...F } } fragment F on User { id key: name }",
            "fragment F on User { id key: name } { users { ...F } }",
            // Half written.
            "{ users { id key: name",
            "{ users { id } } query Next { users { key: name",
            "{ users { id } } query Next($token: String",
            "{ users { id key: ",
            "query",
            // Each way to write what goes after another name.
            "{ users { key:name, token: key(first: 1) secret: a{ b } password: b@skip(if: $c) } }",
            "{ users { key: {{field}} id token: session id secret: token...F } }",
            "{ users { authorization: token { id } token: bearer } }",
        ] {
            assert_eq!(told(query), query);
        }
        for (query, now) in [
            (
                "{ user(password: \"x\") { id key: name } }".to_owned(),
                "{ user(password: \"HIDDEN\") { id key: name } }",
            ),
            // What is pasted there is not of it.
            (
                "{ a }\nAuthorization: Bearer x".to_owned(),
                "{ a }\nAuthorization: HIDDEN",
            ),
            (
                "query A { a }\ntoken=x".to_owned(),
                "query A { a }\ntoken=HIDDEN",
            ),
            (
                "Authorization: Bearer x\n{ a }".to_owned(),
                "Authorization: HIDDEN\n{ a }",
            ),
            (format!("{{ a }} {TOKEN}"), "{ a } HIDDEN"),
            (format!("{{ a {TOKEN} }}"), "{ a HIDDEN }"),
            (format!("query A {{ {TOKEN} }}"), "query A { HIDDEN }"),
            ("{\"token\": \"x\"}".to_owned(), "{\"token\": \"HIDDEN\"}"),
        ] {
            assert_eq!(told(&query), now, "{query}");
        }
        // Wherever it is pasted.
        for pasted in [
            "Authorization: Bearer hunter2",
            "authorization: bearer hunter2",
            "Authorization: Token hunter2",
            "Authorization: Bearer {{start}}hunter2",
            "Authorization: hunter2.abc",
            "Proxy-Authorization: hunter2",
            "X-Api-Key: hunter2",
            "Cookie: session=hunter2",
            "password=hunter2",
            "token = hunter2",
            "password: \"hunter2\"",
            "\"password\": hunter2",
            "'password': 'hunter2'",
            "password: 0hunter2",
            "password: hunter2!",
            "user=ana&password=hunter2",
            "https://ana:hunter2@a.example/x",
            "https://a.example/x?token=hunter2",
            "GET /x?token=hunter2",
            "curl -H \"Authorization: Bearer hunter2\" a.example",
            "eyJhunter2hunter2.eyJhbGciOi.c2ln",
            "ghp_hunter2hunter2hunter2",
            "-----BEGIN PRIVATE KEY-----\nhunter2\n-----END PRIVATE KEY-----",
        ] {
            for query in [
                format!("{{ a }}\n{pasted}"),
                format!("{pasted}\n{{ a }}"),
                format!("{{ a }}\n{pasted}\n{{ b }}"),
                format!("{{\n  a\n  {pasted}\n  b\n}}"),
                format!("{{\n  a\n  {pasted}"),
                format!("{{ a {pasted} }}"),
                format!("query A($n: Int) {{\n  a(n: $n) {{\n    {pasted}\n    b\n  }}\n}}"),
                format!("query A {{ a }}\n\n{pasted}\n"),
                format!("fragment F on A {{ a }}\n{pasted}\nquery B {{ ...F }}"),
            ] {
                let now = told(&query);
                assert!(!now.contains("hunter2"), "{query}\n\n{now}");
            }
        }
    }

    #[test]
    fn a_secret_that_is_the_name_of_something_is_hidden() {
        const TOKEN: &str = "ghp_0123456789abcdefghij";
        let mut hiding = Hiding::new("HIDDEN");
        for (address, expected) in [
            (format!("https://a/?{TOKEN}&b=1"), "https://a/?HIDDEN&b=1"),
            (format!("https://a/?{TOKEN}=1"), "https://a/?HIDDEN=1"),
            (
                format!("https://a/?{TOKEN}_token=x"),
                "https://a/?HIDDEN=HIDDEN",
            ),
            (
                format!("https://a/?{}=1", TOKEN.replace('_', "%5F")),
                "https://a/?HIDDEN=1",
            ),
        ] {
            assert_eq!(hiding.address(&address), expected, "{address}");
        }
        let mut rows = [
            Row::new(TOKEN, ""),
            Row::new(format!("{TOKEN}-key"), "x"),
            Row::new("a", format!("{{\"{TOKEN}\": 1}}")),
        ];
        hiding.rows(&mut rows);
        assert_eq!(
            rows,
            [
                Row::new("HIDDEN", ""),
                Row::new("HIDDEN", "HIDDEN"),
                Row::new("a", "HIDDEN"),
            ]
        );
        let mut body = Body::Multipart {
            parts: vec![crate::collections::Part {
                name: TOKEN.into(),
                value: None,
                file: Some("a".into()),
                content_type: None,
                enabled: true,
                description: None,
            }],
        };
        hiding.body(&mut body);
        assert!(matches!(&body, Body::Multipart { parts } if parts[0].name == "HIDDEN"));
        // What is told of it is written too.
        assert_eq!(hiding.hidden, ["ghp_…", "a"]);
    }

    #[test]
    fn a_user_with_no_password_is_the_secret() {
        let kept = |user: &str, password: &str| {
            let mut hiding = Hiding::new("");
            let mut auth = Auth::Basic {
                username: user.into(),
                password: password.into(),
            };
            hiding.auth(&mut auth);
            let Auth::Basic { username, .. } = auth else {
                panic!("it is another type");
            };
            (username, hiding.hidden)
        };
        let named = |name: &str| vec![name.to_owned()];
        assert_eq!(kept("8f2c9d1e7b6a4", ""), ("".into(), named("username")));
        assert_eq!(kept("{{key}}", ""), ("{{key}}".into(), vec![]));
        assert_eq!(kept("ana", "x"), ("ana".into(), named("password")));
        assert_eq!(kept("", ""), ("".into(), vec![]));
    }

    #[test]
    fn a_field_that_is_a_document_is_told_without_its_secrets() {
        let mut hiding = Hiding::new("HIDDEN");
        for (value, expected) in [
            (
                r#"{"to": "https://a", "password": "x"}"#,
                r#"{"to": "https://a", "password": "HIDDEN"}"#,
            ),
            ("<https://a/?token=x>; rel=next", "<https://a/?token=HIDDEN"),
            ("{{base}}://a?token=x", "{{base}}://a?token=HIDDEN"),
            ("{{a}}: b", "{{a}}: b"),
        ] {
            assert_eq!(hiding.value("payload", value), expected, "{value}");
        }
        assert_eq!(hiding.hidden, ["password", "token"]);
    }

    /// Whoever writes a body does not make the app stop.
    #[test]
    fn a_document_in_a_document_ends() {
        let inside = |times: usize| {
            let mut text = "password".to_owned();
            for _ in 0..times {
                text = format!("<a>{}</a>", text.replace('&', "&amp;").replace('<', "&lt;"));
            }
            text
        };
        assert_eq!(found_in(&inside(DEEPEST)).0, []);
        // Nobody looked at what is further in: it is hidden.
        for times in [DEEPEST + 2, 200] {
            let text = inside(times);
            assert_eq!(hidden(&text, &found_in(&text).0), "<a>~</a>", "{times}");
        }
        for text in [
            "<?xml?>", "\"\"", "\"", "'", "{'", "<", "<!--", "((((", "{{", "query {(",
        ] {
            assert_eq!(found_in(text).0, [], "{text}");
        }
    }

    /// `mine` looks like nothing: it is one only because something else says it.
    #[test]
    fn a_name_that_is_said_is_one_in_any_text() {
        let said = Said::from_iter(&["Mine".to_owned()]);
        for (text, expected) in [
            (
                r#"{"mine": "x", "a": [{"mine": 1}]}"#,
                r#"{"mine": ~, "a": [{"mine": ~}]}"#,
            ),
            (r#"{"a": "{\"mine\": 1}"}"#, r#"{"a": ~}"#),
            (
                "<a mine='x'><mine>y</mine></a>",
                "<a mine='~'><mine>~</mine></a>",
            ),
            ("mine: x\na: 1", "mine: ~\na: 1"),
            ("a=1&mine=x", "a=1&mine=~"),
            ("a=1&MINE=x", "a=1&MINE=~"),
            ("mine: {{mine}}", "mine: {{mine}}"),
        ] {
            assert_eq!(hidden(text, &places_in_text_with(text, &said)), expected);
            assert_eq!(places_in_text(text), [], "{text}");
        }
    }

    /// It says that it is an XML after its variables, and has no tag to take away.
    #[test]
    fn a_variable_and_a_sign_that_is_no_tag_are_a_text() {
        for (text, expected) in [
            ("{{a}}<", "{{a}}<"),
            ("{{a}} < 3", "{{a}} < 3"),
            (" {{a}}{{b}}\n<= {{c}}", " {{a}}{{b}}\n<= {{c}}"),
            // Between two tags it is hidden whole, and here there is none.
            ("{{a}} < 3 token=x", "~"),
            ("<a>{{a}} < 3</a>", "<a>{{a}} < 3</a>"),
            ("<a>{{a}} < pin: x</a>", "<a>~</a>"),
            ("<a b='{{a}} &lt; 3'/>", "<a b='{{a}} &lt; 3'/>"),
            (r#"{"a": "{{a}} < 3"}"#, r#"{"a": "{{a}} < 3"}"#),
            (r#"{"a": "{{a}} < 3 token=x"}"#, r#"{"a": ~}"#),
        ] {
            assert_eq!(hidden(text, &found_in(text).0), expected, "{text}");
        }
    }

    /// Each of these is a little shorter each time that it is read, and is read again.
    #[test]
    fn a_text_that_is_inside_itself_many_times_ends_and_is_hidden() {
        const TIMES: usize = 20_000;
        let mut json = "[\"password=x".to_owned();
        for _ in 0..100 {
            let inside = json.replace('\\', r"\u005c").replace('"', r"\u0022");
            json = format!("[\"{inside}");
        }
        for text in [
            format!("<&{}", "amp;".repeat(TIMES)),
            format!("{}{}", "<![CD".repeat(TIMES), "ATA[".repeat(TIMES)),
            format!("{}{}", "<!".repeat(TIMES), "--".repeat(TIMES)),
            json,
        ] {
            let found = found_in(&text).0;
            assert_eq!(found.len(), 1, "{}", &text[..40]);
            assert_eq!(found[0].at.end, text.len(), "{}", &text[..40]);
        }
    }

    /// The name of a secret is told for each place that it makes secret: with a long one, 100 KB
    /// of text were gigabytes.
    #[test]
    fn a_long_name_is_not_written_for_each_place_that_it_has() {
        let name = format!("token{}", "x".repeat(20_000));
        let many = |one: &str| one.repeat(5_000);
        for text in [
            format!("{{\"{name}\": [{}1]}}", many("1,")),
            format!("{{\"{name}\": {}1", many("[")),
            format!("<{name}>{}</{name}>", many("<a>1</a>")),
            format!("<{name} {}/>", many("a=\"1\" ")),
            format!("{{\"n{}\": {}", "x".repeat(20_000), many("a ")),
        ] {
            let (found, _) = found_in(&text);
            let is_short = |one: &Found| one.name.len() <= Name::LONGEST;
            assert!(found.iter().all(is_short), "{}", &text[..10]);
        }
        assert!(Name::new(&"é".repeat(200), &NONE).told.len() <= Name::LONGEST);
        // Each of these was looked for in all that there was: it took minutes.
        let names = (0..20_000).map(|n| format!("password{n}=x&")).collect();
        for text in [
            "pin={{a".repeat(80_000),
            format!("{{{}", "{{a".repeat(200_000)),
            names,
        ] {
            assert!(!Hiding::new("~").text(&text).is_empty());
        }
        // It is hidden all the same, and a secret that is in the name is not told.
        let text = format!("{{\"{name} {JWT}\": \"hunter2\"}}");
        let mut hiding = Hiding::new("~");
        assert!(!hiding.text(&text).contains("hunter2"));
        assert!(!format!("{:?}", hiding.hidden).contains(JWT));
    }

    #[test]
    fn whatever_a_text_says_looking_at_it_ends() {
        const PIECES: [&str; 64] = [
            "{{a}}",
            "{{",
            "}}",
            "{",
            "}",
            "[",
            "]",
            "(",
            ")",
            "<",
            ">",
            "</",
            "/>",
            "<a>",
            "</a>",
            "<a b=",
            "<token>",
            "<?",
            "<!--",
            "-->",
            "<![CDATA[",
            "]]>",
            "<![CD",
            "ATA[",
            "&lt;",
            "&gt;",
            "&quot;",
            "&amp;",
            "amp;",
            "lt;",
            "\"",
            "'",
            "\"\"\"",
            "\\",
            "\\\"",
            r"\u0022",
            r"\u005c",
            "u005c",
            r"\u",
            ":",
            "=",
            ",",
            ";",
            "&",
            "?",
            "#",
            "$",
            "@",
            "//",
            "https://",
            "query",
            "mutation {",
            "password",
            "token",
            "Bearer ",
            "{{b}}:",
            "x",
            "3",
            "ñ",
            "\u{a0}",
            " ",
            "\n",
            "%5B",
            "ghp_0123456789abcdefghij",
        ];
        for text in random_texts(&PIECES, 24, 10_000) {
            for named in ["payload", "Cookie", "password"] {
                let found = in_order(places_in_value(named, &text));
                assert!(replaced(&text, &found, "").len() <= text.len(), "{text}");
            }
            let query = format!("{{ a {text}");
            let found = places_in_query_with(&query, &NONE);
            assert!(replaced(&query, &found, "").len() <= query.len(), "{query}");
            let mut hiding = Hiding::new("~");
            hiding.text(&text);
            hiding.address(&text);
            hiding.value("payload", &text);
        }
    }

    /// A plain name that something else says that is of a secret, wherever a value has it.
    #[test]
    fn a_name_that_is_said_is_found_inside_a_value_too() {
        let mut said = Said::default();
        said.insert("mine");
        for (value, left) in [
            ("Server=x;mine=y", "Server=x;~"),
            ("Server=x;Mine=y;Port=1", "Server=x;~;Port=1"),
            ("https://a.test/?mine=x&b=1", "https://a.test/?~&b=1"),
            (
                "https://a.test/?q=%7B%22mine%22%3A%22x%22%7D&b=1",
                "https://a.test/?q=~&b=1",
            ),
            (
                "https://a.test/?q=https%3A%2F%2Fb.test%2F%3Fmine%3Dx&b=1",
                "https://a.test/?q=~&b=1",
            ),
        ] {
            // The name stays, whatever its capitals are.
            let left = left.replace(";~", ";mine=~").replace("?~", "?mine=~");
            let value_of = |places: Vec<Found>| replaced(value, &places, "~");
            let is_it = |now: String| now.eq_ignore_ascii_case(&left);
            assert!(
                is_it(value_of(places_in_value_with("note", value, &said))),
                "{value}"
            );
            assert!(
                is_it(value_of(places_in_variable_with("note", value, &said))),
                "{value}"
            );
            assert_eq!(places_in_value("note", value), [], "{value}");
        }
        let body = r#"{"a": "https://a.test/", "b": "{\"mine\": \"x\"}", "mine": "y"}"#;
        assert_eq!(places_in_body_with(body, &said).len(), 2);
        assert_eq!(places_in_body(body), []);
    }
}
