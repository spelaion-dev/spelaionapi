//! What is secret in a program that somebody else runs, and that it reads when it runs. Each
//! secret is a word that nobody can write before it is made: it goes through all that is done to
//! what is sent, and says how it has to be written where it ends up. Kept apart so that a change
//! here needs a person (`.github/CODEOWNERS`).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::ops::Range;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use spelaion_files::Secret;

use super::k6::NotWritten;
use super::text::{Quotes, quoted};
use crate::collections::{
    Auth, Body, Content, Row, around_variables, encoded_in_path, variables_in,
};
use crate::environments::Texts;
use crate::known_secrets::KnownSecrets;
use crate::secrets::{
    Found, Hiding, by_shape, in_address, in_order, is_document, is_scheme, places_in_text,
    places_in_value, replaced,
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
}

#[derive(Clone)]
struct Asked {
    /// In the program's environment: `API_TOKEN`.
    name: String,
    /// What it was called where it was found.
    called: String,
    of: Of,
}

#[derive(Clone)]
enum Of {
    /// A variable of the environment that it is sent in.
    Variable(String),
    /// One that was written there.
    Written(Secret),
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

impl Known {
    fn add(&mut self, called: &str, of: Of, says: &str) {
        let is_a_word = matches!(says, "true" | "false" | "null") || is_scheme(says);
        if is_a_word || says.trim().is_empty() || self.of(says).is_some() {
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
        let found = self.found.places_in(text).into_iter();
        let one = |Found { name, at, .. }| Some((at, self.all.get(name.parse::<usize>().ok()?)?));
        found.filter_map(one).collect()
    }

    /// `text`, which is only to be read, without them nor what may be one by its shape.
    pub fn out_of(&self, text: &str) -> String {
        let known = self.found.places_in(text).into_iter();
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
            Self::Address => decoded(&written.replace('+', "%2B"), Encoded::InAddress),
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
#[derive(Clone, Copy)]
enum Encoded {
    No,
    InAddress,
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
        }
    }

    /// What is a secret anywhere in the program.
    pub fn known(&self) -> &Known {
        &self.known
    }

    /// What the person has to give to the program, by its name there.
    pub fn names(&self) -> Vec<String> {
        self.asked.iter().map(|asked| asked.name.clone()).collect()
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
        self.asked.push(Asked { name, called, of });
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
    /// said that they were one.
    fn known_in<'a>(&mut self, text: &'a str, kind: Kind, is_first: bool) -> Vec<Stretch<'a>> {
        let server = if kind == Kind::Address && is_first {
            let after = text.find("://").map_or(0, |at| at + 3);
            text[after..].find('/').map_or(text.len(), |at| after + at)
        } else {
            0
        };
        let places = self.known.places_in(&text[server..]).into_iter();
        let places: Vec<(Range<usize>, KnownOne)> = places
            .map(|(at, one)| (server + at.start..server + at.end, one.clone()))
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
        for (at, stretch) in self.stretches(text).into_iter().enumerate() {
            match stretch {
                Stretch::Text(text) => stretches.extend(self.known_in(text, kind, at == 0)),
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

/// What is a secret in some of `all`, or in the environment, whose variables are worth what `texts`
/// has: what one request shows is no secret for another. A request that cannot be sent counts too.
pub(super) fn known_in_all(all: Vec<Parts>, texts: &Texts) -> Known {
    let mut words = SecretWords::new(Known::default());
    let mut each: Vec<Parts> = all.into_iter().flat_map(one_by_one).collect();
    for parts in &mut each {
        words.take_out(parts);
    }
    let mut written: Vec<(String, Secret)> = Vec::new();
    for Asked { called, of, .. } in &words.asked {
        if let Of::Written(says) = of {
            written.push((called.clone(), says.clone()));
        }
    }
    let told = &texts.told;
    let mut secret = BTreeSet::new();
    loop {
        let before = secret.len();
        for parts in &each {
            // What is wrong with it is told when its request is written.
            let _ = find_used(parts, |name| told.get(name).cloned(), &mut secret);
        }
        // Another variable can say the same.
        let mut worth: BTreeSet<&str> = secret
            .iter()
            .filter_map(|name| Some(told.get(name)?.as_str()))
            .collect();
        let others = written.iter().chain(&texts.may_be);
        worth.extend(others.map(|(_, says)| says.expose()));
        let same = told
            .iter()
            .filter(|(_, own)| !own.is_empty() && worth.contains(own.as_str()));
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
    let of_others = texts
        .may_be
        .iter()
        .map(|(name, says)| (name, says.expose()));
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
    known.variables = secret;
    known
}

/// What `secret` says if it was written as in an address, in a JSON, in a body or as the
/// credentials of a user.
fn said_by(secret: &str) -> Vec<String> {
    let mut all = vec![
        secret.trim().to_owned(),
        secret.replace("\r\n", "\n"),
        Kind::Address.read(secret).0,
        Kind::Json.read(secret).0,
    ];
    let decoded = STANDARD_NO_PAD.decode(secret.trim().trim_end_matches('='));
    let decoded = decoded.ok().and_then(|bytes| String::from_utf8(bytes).ok());
    let is_text = |text: &String| !text.chars().any(char::is_control);
    if let Some((user, password)) = decoded
        .filter(is_text)
        .as_deref()
        .and_then(|d| d.split_once(':'))
    {
        let secret = if password.is_empty() { user } else { password };
        all.push(secret.to_owned());
    }
    all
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
