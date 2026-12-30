//! What is secret in a program that somebody else runs, and that it reads when it runs. Each
//! secret is a word that nobody can write before it is made: it goes through all that is done to
//! what is sent, and says how it has to be written where it ends up. Kept apart so that a change
//! here needs a person (`.github/CODEOWNERS`).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use spelaion_files::Secret;

use super::k6::NotWritten;
use super::saved_secrets::Saved;
use super::text::{Quotes, quoted};
use crate::collections::{
    Auth, Body, Content, GraphQl, GraphQlDocument, Row, around_variables, encoded_in_path,
    variables_in,
};
use crate::environments::Texts;
use crate::known_secrets::{KnownSecrets, readings};
use crate::secrets::{
    Found, Hiding, Said, USER, by_shape, in_address, in_order, is_document, is_scheme, parameters,
    places_in_query_with, places_in_text, places_in_text_with, places_in_value, replaced,
};
use crate::send::Parts;

/// What a name of the program's environment starts with: `PATH` and `USERNAME` are always there.
const START: &str = "API_";
const LONGEST_NAME: usize = 40;

/// The secrets of a program. No `Debug`.
#[derive(Clone)]
pub(super) struct SecretWords {
    /// What every word starts with, and nothing else has.
    start: String,
    asked: Vec<Asked>,
    /// What is a secret anywhere in the program.
    known: Known,
    /// Where what is being taken out is.
    place: Place,
}

/// Where a secret was found, which says how much its name does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Where nothing but a secret goes.
    Credential,
    /// A header or a parameter of an address.
    Named,
    /// What is sent, whose fields can be called anything: `{"key": "status"}`,
    /// `{"max_tokens": 1024}`, `{"credentials": {"username": "admin"}}`.
    Data,
}

impl Place {
    /// Whether what is called `name` there is a secret in any other place too. In what is sent a
    /// name says it only of its own field.
    fn is_sure(self, name: &str) -> bool {
        match self {
            Self::Credential => true,
            Self::Named => !is_name_of_a_field(name),
            // It has no name: it is one by its shape, or who sends an address.
            Self::Data => name.is_empty() || name == USER,
        }
    }
}

/// Whether what is called `name` says a field, and not a secret, whatever it is in.
fn is_name_of_a_field(name: &str) -> bool {
    let letters = name.chars().filter(|c| c.is_alphanumeric());
    let whole: String = letters.flat_map(char::to_lowercase).collect();
    matches!(
        &*whole,
        "sortkey" | "primarykey" | "cachekey" | "partitionkey"
    )
}

/// A date, with its time or without it: `2026-05-01T10:00:00Z`, `01/05/2026`, and as a header has
/// it, `Fri, 01 May 2026 10:00:00 GMT`. Also as an address or a form has them: `10%3A00`.
static DATES: LazyLock<Regex> = LazyLock::new(|| {
    let by_number = r"(?:\d{4}SEP\d{1,2}SEP\d{1,2}|\d{1,2}SEP\d{1,2}SEP\d{4})";
    let zone =
        r"(?:SPACE?(?:[Zz]|UTC|GMT|[AaPp][Mm])\b|SPACE?SIGN\d{2}COLON?\d{2}|SPACE\d{2}COLON?\d{2})";
    let time = format!(r"\d{{1,2}}COLON\d{{2}}(?:COLON\d{{2}}(?:[.,]\d+)?)?{zone}?");
    let together = r"\d{8}[Tt]\d{4,6}[Zz]?|(?:19|20)\d{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12]\d|3[01])";
    let day = r"(?:Mon|Tue|Wed|Thu|Fri|Sat|Sun)[a-z]*(?:,|%2C)?SPACE";
    let month = r"(?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)[a-z]*";
    let by_name = format!(r"(?:{day})?\d{{1,2}}(?:SPACE|-){month}(?:SPACE|-)\d{{2,4}}");
    let all = format!(
        r"\b(?:{by_number}(?:(?:[Tt_]|(?:,|%2C)?SPACE){time})?|{together}|{by_name}(?:SPACE{time})?)(?:\b|$)"
    );
    let all = all.replace("SEP", r"(?:[-/.]|%2[Ff])");
    let all = all.replace("SPACE", r"(?: |\+|%20)");
    let all = all.replace("SIGN", r"(?:[-+]|%2[Bb])");
    Regex::new(&all.replace("COLON", "(?::|%3[Aa])")).expect("a regular expression")
});

/// How long something takes: `PT15M`.
static HOW_LONG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:P(?:\d+[YMWD])+(?:T(?:\d+[HMS])+)?|PT(?:\d+[HMS])+)$")
        .expect("a regular expression")
});

/// Whether all of `text` is a date.
fn is_a_date(text: &str) -> bool {
    let text = text.trim();
    let mut found = DATES.find_iter(text);
    found.any(|one| one.range() == (0..text.len()))
}

/// Whether `text` is in any other place by chance, whatever it is called where it was found: a date,
/// `true`, the name of a scheme, a number of up to three digits.
fn is_ordinary(text: &str) -> bool {
    let text = text.trim();
    let is_a_word = matches!(text, "true" | "false" | "null") || is_scheme(text);
    let is_short = text.len() <= 3 && text.chars().all(|c| c.is_ascii_digit());
    is_a_word || is_short || is_a_date(text)
}

/// Whether `piece`, which was taken out of `text`, starts inside a date of it: what is after the
/// first `:` of `2026-05-01T10:00:00Z` is in any other date too.
fn is_of_a_date(piece: &str, text: &str) -> bool {
    let dates: Vec<Range<usize>> = DATES.find_iter(text).map(|one| one.range()).collect();
    let is_in = |at: usize| {
        let mut dates = dates.iter();
        dates.any(|date| date.contains(&at) && (at > date.start || at + piece.len() <= date.end))
    };
    let mut places = text.match_indices(piece).map(|(at, _)| at).peekable();
    !piece.is_empty() && places.peek().is_some() && places.all(is_in)
}

#[derive(Clone)]
struct Asked {
    /// In the program's environment: `API_TOKEN`.
    name: String,
    /// What it was called where it was found.
    called: String,
    of: Of,
    /// Some place that had it says that it is a secret anywhere, and not only the name of a field.
    is_sure: bool,
}

#[derive(Clone)]
enum Of {
    /// A variable of the environment that it is sent in.
    Variable(String),
    /// One that was written there.
    Written(Secret),
    /// None: what is made up each time, which goes through all that a secret does.
    MadeUp,
}

/// The secrets of all the requests of a program, by what they say: where one has a secret and
/// nothing says that it is one, another can tell. No `Debug`.
#[derive(Clone, Default)]
pub(super) struct Known {
    /// The variables that some request uses as a secret.
    pub variables: BTreeSet<String>,
    all: Vec<KnownOne>,
    /// The same, by their place in `all`.
    found: KnownSecrets,
}

#[derive(Clone)]
struct KnownOne {
    called: String,
    of: Of,
    says: Secret,
}

/// How long one is that is not in the name of a server by chance, as `test` is.
const NOT_BY_CHANCE: usize = 8;

/// Whether `secret` can be looked for anywhere: a short one, or a word, is there by chance.
fn can_be_looked_for(secret: &str) -> bool {
    let is_a_word = secret.chars().all(char::is_alphabetic);
    secret.len() >= if is_a_word { 12 } else { 6 }
}

impl Known {
    fn add(&mut self, called: &str, of: Of, says: &str) {
        if is_ordinary(says) || self.of(says).is_some() {
            return;
        }
        self.found.add(&self.all.len().to_string(), says);
        self.all.push(KnownOne {
            called: called.to_owned(),
            of,
            says: Secret::new(says),
        });
    }

    fn of(&self, says: &str) -> Option<&KnownOne> {
        self.all.iter().find(|one| one.says.expose() == says)
    }

    /// Where `text` has one, and which.
    fn places_in(&self, text: &str) -> Vec<(Range<usize>, &KnownOne)> {
        let found = self.found.places(text).into_iter();
        let one = |Found { name, at, .. }| Some((at, self.all.get(name.parse::<usize>().ok()?)?));
        found.filter_map(one).collect()
    }

    /// `text`, which is only to be read, without them nor what may be one by its shape.
    pub fn out_of(&self, text: &str) -> String {
        let known = self.found.places(text).into_iter();
        replaced(text, &in_order(known.chain(by_shape(text)).collect()), "…")
    }

    /// What the ones that are in the name of the server `to` are called. A word of its name can be
    /// a short one by chance.
    pub fn in_server(&self, to: &str) -> Vec<String> {
        let places = self.places_in(to).into_iter();
        let long = places.filter(|(at, _)| at.len() >= NOT_BY_CHANCE);
        long.map(|(_, one)| one.called.clone()).collect()
    }
}

/// What says something in an address, and is encoded where it is only a letter.
const RESERVED: &str = "/?:@&=+$,;";

/// What a text of the program is, and so how a secret is written in it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Text,
    /// It starts with its server, which is told.
    Address,
    Form,
    Json,
}

impl Kind {
    /// What `written`, a piece of one, says, whether it is written as inside a string of a JSON,
    /// and how it is encoded.
    fn read(self, written: &str) -> (String, bool, Encoded) {
        let as_it_is = || (written.to_owned(), false, Encoded::No);
        let decoded = |written: &str, encoded| {
            let pair = format!("a={}", written.replace('&', "%26"));
            let says = url::form_urlencoded::parse(pair.as_bytes()).next();
            match says {
                // What is not a text is left as it is.
                Some((_, says)) if !says.contains('\u{fffd}') => {
                    (says.into_owned(), false, encoded)
                }
                Some(_) | None => as_it_is(),
            }
        };
        let in_json = || serde_json::from_str::<String>(&format!("\"{written}\"")).ok();
        match self {
            Self::Address => {
                let (says, in_json, encoded) =
                    decoded(&written.replace('+', "%2B"), Encoded::InAddress);
                let is_in = |text: &str, letter: char| text.matches(letter).count();
                let mut stay = RESERVED
                    .chars()
                    .filter(|one| written.contains(*one))
                    .peekable();
                if stay.peek().is_none() || matches!(encoded, Encoded::No) {
                    (says, in_json, encoded)
                } else if stay
                    .clone()
                    .any(|one| is_in(&says, one) != is_in(written, one))
                {
                    // Both as it is and encoded: nothing writes it so again.
                    as_it_is()
                } else {
                    (says, in_json, Encoded::InAddressBut(stay.collect()))
                }
            }
            Self::Form => decoded(written, Encoded::InForm),
            Self::Json => in_json().map_or_else(as_it_is, |says| (says, true, Encoded::No)),
            Self::Text => {
                let is_written_so = |says: &String| {
                    let again = serde_json::to_string(says).unwrap_or_default();
                    says != written && again == format!("\"{written}\"")
                };
                let says = in_json().filter(is_written_so);
                says.map_or_else(as_it_is, |says| (says, true, Encoded::No))
            }
        }
    }
}

/// A secret where it goes.
struct Placed {
    /// In the program's environment.
    name: String,
    /// It is inside a string of a JSON.
    in_json: bool,
    encoded: Encoded,
}

/// How what is where a secret goes is encoded.
#[derive(Clone)]
enum Encoded {
    No,
    InAddress,
    /// But for these letters, that say something there: a `/` is another folder of a path.
    InAddressBut(String),
    /// A space is a `+`.
    InForm,
}

enum Stretch<'a> {
    Text(&'a str),
    Secret(Placed),
}

impl SecretWords {
    pub fn new(known: Known) -> Self {
        // Its keys are the system's, at random, and each is another.
        let random = || RandomState::new().build_hasher().finish();
        Self {
            start: format!("k6x{:016x}{:016x}x", random(), random()),
            asked: Vec::new(),
            known,
            place: Place::Credential,
        }
    }

    /// What is a secret anywhere in the program.
    pub fn known(&self) -> &Known {
        &self.known
    }

    /// What the person has to give to the program, by its name there.
    pub fn names(&self) -> Vec<String> {
        let secrets = self.asked.iter().filter(|asked| match asked.of {
            Of::Variable(_) | Of::Written(_) => true,
            Of::MadeUp => false,
        });
        secrets.map(|asked| asked.name.clone()).collect()
    }

    /// A variable for what `javascript`, which gives a text, makes up. It is no secret.
    pub fn made_up(&mut self, javascript: String) -> String {
        self.asked.push(Asked {
            name: javascript,
            called: String::new(),
            of: Of::MadeUp,
            is_sure: false,
        });
        format!("{{{{{}.{}}}}}", self.start, self.asked.len() - 1)
    }

    /// The word of the variable `name`.
    pub fn variable(&mut self, name: &str) -> String {
        let at = self.taken_variable(name);
        self.word(&at.to_string())
    }

    /// Where the variable `name` is among what is asked.
    fn taken_variable(&mut self, name: &str) -> usize {
        let is_it = |asked: &Asked| matches!(&asked.of, Of::Variable(own) if own == name);
        match self.asked.iter().position(is_it) {
            Some(at) => at,
            None => self.ask(name, Of::Variable(name.to_owned())),
        }
    }

    fn word(&self, says: &str) -> String {
        // A `!` is encoded wherever anything is, and a `~` only in a form: that says where it
        // ended up.
        format!("{}!~{says}!", self.start)
    }

    /// What `{{name}}` is worth, when it is one of the secrets that were written.
    pub fn worth(&self, name: &str) -> Option<String> {
        let says = name.strip_prefix(self.start.as_str())?.strip_prefix('.')?;
        Some(self.word(says))
    }

    /// Puts its words in a body whose text has no variables: what is left there of the secrets
    /// that were taken out would go as it is written.
    pub fn put_in(&self, body: &mut Body) {
        let (Body::Json(content) | Body::Xml(content) | Body::Text(content)) = body else {
            return;
        };
        let Content::Text {
            text: now,
            variables: false,
        } = content
        else {
            return;
        };
        for at in 0..self.asked.len() {
            for says in [at.to_string(), format!("{at}j")] {
                let from = format!("{{{{{}.{says}}}}}", self.start);
                *now = now.replace(&from, &self.word(&says));
            }
        }
    }

    fn ask(&mut self, called: &str, of: Of) -> usize {
        let name = self.new_name(called);
        let called = called.to_owned();
        let is_sure = self.place.is_sure(&called);
        self.asked.push(Asked {
            name,
            called,
            of,
            is_sure,
        });
        self.asked.len() - 1
    }

    /// A name for what is called `called` that the environment of any system can have.
    fn new_name(&self, called: &str) -> String {
        // A token can be pasted as a name.
        let is_told = by_shape(called).next().is_none();
        let letters: String = called
            .chars()
            .filter(|_| is_told)
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_uppercase()
                } else {
                    '_'
                }
            })
            .collect();
        let words: Vec<&str> = letters.split('_').filter(|word| !word.is_empty()).collect();
        let mut own = words.join("_");
        own.truncate(LONGEST_NAME);
        let own = match own.as_str() {
            "" => "SECRET",
            own => own.strip_prefix(START).unwrap_or(own),
        };
        let name = format!("{START}{own}");
        let is_taken = |name: &str| self.asked.iter().any(|asked| asked.name == name);
        let mut free = name.clone();
        let mut number = 2;
        while is_taken(&free) {
            free = format!("{name}_{number}");
            number += 1;
        }
        free
    }

    /// The variable that has `secret`, called `called`: the same one each time that it is written.
    fn written(&mut self, called: &str, secret: &str, in_json: bool) -> String {
        let at = self.taken(called, secret);
        let json = if in_json { "j" } else { "" };
        format!("{{{{{}.{at}{json}}}}}", self.start)
    }

    /// Where `secret` is among what is asked.
    fn taken(&mut self, called: &str, secret: &str) -> usize {
        let is_it = |asked: &Asked| matches!(&asked.of, Of::Written(own) if own.expose() == secret);
        match self.asked.iter().position(is_it) {
            Some(at) => {
                self.asked[at].is_sure |= self.place.is_sure(called);
                at
            }
            None => self.ask(called, Of::Written(Secret::new(secret))),
        }
    }

    /// All that is not a variable of `value`, as one secret.
    fn around(&mut self, called: &str, value: &str, in_json: bool) -> String {
        around_variables(value, |text| {
            if text.trim().is_empty() || is_scheme(text.trim()) {
                return text.to_owned();
            }
            // What it says, and not how it is written there.
            let says: Option<String> = in_json
                .then(|| serde_json::from_str(&format!("\"{text}\"")).ok())
                .flatten();
            match says {
                Some(says) => self.written(called, &says, true),
                None => self.written(called, text, false),
            }
        })
    }

    /// `text` with a variable in each of the places `found`. In a document the quotes stay: it is
    /// the same one once the variable is replaced. Anywhere else they are of the secret.
    fn cut(&mut self, text: &str, found: Vec<Found>, is_document: bool) -> String {
        let mut now = String::with_capacity(text.len());
        let mut from = 0;
        for Found { name, at, .. } in in_order(found) {
            now.push_str(&text[from..at.start]);
            from = at.end;
            let place = &text[at];
            let quote = ['"', '\''].into_iter().find(|quote| {
                is_document
                    && place.len() > 1
                    && place.starts_with(*quote)
                    && place.ends_with(*quote)
            });
            match quote {
                Some(quote) => {
                    let inside = &place[1..place.len() - 1];
                    now.push(quote);
                    now.push_str(&self.around(&name, inside, quote == '"'));
                    now.push(quote);
                }
                None => now.push_str(&self.around(&name, place, false)),
            }
        }
        now.push_str(&text[from..]);
        now
    }

    /// A name: a token is pasted there by mistake, and sent. No name has variables: it is the
    /// word itself.
    fn name(&mut self, name: &str) -> String {
        if by_shape(name).next().is_some() {
            let at = self.taken("", name);
            self.word(&at.to_string())
        } else {
            name.to_owned()
        }
    }

    /// The value of what is called `name`: a header, a parameter or a field.
    fn value(&mut self, name: &str, value: &str) -> String {
        let found = places_in_value(name, value);
        if found.is_empty() && value.contains("://") {
            // Where somebody comes from: `Referer: https://a/?token=…`.
            let place = std::mem::replace(&mut self.place, Place::Named);
            let now = self.address(value);
            self.place = place;
            return now;
        }
        self.cut(value, found, is_document(value))
    }

    /// A password, a token or the value of a key: secret whatever it looks like.
    fn credential(&mut self, called: &str, value: &str) -> String {
        let written = self.around(called, value, false);
        if value.is_empty() || variables_in(&written).0 > 0 {
            return written;
        }
        // The word that is before a credential, as if it was one.
        self.written(called, value, false)
    }

    /// Leaves a variable in the place of each secret that is written in `parts`.
    pub fn take_out(&mut self, parts: &mut Parts) {
        self.place = Place::Named;
        parts.address = self.address(&parts.address);
        self.rows(&mut parts.headers);
        self.place = Place::Credential;
        self.auth(&mut parts.auth);
        self.place = Place::Data;
        for (name, value) in &mut parts.path {
            *value = self.value(name, value);
        }
        if let Some(body) = &mut parts.body {
            self.body(body);
        }
        self.place = Place::Credential;
    }

    /// An address, with its query as it is written.
    fn address(&mut self, address: &str) -> String {
        let (whole, after) = address.split_at(address.find('#').unwrap_or(address.len()));
        let (path, query) = whole.split_at(whole.find('?').unwrap_or(whole.len()));
        let mut now = self.cut(path, in_address(path), false);
        for (at, piece) in parameters(query).into_iter().enumerate() {
            let (part, sign) = match piece.strip_suffix('&') {
                Some(part) => (part, "&"),
                None => (piece, ""),
            };
            now.push_str(&if at == 0 {
                part.to_owned()
            } else {
                self.parameter(part)
            });
            now.push_str(sign);
        }
        now + &self.cut(after, places_in_text(after), false)
    }

    /// `name=value` of a query, as it is written.
    fn parameter(&mut self, part: &str) -> String {
        let Some((name, value)) = url::form_urlencoded::parse(part.as_bytes()).next() else {
            return part.to_owned();
        };
        let (written_name, written_value) = part.split_once('=').unwrap_or((part, ""));
        let has_value = part.contains('=');
        let now_name = self.name(&name);
        let now_value = self.value(&name, &value);
        let mut now = if now_name == name {
            written_name.to_owned()
        } else {
            encoded_in_path(&now_name)
        };
        if has_value {
            now.push('=');
            if now_value == value {
                now.push_str(written_value);
            } else {
                now.push_str(&around_variables(&now_value, encoded_in_path));
            }
        }
        now
    }

    fn rows(&mut self, rows: &mut [Row]) {
        for Row { name, value, .. } in rows {
            if let Some(value) = value {
                *value = self.value(name, value);
            }
            *name = self.name(name);
        }
    }

    fn auth(&mut self, auth: &mut Auth) {
        match auth {
            Auth::None => {}
            Auth::Basic { username, password } => {
                *username = if password.is_empty() {
                    // Some services have their key as the user.
                    self.credential("username", username)
                } else {
                    self.name(username)
                };
                *password = self.credential("password", password);
            }
            Auth::Bearer { token } => *token = self.credential("token", token),
            Auth::ApiKey { name, value, .. } => {
                *value = self.credential(name, value);
                *name = self.name(name);
            }
            Auth::Aws {
                access_key,
                secret_key,
                session_token,
                region: _,
                service: _,
            } => {
                *access_key = self.credential("access_key", access_key);
                *secret_key = self.credential("secret_key", secret_key);
                if let Some(token) = session_token {
                    *token = self.credential("session_token", token);
                }
            }
        }
    }

    /// A file that it names stays: what is in it is not in the program.
    fn body(&mut self, body: &mut Body) {
        match body {
            Body::Json(content) | Body::Xml(content) | Body::Text(content) => match content {
                Content::Text { text, .. } => *text = self.cut(text, places_in_text(text), true),
                Content::File { .. } => {}
            },
            Body::Form { fields } => self.rows(fields),
            Body::Multipart { parts } => {
                for part in parts {
                    if let Some(value) = &mut part.value {
                        let by_name = self.value(&part.name, value);
                        *value = if by_name == *value {
                            self.cut(value, places_in_text(value), true)
                        } else {
                            by_name
                        };
                    }
                    part.name = self.name(&part.name);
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
                match document {
                    GraphQlDocument::Query { query } => {
                        said.add_of_graphql(query);
                        let mut found = places_in_query_with(query, &said);
                        for Found { at, .. } in &mut found {
                            // Of a text of several lines, without all of its quotes.
                            let whole = &query[at.clone()];
                            if whole.len() >= 6
                                && whole.starts_with("\"\"\"")
                                && whole.ends_with("\"\"\"")
                            {
                                *at = at.start + 3..at.end - 3;
                            }
                        }
                        *query = self.cut(query, found, true);
                    }
                    GraphQlDocument::File { .. } => {}
                }
                if let Some(text) = query_variables {
                    *text = self.cut(text, places_in_text_with(text, &said), true);
                }
            }
        }
    }

    /// `text` and the words that it has.
    fn stretches<'a>(&self, text: &'a str) -> Vec<Stretch<'a>> {
        let mut all = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find(self.start.as_str()) {
            let Some((placed, after)) = self.placed(&rest[at + self.start.len()..]) else {
                break;
            };
            if at > 0 {
                all.push(Stretch::Text(&rest[..at]));
            }
            all.push(Stretch::Secret(placed));
            rest = after;
        }
        if !rest.is_empty() || all.is_empty() {
            all.push(Stretch::Text(rest));
        }
        all
    }

    fn placed<'a>(&self, text: &'a str) -> Option<(Placed, &'a str)> {
        let all = [
            ("!~", "!", Encoded::No),
            ("%21~", "%21", Encoded::InAddress),
            ("%21%7E", "%21", Encoded::InForm),
        ];
        let is_it = |(start, ..): &(&str, &str, Encoded)| text.starts_with(start);
        let (start, end, encoded) = all.into_iter().find(is_it)?;
        let (says, after) = text[start.len()..].split_once(end)?;
        let number = says.strip_suffix('j');
        let asked = self
            .asked
            .get(number.unwrap_or(says).parse::<usize>().ok()?)?;
        let placed = Placed {
            name: asked.name.clone(),
            in_json: number.is_some(),
            encoded,
        };
        Some((placed, after))
    }

    /// `text`, which has no words, with the secrets that are known in the places where nothing
    /// said that they were one. `path` is what of it is the path of an address: what is before it is
    /// its server.
    fn known_in<'a>(&mut self, text: &'a str, kind: Kind, path: Range<usize>) -> Vec<Stretch<'a>> {
        let server = path.start;
        let places = self.known.places_in(&text[server..]).into_iter();
        // `/admin` is where it goes, also when somebody has it as a password: with another
        // password it would go to another place.
        let by_chance =
            |at: &Range<usize>| path.contains(&at.start) && !can_be_looked_for(&text[at.clone()]);
        // The `/` after the server stays, whatever has it: with `abc` in its place, it would all go
        // to `https://a.testabc`.
        let is_after_server = kind == Kind::Address && server > 0;
        let from = server + usize::from(is_after_server);
        let places: Vec<(Range<usize>, KnownOne)> = places
            .map(|(at, one)| ((server + at.start).max(from)..server + at.end, one.clone()))
            .filter(|(at, _)| !at.is_empty() && !by_chance(at))
            .collect();
        let mut all = Vec::new();
        let mut from = 0;
        for (at, one) in places {
            if at.start > from {
                all.push(Stretch::Text(&text[from..at.start]));
            }
            from = at.end;
            let (says, in_json, encoded) = kind.read(&text[at]);
            // It can be there in another way, as in base64: then it is asked for as it is there.
            let asked = match self.known.of(&says).cloned() {
                Some(KnownOne {
                    of: Of::Variable(name),
                    ..
                }) => self.taken_variable(&name),
                Some(KnownOne { called, .. }) => self.taken(&called, &says),
                None => self.taken(&one.called, &says),
            };
            all.push(Stretch::Secret(Placed {
                name: self.asked[asked].name.clone(),
                in_json,
                encoded,
            }));
        }
        if from < text.len() || all.is_empty() {
            all.push(Stretch::Text(&text[from..]));
        }
        all
    }

    /// Whether a secret of `text` has more than one line.
    pub fn has_one_of_lines(&self, text: &str) -> bool {
        let places = self.known.places_in(text);
        places.into_iter().any(|(at, _)| text[at].contains('\n'))
    }

    /// `text` as JavaScript writes it, with each secret read by its name.
    pub fn in_javascript(&mut self, text: &str, kind: Kind) -> String {
        let mut stretches = Vec::new();
        let mut in_path = kind == Kind::Address;
        for (at, stretch) in self.stretches(text).into_iter().enumerate() {
            match stretch {
                Stretch::Text(text) => {
                    let start = if at == 0 && in_path {
                        let after = text.find("://").map_or(0, |at| at + 3);
                        text[after..].find('/').map_or(text.len(), |at| after + at)
                    } else {
                        0
                    };
                    let query = text[start..].find('?').map(|at| start + at);
                    let end = if in_path {
                        query.unwrap_or(text.len())
                    } else {
                        start
                    };
                    in_path &= query.is_none();
                    stretches.extend(self.known_in(text, kind, start..end));
                }
                secret @ Stretch::Secret(_) => stretches.push(secret),
            }
        }
        let one = |stretch: Stretch<'_>| match stretch {
            Stretch::Text(text) => quoted(text, Quotes::JavaScript),
            Stretch::Secret(Placed {
                name,
                in_json,
                encoded,
            }) => {
                let mut written = name;
                if in_json {
                    written = format!("JSON.stringify({written}).slice(1, -1)");
                }
                match encoded {
                    Encoded::No => written,
                    Encoded::InAddress => format!("encodeURIComponent({written})"),
                    Encoded::InAddressBut(letters) => {
                        let mut now = format!("encodeURIComponent({written})");
                        for letter in letters.chars() {
                            let code = u32::from(letter);
                            now.push_str(&format!(".replace(/%{code:02X}/g, \"{letter}\")"));
                        }
                        now
                    }
                    Encoded::InForm => {
                        // The letters that a form encodes and it does not.
                        let others = "replace(/[!'()~]/g, escape)";
                        format!("encodeURIComponent({written}).replace(/%20/g, \"+\").{others}")
                    }
                }
            }
        };
        let all: Vec<String> = stretches.into_iter().map(one).collect();
        all.join(" + ")
    }
}

/// A secret, by what it is called where it was found.
type Called = (String, Secret);

/// One that is written, by what it is called there, and whether it is one in any other place too.
type Written = (String, Secret, bool);

/// What is written as a secret in `each`, which is left without it.
fn written_in(each: &mut [Parts]) -> Vec<Written> {
    let mut words = SecretWords::new(Known::default());
    for parts in each {
        words.take_out(parts);
    }
    let one = |asked: Asked| match asked.of {
        Of::Written(says) => Some((asked.called, says, asked.is_sure)),
        Of::Variable(_) | Of::MadeUp => None,
    };
    words.asked.into_iter().filter_map(one).collect()
}

/// The ones that are a secret anywhere, and of the others what can be nothing else.
fn sure_of(all: Vec<Written>) -> (Vec<Called>, Vec<Called>) {
    let (mut sure, mut others) = (Vec::new(), Vec::new());
    for (called, says, is_sure) in all {
        if is_sure {
            sure.push((called, says));
        } else {
            let certain = certain_however_written(says.expose()).into_iter();
            others.extend(certain.map(|one| (called.clone(), Secret::new(one))));
        }
    }
    (sure, others)
}

/// The secrets of `text`, which is written for people: only what can be nothing else. After `Auth:`
/// there can be the name of a header, a path or a variable.
fn said_in(text: &str) -> Vec<Called> {
    let mut own = String::new();
    around_variables(text, |text| {
        own.push_str(text);
        own.push(' ');
        String::new()
    });
    let mut all = Vec::new();
    for Found { name, at, .. } in places_in_text(&own) {
        let secrets = certain_in(own[at].trim_matches(['"', '\''])).into_iter();
        all.extend(secrets.map(|one| (name.clone(), Secret::new(one))));
    }
    all
}

/// The same as [`certain_in`], also of what `text` says once it is undone: `hunter&amp;2xy`.
fn certain_however_written(text: &str) -> BTreeSet<String> {
    let all = readings(text).into_iter();
    // What was not written so says any letters once undone.
    let is_text = |one: &String| !one.chars().any(|c| c.is_control() && !c.is_whitespace());
    let all = all.filter(|one| one == text || is_text(one));
    all.flat_map(|one| certain_in(&one)).collect()
}

/// What of `text`, that may be a secret, can be nothing else.
fn certain_in(text: &str) -> Vec<String> {
    let is_all = |one: Found| one.name.is_empty() && one.at.len() == text.len();
    if by_shape(text).any(is_all) {
        return vec![text.to_owned()];
    }
    let pieces = pieces(text).into_iter().chain([text.to_owned()]);
    pieces.filter(|piece| is_nothing_else(piece)).collect()
}

/// Whether `word` is a secret wherever it is written, and no path, name, number or date. The
/// digits of a name end its words, as in `address_line_1` and `OAuth2Client`; in `hunter2xyz`
/// they are inside.
fn is_nothing_else(word: &str) -> bool {
    if word.contains(['/', '\\']) || word.contains(char::is_whitespace) || !is_only_a_secret(word) {
        return false;
    }
    let letters: Vec<char> = word.chars().collect();
    // A variable of a shell starts with a `$`.
    let has_a_sign = letters[1..].iter().any(|c| "!$^~#".contains(*c))
        && letters.iter().any(char::is_ascii_digit);
    let mut after_digits = letters
        .windows(2)
        .enumerate()
        .filter(|(_, two)| two[0].is_ascii_digit() && two[1].is_alphabetic());
    let is_inside = |(at, two): (usize, &[char])| {
        let mut before = letters[..at].iter().rev();
        let before = before.find(|c| !c.is_ascii_digit());
        two[1].is_lowercase() && before.is_some_and(|c| c.is_alphabetic())
    };
    has_a_sign || after_digits.clone().count() > 1 || after_digits.any(is_inside)
}

/// What is a secret in some of `all`, in the environment, whose variables are worth what `texts`
/// has, or in what is `saved` and nobody sends: what one shows is no secret for another. A request
/// that cannot be sent counts too.
pub(super) fn known_in_all(all: Vec<Parts>, saved: &Saved, texts: &Texts) -> Known {
    let mut each: Vec<Parts> = all.into_iter().flat_map(one_by_one).collect();
    let (written, fields) = sure_of(written_in(&mut each));
    let mut beside: Vec<Parts> = saved.parts().into_iter().flat_map(one_by_one).collect();
    let (mut others, of_others) = sure_of(written_in(&mut beside));
    // Nobody sends it: a word would be taken out of where it is by chance.
    others.retain(|(_, says)| can_be_looked_for(says.expose()));
    others.extend(fields.into_iter().chain(of_others));
    others.extend(saved.texts().iter().flat_map(|text| said_in(text)));
    let (fields, may_be): (Vec<_>, Vec<_>) = texts
        .may_be
        .iter()
        .partition(|(name, _)| is_name_of_a_field(name));
    for (name, says) in fields {
        let certain = certain_in(says.expose()).into_iter();
        others.extend(certain.map(|one| (name.clone(), Secret::new(one))));
    }
    each.append(&mut beside);
    each.retain(has_variables);

    // One that is worth nothing has no secret, and k6 would not start without it.
    let told = texts.told.iter().filter(|(_, worth)| !worth.is_empty());
    let told: BTreeMap<String, String> = told.map(|(a, b)| (a.clone(), b.clone())).collect();
    let mut said = BTreeSet::new();
    for (_, says) in written.iter().chain(may_be.iter().copied()).chain(&others) {
        said.extend(said_by(says.expose()));
    }
    let is_told = |name: &&String| told.contains_key(*name);
    let mut secret: BTreeSet<String> = saved.secret_names().filter(is_told).cloned().collect();
    loop {
        let before = secret.len();
        for parts in &each {
            // What is wrong with it is told when its request is written.
            let _ = find_used(
                parts,
                |name| told.get(name).cloned(),
                secret_anywhere,
                &mut secret,
            );
        }
        for worth in secret.iter().filter_map(|name| told.get(name)) {
            said.extend(said_by(worth));
        }
        // Another variable can say the same.
        let same = told.iter().filter(|(_, own)| said.contains(*own));
        let same: Vec<String> = same.map(|(name, _)| name.clone()).collect();
        secret.extend(same);
        if secret.len() == before {
            break;
        }
    }
    let mut known = Known::default();
    for (called, says) in &written {
        known.add(called, Of::Written(says.clone()), says.expose());
    }
    let of_told = secret
        .iter()
        .filter_map(|name| Some((name, told.get(name)?.as_str())));
    let of_others = may_be.iter().map(|(name, says)| (name, says.expose()));
    let of_variables: Vec<(&String, &str)> = of_others.chain(of_told).collect();
    for (name, says) in &of_variables {
        known.add(name, Of::Variable((*name).clone()), says);
    }
    // One is written in a place as that place needs it, and in another as that one does.
    let of_written = written.iter().map(|(called, says)| (called, says.expose()));
    for (called, says) in of_written.chain(of_variables) {
        for also in said_by(says) {
            known.add(called, Of::Written(Secret::new(&*also)), &also);
        }
    }
    for (called, says) in &others {
        for also in said_by(says.expose()) {
            if can_be_looked_for(&also) {
                known.add(called, Of::Written(Secret::new(&*also)), &also);
            }
        }
    }
    known.variables = secret;
    known
}

/// All that `secret` can be read as, and the secrets that it has with something around them: who
/// logs in, a scheme, an address, other fields.
fn said_by(secret: &str) -> BTreeSet<String> {
    if is_ordinary(secret) {
        return BTreeSet::new();
    }
    let mut all = BTreeSet::from([secret.to_owned(), secret.replace("\r\n", "\n")]);
    let mut left = readings_but_dates(secret);
    while let Some(text) = left.pop() {
        // What is undone of what was not written so is no text, or a number of any other thing.
        let is_text = !text.chars().any(|c| c.is_control() && !c.is_whitespace());
        let is_short = text.len() < 6 && text.chars().all(|c| c.is_ascii_digit());
        if !is_text || is_short || text.len() < 4 || all.contains(&text) && text != secret {
            continue;
        }
        for piece in pieces(&text) {
            // Each one is shorter.
            if piece.len() < text.len() {
                left.extend(readings_but_dates(&piece));
            }
        }
        all.insert(text);
    }
    all
}

/// All that `text` can be read as, but for a date and what is left of one.
fn readings_but_dates(text: &str) -> Vec<String> {
    let all = readings(text);
    let is_left = |one: &&String| {
        !is_a_date(one)
            && !all
                .iter()
                .any(|from| from != *one && is_of_a_date(one, from))
    };
    all.iter().filter(is_left).cloned().collect()
}

/// The secrets that `text`, which is one, has inside.
fn pieces(text: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    if let Some((scheme, rest)) = text.split_once(' ')
        && is_scheme(scheme)
    {
        all.push(rest.to_owned());
    }
    let found = places_in_text(text).into_iter().chain(in_address(text));
    all.extend(found.map(|one| text[one.at].trim_matches(['"', '\'']).to_owned()));
    let ends = |c: char| c.is_whitespace() || "\"'`,;<>{}[]()|&?".contains(c);
    for word in text.split(ends).filter(|word| !word.contains("://")) {
        let after = |sign| word.split_once(sign).map(|(_, value)| value);
        let words = [Some(word), after('='), after(':')].into_iter().flatten();
        // Without its `\`, one of the letters of a JSON is too short to be one: `\u0022`.
        let words = words.map(|word| word.trim_matches(['.', ':', '!', '*', '\\']));
        all.extend(
            words
                .filter(|word| is_only_a_secret(word))
                .map(str::to_owned),
        );
    }
    all.retain(|piece| !is_of_a_date(piece, text));
    all
}

/// Whether `word`, which is beside a secret, is one and not what is said of it.
fn is_only_a_secret(word: &str) -> bool {
    let has = |is: fn(char) -> bool| word.chars().any(is);
    let is_long = word.len() >= 20;
    // `v1/orders` and `api2.a.test` are places.
    let is_a_place = word.contains(['/', '.'])
        && !(is_long && has(|c| c.is_ascii_uppercase()) && has(|c| c.is_ascii_lowercase()));
    let is_odd = has(|c| c.is_ascii_digit()) || has(|c| "!#$%^*+~\\".contains(c));
    // A name can go before it.
    let when = [Some(word), word.split_once(['=', ':']).map(|(_, own)| own)];
    let mut when = when.into_iter().flatten();
    let is_when = when.any(|word| is_a_date(word) || HOW_LONG.is_match(word));
    word.len() >= 6 && !is_when && !is_a_place && has(char::is_alphabetic) && is_odd
}

/// Whether it leaves something to a variable, or it is not known.
fn has_variables(parts: &Parts) -> bool {
    let has = Cell::new(false);
    let read = parts.with(|_| {
        has.set(true);
        None
    });
    has.get() || read.is_err()
}

/// Each thing that `parts` has, alone: what is wrong with one does not hide the others.
fn one_by_one(mut parts: Parts) -> Vec<Parts> {
    // Nothing is known of what is made up, as of a variable that nothing gives.
    parts.made_up(|_| "{{made-up.when-sent}}".to_owned());
    let nothing = || Parts {
        address: String::new(),
        path: BTreeMap::new(),
        headers: Vec::new(),
        auth: Auth::None,
        body: None,
    };
    let mut all = vec![
        Parts {
            address: parts.address,
            ..nothing()
        },
        Parts {
            auth: parts.auth,
            ..nothing()
        },
        Parts {
            body: parts.body,
            ..nothing()
        },
    ];
    all.extend(parts.path.into_iter().map(|one| Parts {
        path: BTreeMap::from([one]),
        ..nothing()
    }));
    all.extend(parts.headers.into_iter().map(|one| Parts {
        headers: vec![one],
        ..nothing()
    }));
    all
}

/// The variables of `parts` that are used where a secret goes, or that with the rest of a text make
/// one: whatever they are called, what they are worth is not told. `told` gives what the others are
/// worth, and `known` has the ones that are secret already. The error has the names of what is
/// still secret and is of no variable.
pub(super) fn used_as_secrets(
    parts: &Parts,
    told: impl Fn(&str) -> Option<String>,
    known: &BTreeSet<String>,
) -> Result<BTreeSet<String>, NotWritten> {
    let mut secret = known.clone();
    find_used(parts, told, secret_in_it, &mut secret)?;
    let own = RefCell::new(BTreeSet::new());
    parts.with(|name| {
        own.borrow_mut().insert(name.to_owned());
        None
    })?;
    secret.retain(|name| own.borrow().contains(name));
    Ok(secret)
}

/// What was found to be secret, each with whether it is in any other place too, and the names of
/// all.
type Taken = (Vec<(String, bool)>, Vec<String>);

/// In a request, by itself.
fn secret_in_it(parts: &Parts) -> Taken {
    let hiding = seen_by_hiding(parts);
    let taken = hiding.taken().iter().map(|text| (text.clone(), true));
    (taken.collect(), hiding.hidden)
}

/// For all of the others.
fn secret_anywhere(parts: &Parts) -> Taken {
    let written = written_in(&mut [parts.clone()]).into_iter();
    let taken = written.map(|(_, says, is_sure)| (says.expose().to_owned(), is_sure));
    (taken.collect(), Vec::new())
}

/// Adds them to `secret`, also the ones that were found before an error. `look` finds what is
/// secret once they are worth something.
fn find_used(
    parts: &Parts,
    told: impl Fn(&str) -> Option<String>,
    look: impl Fn(&Parts) -> Taken,
    secret: &mut BTreeSet<String>,
) -> Result<(), NotWritten> {
    loop {
        let before = secret.len();
        // By the place that each one has, and then by what they say once they are there.
        for is_marked in [true, false] {
            let used = RefCell::new(BTreeMap::new());
            let seen = parts.with(|name| {
                let worth = told(name).filter(|_| !secret.contains(name))?;
                let mut used = used.borrow_mut();
                let next = used.len();
                let worth = if is_marked {
                    format!("marked{next}x")
                } else {
                    worth
                };
                Some(used.entry(name.to_owned()).or_insert(worth).clone())
            })?;
            let (taken, names) = look(&seen);
            let is_in = |(name, worth): &(String, String)| {
                let is_certain =
                    || told(name).is_some_and(|own| !certain_however_written(&own).is_empty());
                let mut with = taken.iter().filter(|(text, _)| text.contains(worth));
                !worth.is_empty() && with.any(|(_, is_sure)| *is_sure || is_certain())
            };
            let used = used.into_inner().into_iter();
            secret.extend(used.filter(is_in).map(|(name, _)| name));
            if secret.len() > before {
                break;
            }
            if taken.iter().any(|(_, is_sure)| *is_sure) {
                return Err(NotWritten::Secret { names });
            }
        }
        if secret.len() == before {
            return Ok(());
        }
    }
}

/// `parts` as a copy of one request looks for what may be secret in it (`crate::copied`).
fn seen_by_hiding(parts: &Parts) -> Hiding {
    let mut hiding = Hiding::new("HIDDEN");
    hiding.address(&parts.address);
    for (name, value) in &parts.path {
        hiding.value(name, value);
    }
    hiding.rows(&mut parts.headers.clone());
    hiding.auth(&mut parts.auth.clone());
    if let Some(body) = &parts.body {
        hiding.body(&mut body.clone());
    }
    hiding
}
