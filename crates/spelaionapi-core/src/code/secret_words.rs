//! What is secret in a program that somebody else runs, and that it reads when it runs. Each
//! secret is a word that nobody can write before it is made: it goes through all that is done to
//! what is sent, and says how it has to be written where it ends up. Kept apart so that a change
//! here needs a person (`.github/CODEOWNERS`).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher, RandomState};

use spelaion_files::Secret;

use super::k6::NotWritten;
use super::text::{Quotes, quoted};
use crate::collections::{
    Auth, Body, Content, Row, around_variables, encoded_in_path, variables_in,
};
use crate::secrets::{
    Found, Hiding, by_shape, in_address, in_order, is_document, is_scheme, places_in_text,
    places_in_value,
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
}

#[derive(Clone)]
struct Asked {
    /// In the program's environment: `API_TOKEN`.
    name: String,
    of: Of,
}

#[derive(Clone)]
enum Of {
    /// A variable of the environment that it is sent in.
    Variable(String),
    /// One that was written there.
    Written(Secret),
}

/// A secret where it goes.
struct Placed<'a> {
    name: &'a str,
    /// It is inside a string of a JSON.
    in_json: bool,
    encoded: Encoded,
}

/// How what is where a secret goes is encoded.
#[derive(Clone, Copy)]
enum Encoded {
    No,
    InAddress,
    /// A space is a `+`.
    InForm,
}

enum Stretch<'a> {
    Text(&'a str),
    Secret(Placed<'a>),
}

impl SecretWords {
    pub fn new() -> Self {
        // Its keys are the system's, at random, and each is another.
        let random = || RandomState::new().build_hasher().finish();
        Self {
            start: format!("k6x{:016x}{:016x}x", random(), random()),
            asked: Vec::new(),
        }
    }

    /// What the person has to give to the program, by its name there.
    pub fn names(&self) -> Vec<String> {
        self.asked.iter().map(|asked| asked.name.clone()).collect()
    }

    /// The word of the variable `name`.
    pub fn variable(&mut self, name: &str) -> String {
        let is_it = |asked: &Asked| matches!(&asked.of, Of::Variable(own) if own == name);
        let at = match self.asked.iter().position(is_it) {
            Some(at) => at,
            None => self.ask(name, Of::Variable(name.to_owned())),
        };
        self.word(&at.to_string())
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
        self.asked.push(Asked { name, of });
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
            Some(at) => at,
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
            return self.address(value);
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
        parts.address = self.address(&parts.address);
        for (name, value) in &mut parts.path {
            *value = self.value(name, value);
        }
        self.rows(&mut parts.headers);
        self.auth(&mut parts.auth);
        if let Some(body) = &mut parts.body {
            self.body(body);
        }
    }

    /// An address, with its query as it is written.
    fn address(&mut self, address: &str) -> String {
        let (whole, after) = address.split_at(address.find('#').unwrap_or(address.len()));
        let (path, query) = whole.split_at(whole.find('?').unwrap_or(whole.len()));
        let mut now = self.cut(path, in_address(path), false);
        for (at, piece) in query.split_inclusive(['?', '&']).enumerate() {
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
        }
    }

    /// `text` and the words that it has.
    fn stretches<'a>(&'a self, text: &'a str) -> Vec<Stretch<'a>> {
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

    fn placed<'a>(&'a self, text: &'a str) -> Option<(Placed<'a>, &'a str)> {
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
            name: &asked.name,
            in_json: number.is_some(),
            encoded,
        };
        Some((placed, after))
    }

    /// `text` as JavaScript writes it, with each secret read by its name.
    pub fn in_javascript(&self, text: &str) -> String {
        let one = |stretch: Stretch<'_>| match stretch {
            Stretch::Text(text) => quoted(text, Quotes::JavaScript),
            Stretch::Secret(Placed {
                name,
                in_json,
                encoded,
            }) => {
                let mut written = name.to_owned();
                if in_json {
                    written = format!("JSON.stringify({written}).slice(1, -1)");
                }
                match encoded {
                    Encoded::No => written,
                    Encoded::InAddress => format!("encodeURIComponent({written})"),
                    Encoded::InForm => {
                        format!("encodeURIComponent({written}).replace(/%20/g, \"+\")")
                    }
                }
            }
        };
        let all: Vec<String> = self.stretches(text).into_iter().map(one).collect();
        all.join(" + ")
    }
}

/// The variables that some of `all` uses as a secret: what one request shows is no secret for
/// another. `told` has what each one is worth. A request that cannot be sent counts too.
pub(super) fn used_in_any(all: Vec<Parts>, told: &BTreeMap<String, String>) -> BTreeSet<String> {
    let mut words = SecretWords::new();
    let mut each: Vec<Parts> = all.into_iter().flat_map(one_by_one).collect();
    for parts in &mut each {
        words.take_out(parts);
    }
    let mut secret = BTreeSet::new();
    loop {
        let before = secret.len();
        for parts in &each {
            // What is wrong with it is told when its request is written.
            let _ = find_used(parts, |name| told.get(name).cloned(), &mut secret);
        }
        // Another variable can say the same.
        let worth: BTreeSet<&String> = secret.iter().filter_map(|name| told.get(name)).collect();
        let same = told
            .iter()
            .filter(|(_, own)| !own.is_empty() && worth.contains(own));
        let same: Vec<String> = same.map(|(name, _)| name.clone()).collect();
        secret.extend(same);
        if secret.len() == before {
            return secret;
        }
    }
}

/// Each thing that `parts` has, alone: what is wrong with one does not hide the others.
fn one_by_one(parts: Parts) -> Vec<Parts> {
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
    find_used(parts, told, &mut secret)?;
    let own = RefCell::new(BTreeSet::new());
    parts.with(|name| {
        own.borrow_mut().insert(name.to_owned());
        None
    })?;
    secret.retain(|name| own.borrow().contains(name));
    Ok(secret)
}

/// Adds them to `secret`, also the ones that were found before an error.
fn find_used(
    parts: &Parts,
    told: impl Fn(&str) -> Option<String>,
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
            let hiding = seen_by_hiding(&seen);
            let taken = hiding.taken();
            if taken.is_empty() {
                continue;
            }
            let used = used.into_inner().into_iter();
            let is_in =
                |worth: &String| !worth.is_empty() && taken.iter().any(|text| text.contains(worth));
            secret.extend(used.filter(|(_, worth)| is_in(worth)).map(|(name, _)| name));
            if secret.len() == before {
                return Err(NotWritten::Secret {
                    names: hiding.hidden,
                });
            }
            break;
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
