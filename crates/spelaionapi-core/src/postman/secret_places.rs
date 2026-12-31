//! The secrets that are written in what is imported. Each one is taken out to a variable, whose
//! secret is written in no file. Kept apart so that a change here needs a person
//! (`.github/CODEOWNERS`).

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use spelaion_files::Secret;

use super::variables::{Names, named_in};
use super::{NewVariable, Worth, text_of};
use crate::collections::{around_variables, variable_names, variables_in};
use crate::har::{Forgotten, more_in_address, more_in_text, more_in_value};
use crate::secrets::{
    DEEPEST, Found, Said, by_shape, in_order, is_scheme, places_in_body_with, places_in_text_with,
    places_in_value_with, places_in_variable, replaced,
};

/// What a file has in the place of a credential. The variables that are there are a secret whether
/// it is sent or not: they are in the files of the environments all the same. No `Debug`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Sensitive {
    /// A password, a token or the value of a key, whatever it is called.
    Credential(String),
    /// A header, a parameter or a field: its name says whether it is one.
    Named { name: String, value: String },
}

impl Sensitive {
    /// An address: who sends it, and the parameters that are written in it.
    pub fn address(url: String) -> Self {
        Self::Named {
            name: String::new(),
            value: url,
        }
    }

    pub fn value(&self) -> &str {
        match self {
            Self::Credential(value) | Self::Named { value, .. } => value,
        }
    }

    /// The same, with its value as `value`.
    pub fn with(&self, value: String) -> Self {
        match self {
            Self::Credential(_) => Self::Credential(value),
            Self::Named { name, .. } => Self::Named {
                name: name.clone(),
                value,
            },
        }
    }
}

/// What `auth`, which is what a program says of who sends something, has in the place of a
/// credential: of the way that is chosen, of the others that are left there, and of those that are
/// off or that are not here.
pub(crate) fn sensitive_in(auth: &Value) -> Vec<Sensitive> {
    let mut found = Vec::new();
    let mut left = vec![auth];
    while let Some(one) = left.pop() {
        let mut fields = Vec::new();
        match one {
            Value::Object(own) => {
                for (name, value) in own {
                    if value.is_object() || value.is_array() {
                        left.push(value);
                    } else {
                        fields.push((name.clone(), text_of(value)));
                    }
                }
            }
            Value::Array(all) => {
                for one in all {
                    match row_of(one) {
                        // What is sent besides when a token is asked for, each with its name.
                        Some((_, Value::Array(more)))
                            if more.iter().all(|one| row_of(one).is_some()) =>
                        {
                            left.extend(one.get("value"));
                        }
                        Some((name, value)) => fields.push((text_of(name), text_of(value))),
                        None => left.push(one),
                    }
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
        found.extend(sensitive_of(fields));
    }
    found
}

/// What `one` is called and its value, when it is a row of a list: a program says `key` and
/// another `name`.
fn row_of(one: &Value) -> Option<(&Value, &Value)> {
    Some((one.get("key").or(one.get("name"))?, one.get("value")?))
}

/// The same, of the fields of one way.
pub(crate) fn sensitive_of(fields: Vec<(String, String)>) -> Vec<Sensitive> {
    let has = |is_it: fn(&str) -> bool| {
        let mut all = fields.iter();
        all.any(|(name, value)| is_it(&name.to_lowercase()) && !value.trim().is_empty())
    };
    let has_password = has(|name| name.contains("password"));
    let has_value = has(|name| name == "value");
    // Where a token is asked for is no secret: it can be the server of all the requests.
    let is_address = |name: &str| {
        let mut ends = ["url", "uri", "endpoint"].into_iter();
        ends.any(|end| name.ends_with(end))
    };
    let one = |(name, value): (String, String)| match name.to_lowercase().as_str() {
        "value" => Some(Sensitive::Credential(value)),
        // What the key is called.
        "key" if has_value => None,
        // Some services have their key as the user, with no password.
        "username" | "httpuser" => (!has_password).then_some(Sensitive::Credential(value)),
        lower if is_address(lower) => Some(Sensitive::address(value)),
        // The name of each of the others says whether it is one.
        _ => Some(Sensitive::Named { name, value }),
    };
    fields.into_iter().filter_map(one).collect()
}

/// The secrets taken out so far. No `Debug`.
#[derive(Default)]
pub(crate) struct TakenOut {
    pub variables: Vec<NewVariable>,
    /// Which of them have a secret, by a number made of it: there can be thousands.
    by_secret: std::collections::HashMap<u64, Vec<usize>>,
    numbers: std::hash::RandomState,
    /// What a browser sent is read with this: no value of a secret is kept then.
    pub forgotten: Option<Forgotten>,
    /// The variables that a credential is left to: what they are worth is a secret, whatever
    /// their name says.
    pub credentials: BTreeSet<String>,
    /// The same, when it is the name of a place that says so: a header, a parameter or a field.
    pub named: BTreeSet<String>,
    /// The names that the document says that are of a secret, whatever they look like.
    pub said: Said,
}

impl TakenOut {
    /// The variable that has `secret`: the same one each time that it is written.
    fn variable(&mut self, names: &mut Names, called: &str, secret: &str) -> String {
        use std::hash::BuildHasher as _;

        if let Some(forgotten) = &mut self.forgotten {
            return forgotten.variable(names, called, secret);
        }
        let is_it = |one: &&NewVariable| match &one.worth {
            Worth::Secret(kept) => kept.expose() == secret,
            Worth::Text(_) | Worth::Asked => false,
        };
        let with_it = self.by_secret.entry(self.numbers.hash_one(secret));
        let with_it = with_it.or_default();
        let mut all = with_it.iter().filter_map(|at| self.variables.get(*at));
        if let Some(there) = all.find(is_it) {
            return format!("{{{{{}}}}}", there.name);
        }
        with_it.push(self.variables.len());
        self.new_one(names, called, Worth::Secret(Secret::new(secret)))
    }

    fn new_one(&mut self, names: &mut Names, called: &str, worth: Worth) -> String {
        let name = names.new_one(if called.is_empty() { "secret" } else { called });
        let written = format!("{{{{{name}}}}}");
        self.variables.push(NewVariable { name, worth });
        written
    }

    /// `text` with a variable in each of the places `found`, and what they have of variables. It
    /// is in so many strings of a JSON, one in another: all that is given is written for them.
    fn cut(&mut self, names: &mut Names, text: &str, found: Vec<Found>, strings: usize) -> String {
        let mut now = String::with_capacity(text.len());
        let mut from = 0;
        for one in in_order(found) {
            let inside = text_around(&text[one.at.clone()], &one, strings, &self.said);
            let Found { name, at, .. } = one;
            now.push_str(&in_strings(&text[from..at.start], strings));
            from = at.end;
            let place = &text[at];
            if let Some((inside, mut found)) = inside {
                if self.forgotten.is_some() {
                    found.extend(more_in_text(&inside));
                }
                let quote = in_strings("\"", strings);
                now.push_str(&quote);
                now.push_str(&self.cut(names, &inside, found, strings + 1));
                now.push_str(&quote);
                continue;
            }
            // The quotes stay: the text is the same once the variable is replaced.
            let quote = ['"', '\''].into_iter().find(|quote| {
                place.len() > 1 && place.starts_with(*quote) && place.ends_with(*quote)
            });
            let inside = quote.map_or(place, |_| &place[1..place.len() - 1]);
            let quote =
                in_strings(&quote.map(String::from).unwrap_or_default(), strings).into_owned();
            now.push_str(&quote);
            now.push_str(&self.around(names, &name, &in_strings(inside, strings)));
            now.push_str(&quote);
        }
        now.push_str(&in_strings(&text[from..], strings));
        now
    }

    /// All that is not a variable of `value`, as one.
    fn around(&mut self, names: &mut Names, called: &str, value: &str) -> String {
        around_variables(value, |text| {
            if text.trim().is_empty() || text == "{{" || is_scheme(text.trim()) {
                text.to_owned()
            } else {
                self.variable(names, called, text)
            }
        })
    }

    /// The value of what is called `name`: a header, a parameter, a field.
    pub fn value(&mut self, names: &mut Names, name: &str, value: &str) -> String {
        let said = &self.said;
        let look = |value: &str| places_in_value_with(name, value, said);
        let (left, mut found) = (left_to(value, look, said), look(value));
        self.named.extend(left);
        if let Some(forgotten) = &mut self.forgotten {
            // All of them are one variable: whoever sends it again pastes them once.
            if name.eq_ignore_ascii_case("cookie") {
                return forgotten.cookies(names, value);
            }
            found.extend(more_in_value(name, value));
        }
        self.cut(names, value, found, 0)
    }

    /// A body, whatever it is.
    pub fn text(&mut self, names: &mut Names, text: &str) -> String {
        let said = &self.said;
        let look = |text: &str| places_in_body_with(text, said);
        let (left, mut found) = (left_to(text, look, said), look(text));
        self.named.extend(left);
        if self.forgotten.is_some() {
            found.extend(more_in_text(text));
        }
        self.cut(names, text, found, 0)
    }

    /// An address without its query.
    pub fn address(&mut self, names: &mut Names, address: &str) -> String {
        let look = |address: &str| by_shape(address).collect();
        let left = left_to(address, look, &self.said);
        self.named.extend(left);
        let mut found: Vec<Found> = look(address);
        if self.forgotten.is_some() {
            found.extend(more_in_address(address));
        }
        self.cut(names, address, found, 0)
    }

    /// A password, a token or the value of a key: secret whatever it looks like. What this gives
    /// always has a variable.
    pub fn credential(&mut self, names: &mut Names, called: &str, value: &str) -> String {
        if value.trim().is_empty() {
            return self.new_one(names, called, Worth::Asked);
        }
        let written = self.around(names, called, value);
        let (variables, _) = variables_in(&written);
        if variables == 0 {
            // The word that is before a credential, as if it was one.
            return self.variable(names, called, value);
        }
        let used = variable_names(&written).into_iter().map(str::to_owned);
        self.credentials.extend(used);
        written
    }

    /// The variables of `one` are a secret, and nothing of it is written.
    pub fn marks(&mut self, one: &Sensitive) {
        match one {
            Sensitive::Credential(value) => {
                let used = variable_names(value).into_iter().map(str::to_owned);
                self.credentials.extend(used);
            }
            Sensitive::Named { name, value } => {
                let said = &self.said;
                let look = |value: &str| places_in_value_with(name, value, said);
                let left = left_to(value, look, said);
                self.named.extend(left);
            }
        }
    }

    /// A password that is empty: a value, and not one that is missing.
    pub fn empty(&mut self, names: &mut Names, called: &str) -> String {
        self.new_one(names, called, Worth::Text(String::new()))
    }
}

/// `text` as it is written in a string of a JSON, that is in another one, so many times.
fn in_strings(text: &str, times: usize) -> Cow<'_, str> {
    let mut now = Cow::Borrowed(text);
    for _ in 0..times {
        let written = serde_json::Value::from(&*now).to_string();
        now = Cow::Owned(written[1..written.len() - 1].to_owned());
    }
    now
}

/// What the string `place`, which is in `strings` others, says and what is secret in that, when
/// it is a text that has it. With nothing, the whole of it is: so is one that is too far in, as
/// each string that it is in can write it twice as long.
fn text_around(
    place: &str,
    found: &Found,
    strings: usize,
    said: &Said,
) -> Option<(String, Vec<Found>)> {
    if !found.is_around || strings >= DEEPEST {
        return None;
    }
    let says: String = serde_json::from_str(place).ok()?;
    let inside = places_in_body_with(&says, said);
    (!inside.is_empty()).then_some((says, inside))
}

/// What a variable is written as to look for the places that are left to one: a number can be
/// anywhere, and its last digits say which one it is.
const MARK: &str = "3141592653";
const DIGITS: usize = 8;

/// The variables that `value`, of the variable `name`, leaves a secret to.
pub(super) fn left_to_variables(name: &str, value: &str) -> BTreeSet<String> {
    let look = |value: &str| places_in_variable(name, value);
    left_to(value, look, &Said::default())
}

/// The variables that are in the places that `look` finds in `text`. It takes one that is left to
/// a variable for no secret: with another thing there, it is found as any other.
fn left_to(text: &str, look: impl Fn(&str) -> Vec<Found>, said: &Said) -> BTreeSet<String> {
    let text = text.replace(MARK, "");
    let names = named_in(&text);
    let mut left = BTreeSet::new();
    if names.is_empty() {
        return left;
    }
    let mut marked = String::with_capacity(text.len());
    let mut from = 0;
    for (n, (at, _)) in names.iter().enumerate() {
        marked.push_str(&text[from..at.start]);
        marked.push_str(&format!("{MARK}{n:0DIGITS$}"));
        from = at.end;
    }
    marked.push_str(&text[from..]);
    let mut places: Vec<(String, Vec<Found>, usize)> = {
        let found = look(&marked);
        vec![(marked, found, 0)]
    };
    while let Some((text, found, strings)) = places.pop() {
        for one in in_order(found) {
            let place = &text[one.at.clone()];
            if let Some((inside, found)) = text_around(place, &one, strings, said) {
                places.push((inside, found, strings + 1));
                continue;
            }
            for (at, _) in place.match_indices(MARK) {
                let which = place.get(at + MARK.len()..at + MARK.len() + DIGITS);
                let which = which.and_then(|which| which.parse::<usize>().ok());
                left.extend(
                    which
                        .and_then(|which| names.get(which))
                        .map(|(_, name)| (*name).to_owned()),
                );
            }
        }
    }
    left
}

/// What a description is laid out with, in Markdown or in HTML, and the name of its tag.
static LAYOUT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[*`]+|</?([A-Za-z][A-Za-z0-9]*)[^<>\n]*>").expect("a regular expression")
});

/// What is before the first word of a line: the marks of a list, of a title or of a string.
static MARKS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^(?:[\s"']|(?:[-+>]|#+)\s)*"#).expect("a regular expression"));

/// What a credential is called, and whose it is: `Invalid token` and `Max tokens` are no names of
/// one.
static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?i:(?:(?:the|your|test|demo|default|admin|user|client|app|login|db|database",
        r"|access|refresh|o?auth2?|api|bearer|sandbox|staging)[ _-]*)*",
        r"(?:password|passwd|passphrase|pass|pwd|secret|token|(?:api|access|private|secret)[ _-]*key",
        r"|contraseña|contrasena|clave)(?:\s*\([^()]*\))?)$",
    ))
    .expect("a regular expression")
});

/// What has letters and digits in the documentation of an API, and is no credential: a type, an
/// algorithm or a version, a time or a size, the parts of a date, and the name of something. No
/// list has them all: these are the ones that are there most.
static NO_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?i:(?:u?int|float|base|hex|bytes|n?(?:var)?char|string|utf|uuid|min|max|e|err|error",
        r"|http|rfc|iso|x|v|uuidv|ipv|o?auth|jwt|md|p|pbkdf|pkcs|aes|rsa|ed|[ehpr]s|sha|hmac(?:sha)?",
        r"|argon|blake|chacha|poly|page|section|version|step|header|param|field)\d+",
        r"(?:url|id|mb\d|[a-z])?",
        r"|\d+(?:ms|s|secs?|seconds?|m|mins?|minutes?|h|hrs?|hours?|d|days?|w|weeks?|months?|y",
        r"|years?|[ap]m|[kmgt]i?b|bits?|bytes?|chars?|characters?|req|requests?|rp[ms]|des)",
        r"|secp\d+[kr]\d|pt?(?:\d+[a-z])+|\d+t\d+z?|\d+z)$",
    ))
    .expect("a regular expression")
});

/// What stands for a value, or says where it is: `{token1}`, `YOUR_TOKEN1`, `/v1/token1`.
static ELSEWHERE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:[/{\[]|#/|(?i:your)|\$[A-Z_]+[0-9]*$)|\{\{|://").expect("a regular expression")
});

/// `text` with a line for each row of its tables, and a `|` before each cell of the ones that are
/// in HTML. All else that lays it out is spaces: each word is where it was.
fn in_rows(text: &str) -> String {
    let mut rows = String::with_capacity(text.len());
    let mut from = 0;
    let mut is_in_table = false;
    for marks in LAYOUT.captures_iter(text) {
        let Some(whole) = marks.get(0) else { continue };
        let between = &text[from..whole.start()];
        from = whole.end();
        if is_in_table {
            rows.push_str(&between.replace('\n', " "));
        } else {
            rows.push_str(between);
        }
        let tag = marks.get(1).map_or("", |tag| tag.as_str());
        let starts = !whole.as_str().starts_with("</");
        let mark = match tag.to_ascii_lowercase().as_str() {
            "table" => {
                is_in_table = starts;
                "\n\n"
            }
            "tr" if starts => {
                is_in_table = true;
                "\n"
            }
            "td" | "th" if starts => "|",
            "br" | "p" | "div" | "li" | "dt" | "dd" | "pre" if !is_in_table => "\n",
            _ => " ",
        };
        rows.push_str(mark);
        rows.extend(std::iter::repeat_n(' ', whole.len() - mark.len()));
    }
    rows.push_str(&text[from..]);
    rows
}

/// Where `at`, a cell of a table or a line, has what it says: without the marks of a list, of a
/// title or of a string.
fn alone_in(rows: &str, at: Range<usize>) -> Range<usize> {
    let marks = MARKS.find(&rows[at.clone()]).map_or(0, |marks| marks.end());
    let start = at.start + marks;
    let ends = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ':');
    start..start + rows[start..at.end].trim_end_matches(ends).len()
}

/// Whether `word` looks like what somebody was given to log in with. In the documentation of an
/// API, what is beside `password` is more often its type or whether it is required: only a word
/// with letters and digits together is taken for a value, and not `us-east-1` or `RS256`.
fn looks_given(word: &str) -> bool {
    let is_one = |part: &str| {
        part.chars().count() >= 4
            && part.contains(char::is_alphabetic)
            && part.contains(char::is_numeric)
            && !NO_VALUE.is_match(part)
    };
    !word.contains(char::is_whitespace)
        && !ELSEWHERE.is_match(word)
        && word
            .split(['-', '_', '/', ':', '.', ',', '(', ')'])
            .any(is_one)
}

/// The credentials that the tables of a description have, by the name of their row or of their
/// column, and those in the line after their name.
fn in_layout(text: &str, said: &Said) -> Vec<Found> {
    let rows = in_rows(text);
    let is_name = |at: &Range<usize>| {
        let name = &rows[at.clone()];
        CREDENTIAL.is_match(name) || said.contains(name)
    };
    let is_given = |at: &Range<usize>| looks_given(&text[at.clone()]);
    let mut found = Vec::new();
    // In a table, which of its columns are called as a credential.
    let mut columns: Option<Vec<bool>> = None;
    let mut is_named_before = false;
    let mut start = 0;
    for line in rows.split_inclusive('\n') {
        let from = start;
        start += line.len();
        let mut cells = Vec::new();
        let mut cell = from;
        for (bar, _) in line.match_indices('|') {
            // `\|` is a letter of what a cell says.
            if !line[..bar].ends_with('\\') {
                cells.push(alone_in(&rows, cell..from + bar));
                cell = from + bar + 1;
            }
        }
        cells.push(alone_in(&rows, cell..start));
        if let [alone] = cells.as_slice() {
            columns = None;
            // What is before the value can be the start of a block of code.
            let is_nothing = alone.is_empty() || text[from..start].trim_start().starts_with("```");
            if is_named_before && is_given(alone) {
                found.push(alone.clone());
            }
            is_named_before = is_name(alone) || (is_named_before && is_nothing);
            continue;
        }
        is_named_before = false;
        let mut is_named = false;
        for (n, cell) in cells.iter().enumerate() {
            let of_column = columns.as_ref().and_then(|columns| columns.get(n));
            if (is_named || of_column == Some(&true)) && is_given(cell) {
                found.push(cell.clone());
            }
            is_named |= is_name(cell);
        }
        columns.get_or_insert_with(|| cells.iter().map(is_name).collect());
    }
    let one = |at| Found {
        name: String::new(),
        at,
        is_around: false,
    };
    found.into_iter().map(one).collect()
}

/// A description, for people. Somebody writes there who to log in as: what has the name of a
/// secret is taken out too, and not only what looks like one: a name that is `said` as well.
pub(crate) fn description(text: &str, said: &Said) -> String {
    let mut found = places_in_text_with(text, said);
    // `**Password**: x` names it as `Password: x` does. A `\` can be between a name and its `:`,
    // and each place is where it was.
    let plain = LAYOUT.replace_all(text, |marks: &regex::Captures<'_>| {
        "\\".repeat(marks[0].len())
    });
    found.extend(places_in_text_with(&plain, said));
    // What is left to a variable, or is nothing but marks, is no secret.
    found.retain(|one| {
        let place = plain[one.at.clone()].replace('\\', "");
        !variables_in(&place).1.trim().is_empty()
    });
    found.extend(in_layout(text, said));
    replaced(text, &in_order(found), "…")
}

/// A name, for people: with no secret that somebody pasted there.
pub(crate) fn for_people(text: &str) -> String {
    let found: Vec<Found> = in_order(by_shape(text).collect());
    replaced(text, &found, "…")
}

/// Whether `value`, of the variable `name`, is a secret.
pub(super) fn is_secret(name: &str, value: &str) -> bool {
    !places_in_variable(name, value).is_empty()
}
