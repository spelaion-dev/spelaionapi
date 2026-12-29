//! A collection and its environments without what may be secret: the only place where that is
//! decided for an export, and all that the formats see. Where a secret was, its variable is.
//! Kept apart so that a change here needs a person (`.github/CODEOWNERS`).
//!
//! It goes over everything twice. What is found the first time, by its name or by its shape, is
//! known the second one, and is taken out of wherever else it is written too: a password that is
//! also in a description, or in the address.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use spelaion_files::Secret;
use url::form_urlencoded;

use super::{Clean, Given, LeftOut, NotExported, What, plain};
use crate::collections::{
    Auth, Body, Capture, CaptureFrom, Collections, Content, Defaults, Folder, FolderDefaults, Part,
    Request, RequestEntry, Row, around_variables, body_file_stays_inside, variable_names,
    variables_in,
};
use crate::environments::{Environment, SecretAt, Value};
use crate::known_secrets::{KnownSecrets, readings};
use crate::postman::secret_places::{TakenOut, description, for_people};
use crate::postman::variables::Names;
use crate::postman::{NewVariable, Worth};
use crate::secrets::{
    Found, Hiding, by_shape, in_address, in_order, may_be_secret, places_in_text, places_in_value,
    replaced,
};

/// A body as large as this is not written by hand, and is not read to look for a secret.
const LARGEST: u64 = 16 * 1024 * 1024;

/// What is where a secret was and no variable can be.
const NOTHING: &str = "…";

/// A parameter of an address that is anywhere: in a body, in a header, in a description.
static PARAMETERS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"[?&]([^=&#?\s"'<>\\]+)=([^&#\s"'<>\\]+)"#).expect("a regular expression")
});

/// What each person has, in a text of an environment.
static EACH_PERSONS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$\{[^}]*\}").expect("a regular expression"));

/// Takes the secrets out. No `Debug`: it knows them.
pub(super) struct Cleaner {
    names: Names,
    taken: TakenOut,
    known: KnownSecrets,
    /// Those of `known` that are found nowhere by chance.
    long: KnownSecrets,
    /// The variables that were put where a secret was.
    put: BTreeSet<String>,
    left_out: Vec<LeftOut>,
    place: Vec<String>,
}

/// What each request sends of its files, by its id and by their names in it.
type Files = BTreeMap<String, BTreeMap<String, Vec<u8>>>;

/// Whether `secret` can be looked for in any text: a short one, or a word, is anywhere by chance.
fn can_be_looked_for(secret: &str) -> bool {
    let secret = secret.trim();
    let is_a_word = secret.chars().all(char::is_alphabetic);
    secret.len() >= if is_a_word { 12 } else { 6 }
}

/// Whether there is something secret in what `look` gives to it.
fn has_secret(look: impl FnOnce(&mut Hiding)) -> bool {
    let mut hiding = Hiding::new(NOTHING);
    look(&mut hiding);
    !hiding.hidden.is_empty()
}

/// The parameters of the addresses in `text` that may be secret.
fn in_parameters(text: &str) -> Vec<Found> {
    let one = |found: regex::Captures<'_>| {
        let (name, value) = (found.get(1)?, found.get(2)?);
        let pair = &text[name.start()..value.end()];
        let (name, decoded) = form_urlencoded::parse(pair.as_bytes()).next()?;
        may_be_secret(&name, &decoded).then(|| Found {
            name: name.into_owned(),
            at: value.range(),
            is_around: false,
        })
    };
    PARAMETERS.captures_iter(text).filter_map(one).collect()
}

/// `text`, of a file, when it is one. Windows writes some of them in UTF-16.
fn as_text(bytes: &[u8]) -> Option<Cow<'_, str>> {
    let wide = |of: fn([u8; 2]) -> u16| {
        let (pairs, _) = bytes[2..].as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|pair| of(*pair)).collect();
        String::from_utf16(&units).ok().map(Cow::Owned)
    };
    match bytes {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest).ok().map(Cow::Borrowed),
        _ => std::str::from_utf8(bytes).ok().map(Cow::Borrowed),
    }
}

/// The last part of a path, of any system: the rest says how the person's folders are called.
fn last_of(path: &str) -> &str {
    let last = path.rsplit(['/', '\\', ':']).find(|part| !part.is_empty());
    last.unwrap_or("file")
}

/// The bytes of the file `name`, that the request of `file` and `id` names, when it is one of the
/// collection that is in `root`.
fn read_file(root: &Path, id: &str, file: &Path, name: &str) -> Option<Vec<u8>> {
    if variables_in(name).0 > 0 || !body_file_stays_inside(id, name) {
        return None;
    }
    let mut path = file.parent()?.to_path_buf();
    path.extend(Path::new(name).components());
    // Through a link it can be of anywhere.
    let real = std::fs::canonicalize(&path).ok()?;
    if !real.starts_with(std::fs::canonicalize(root).ok()?) || !real.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    let file = std::fs::File::open(real).ok()?;
    file.take(LARGEST + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= LARGEST).then_some(bytes)
}

impl Cleaner {
    /// `used` are the names that no new variable can have.
    fn new(used: &BTreeSet<String>) -> Self {
        let mut names = Names::default();
        for name in used {
            names.reserve(name);
        }
        Self {
            names,
            taken: TakenOut::default(),
            known: KnownSecrets::default(),
            long: KnownSecrets::default(),
            put: BTreeSet::new(),
            left_out: Vec::new(),
            place: Vec::new(),
        }
    }

    /// `secret`, which the variable `name` has, is one wherever it is, and however it is written
    /// where it was found.
    fn learn(&mut self, name: &str, secret: &str) {
        for secret in readings(secret) {
            if can_be_looked_for(&secret) {
                self.known.add(name, &secret);
                if secret.len() >= 16 {
                    self.long.add(name, &secret);
                }
            }
        }
    }

    /// Whether `text`, a whole value, has something of what is known, however it is written.
    fn is_known_in(&self, text: &str) -> bool {
        readings(text)
            .iter()
            .any(|text| !self.known.places(text).is_empty())
    }

    /// All that was taken out is a secret wherever it is.
    fn learn_taken(&mut self) {
        let secret = |one: &NewVariable| match &one.worth {
            Worth::Secret(secret) => Some((one.name.clone(), secret.expose().to_owned())),
            Worth::Text(_) | Worth::Asked => None,
        };
        let all: Vec<_> = self.taken.variables.iter().filter_map(secret).collect();
        for (name, secret) in all {
            self.learn(&name, &secret);
        }
    }

    fn tell(&mut self, what: What) {
        let one = LeftOut {
            place: self.place.clone(),
            what,
        };
        if !self.left_out.contains(&one) {
            self.left_out.push(one);
        }
    }

    /// Tells the variables that `now` has and `was` had not.
    fn put(&mut self, was: &str, now: String) -> String {
        let had = variable_names(was);
        for name in variable_names(&now) {
            if !had.contains(&name) {
                self.put.insert(name.to_owned());
                self.tell(What::Secret(name.to_owned()));
            }
        }
        now
    }

    /// `text` with another name for each variable that has a secret as its own: `{{ghp_…}}`.
    fn with_names<'a>(&mut self, text: &'a str) -> Cow<'a, str> {
        let mut now = Cow::Borrowed(text);
        for name in variable_names(text) {
            if by_shape(name).next().is_some() {
                let whole = Found {
                    name: String::new(),
                    at: 0..name.len(),
                    is_around: false,
                };
                let own = self.taken.cut(&mut self.names, name, vec![whole], 0);
                now = Cow::Owned(now.replace(&format!("{{{{{name}}}}}"), &own));
            }
        }
        now
    }

    /// `text` with a variable in each place that `look` finds in what is not one already.
    fn cut(&mut self, text: &str, look: impl Fn(&Self, &str) -> Vec<Found>) -> String {
        around_variables(text, |text| {
            let found = look(self, text);
            self.taken.cut(&mut self.names, text, found, 0)
        })
    }

    /// `text` with nothing of what is known, and with no secret in the address that it may have.
    fn without_known(&mut self, text: &str) -> String {
        let text = self.with_names(text);
        let now = self.cut(&text, |own, text| own.known.places(text));
        // A value can be a variable with something around it: it is looked at whole.
        let found = in_parameters(&now);
        self.taken.cut(&mut self.names, &now, found, 0)
    }

    /// The value of what is called `name`.
    fn value(&mut self, name: &str, was: &str) -> String {
        let now = self.without_known(was);
        let mut now = self.taken.value(&mut self.names, name, &now);
        if self.is_known_in(&now) || has_secret(|hiding| drop(hiding.value(name, &now))) {
            now = self.taken.credential(&mut self.names, name, &now);
        }
        self.put(was, now)
    }

    /// A password, a token or a key.
    fn credential(&mut self, name: &str, was: &str) -> String {
        if was.trim().is_empty() {
            return was.to_owned();
        }
        let own = self.with_names(was);
        let now = self.cut(&own, |own, text| own.known.places(text));
        let now = self.taken.credential(&mut self.names, name, &now);
        self.put(was, now)
    }

    fn address(&mut self, was: &str) -> String {
        let now = self.without_known(was);
        let now = self.taken.address(&mut self.names, &now);
        let found = in_address(&now);
        let now = self.taken.cut(&mut self.names, &now, found, 0);
        self.put(was, now)
    }

    /// The text of a body; `variables` says whether a `{{` is one, and is so if one is put there.
    fn text(&mut self, was: &str, variables: &mut bool) -> String {
        if !*variables && was.contains("{{") {
            // A variable there would be sent as it is, or make another one of what is sent so.
            let now = self.hidden_in(was);
            return if now == *was { now } else { self.hidden(now) };
        }
        let now = self.without_known(was);
        let now = self.taken.text(&mut self.names, &now);
        let mut hiding = Hiding::new(NOTHING);
        let hidden = hiding.text(&now);
        if !hiding.hidden.is_empty() {
            return self.hidden(hidden);
        }
        let now = self.put(was, now);
        *variables |= now != *was;
        now
    }

    /// `text` without anything that may be secret, where no variable can be.
    fn hidden_in(&self, text: &str) -> String {
        let mut found = places_in_text(text);
        found.extend(in_parameters(text));
        found.extend(self.known.places(text));
        replaced(text, &in_order(found), NOTHING)
    }

    fn hidden(&mut self, now: String) -> String {
        self.tell(What::Hidden);
        now
    }

    fn without(&self, text: &str) -> String {
        let mut found = in_parameters(text);
        found.extend(self.known.places(text));
        replaced(text, &in_order(found), NOTHING)
    }

    /// A name, which has no variables.
    fn name(&mut self, was: &str) -> String {
        let now = for_people(&self.without(was));
        if now == was { now } else { self.hidden(now) }
    }

    fn described(&mut self, was: Option<&String>) -> Option<String> {
        let was = was?;
        let now = description(&self.without(was));
        Some(if now == *was { now } else { self.hidden(now) })
    }

    fn row(&mut self, was: &Row) -> Row {
        Row {
            name: self.name(&was.name),
            value: was.value.as_ref().map(|value| self.value(&was.name, value)),
            enabled: was.enabled,
            description: self.described(was.description.as_ref()),
        }
    }

    fn rows(&mut self, was: &[Row]) -> Vec<Row> {
        was.iter().map(|row| self.row(row)).collect()
    }

    /// One with a secret in its name is none: it would not be sent.
    fn headers(&mut self, was: &[Row]) -> Vec<Row> {
        let mut now = self.rows(was);
        let mut own = was.iter();
        now.retain(|row| own.next().is_some_and(|was| was.name == row.name));
        now
    }

    fn auth(&mut self, was: Option<&Auth>) -> Option<Auth> {
        Some(match was? {
            Auth::None => Auth::None,
            Auth::Basic { username, password } => Auth::Basic {
                username: self.value("username", username),
                password: self.credential("password", password),
            },
            Auth::Bearer { token } => Auth::Bearer {
                token: self.credential("token", token),
            },
            Auth::ApiKey { name, value, place } => {
                let own = self.name(name);
                Auth::ApiKey {
                    value: self.credential(&own, value),
                    name: if own == *name { own } else { "key".into() },
                    place: *place,
                }
            }
        })
    }

    fn defaults(&mut self, was: &FolderDefaults) -> FolderDefaults {
        FolderDefaults {
            schema_version: was.schema_version,
            name: was.name.as_ref().map(|name| self.name(name)),
            description: self.described(was.description.as_ref()),
            base_url: was.base_url.as_ref().map(|base| self.address(base)),
            headers: self.headers(&was.headers),
            auth: self.auth(was.auth.as_ref()),
            options: was.options.clone(),
        }
    }

    fn captures(&mut self, was: &BTreeMap<String, Capture>) -> BTreeMap<String, Capture> {
        let mut now = BTreeMap::new();
        for (name, capture) in was {
            let mut texts = vec![name];
            texts.extend(&capture.matches);
            texts.extend(match &capture.from {
                CaptureFrom::Json { at }
                | CaptureFrom::Xml { at }
                | CaptureFrom::Header { at }
                | CaptureFrom::Cookie { at } => Some(at),
                CaptureFrom::Body | CaptureFrom::Status => None,
            });
            if texts
                .into_iter()
                .any(|text| by_shape(text).next().is_some() || !self.known.places(text).is_empty())
            {
                self.tell(What::Hidden);
                continue;
            }
            let capture = Capture {
                description: self.described(capture.description.as_ref()),
                ..capture.clone()
            };
            now.insert(name.clone(), capture);
        }
        now
    }

    /// Whether there is something secret in a file.
    fn is_secret_in(&self, bytes: &[u8]) -> bool {
        match as_text(bytes) {
            Some(text) => {
                self.hidden_in(&text) != *text || has_secret(|hiding| drop(hiding.text(&text)))
            }
            None => {
                let text = String::from_utf8_lossy(bytes);
                by_shape(&text).next().is_some() || !self.known.places(&text).is_empty()
            }
        }
    }

    /// What the file `was` of a body goes as, and what it has when it goes too.
    fn file(&mut self, was: &str, read: Option<Vec<u8>>) -> (String, Option<Vec<u8>>) {
        let last = self.name(last_of(was));
        if was.contains("{{") {
            // An environment that somebody else wrote would choose which file is sent.
            self.tell(What::FileNotRead(last));
            return ("file".into(), None);
        }
        let Some(bytes) = read else {
            self.tell(What::FileNotRead(last.clone()));
            return (last, None);
        };
        if self.name(was) != was || self.is_secret_in(&bytes) {
            self.tell(What::FileWithSecret(last.clone()));
            return (last, None);
        }
        (was.to_owned(), Some(bytes))
    }

    /// The same for a body that is a text, which is written in the request when it has a secret.
    fn content(
        &mut self,
        was: &Content,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
        files: &mut BTreeMap<String, Vec<u8>>,
    ) -> Content {
        match was {
            Content::Text { text, variables } => {
                let mut variables = *variables;
                Content::Text {
                    text: self.text(text, &mut variables),
                    variables,
                }
            }
            Content::File { file } => {
                let bytes = read(file);
                if let Some(bytes) = &bytes
                    && let Some(text) = as_text(bytes)
                    && !text.contains("{{")
                    && self.is_secret_in(bytes)
                {
                    let mut variables = false;
                    let text = self.text(&text, &mut variables);
                    return Content::Text { text, variables };
                }
                let (file, bytes) = self.file(file, bytes);
                files.extend(bytes.map(|bytes| (file.clone(), bytes)));
                Content::File { file }
            }
        }
    }

    fn body(
        &mut self,
        was: &Body,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
        files: &mut BTreeMap<String, Vec<u8>>,
    ) -> Body {
        match was {
            Body::Json(content) => Body::Json(self.content(content, read, files)),
            Body::Xml(content) => Body::Xml(self.content(content, read, files)),
            Body::Text(content) => Body::Text(self.content(content, read, files)),
            Body::Form { fields } => Body::Form {
                fields: self.rows(fields),
            },
            Body::Multipart { parts } => {
                let part = |part: &Part| Part {
                    name: self.name(&part.name),
                    value: part
                        .value
                        .as_ref()
                        .map(|value| self.value(&part.name, value)),
                    file: part.file.as_ref().map(|file| {
                        let (file, bytes) = self.file(file, read(file));
                        files.extend(bytes.map(|bytes| (file.clone(), bytes)));
                        file
                    }),
                    content_type: part.content_type.as_ref().map(|own| self.value("", own)),
                    enabled: part.enabled,
                    description: self.described(part.description.as_ref()),
                };
                Body::Multipart {
                    parts: parts.iter().map(part).collect(),
                }
            }
            Body::File { file } => {
                let (file, bytes) = self.file(file, read(file));
                files.extend(bytes.map(|bytes| (file.clone(), bytes)));
                Body::File { file }
            }
        }
    }

    fn request(
        &mut self,
        was: &Request,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
        files: &mut BTreeMap<String, Vec<u8>>,
    ) -> Request {
        let mut url = was.url.clone();
        let mut path = BTreeMap::new();
        for (name, value) in &was.path {
            let own = self.name(name);
            let own = if own == *name { own } else { "value".into() };
            url = url.replace(&format!("{{{name}}}"), &format!("{{{own}}}"));
            path.insert(own, self.value(name, value));
        }
        Request {
            schema_version: was.schema_version,
            name: was.name.as_ref().map(|name| self.name(name)),
            description: self.described(was.description.as_ref()),
            method: was.method.clone(),
            url: self.address(&url),
            query: self.rows(&was.query),
            headers: self.headers(&was.headers),
            path,
            auth: self.auth(was.auth.as_ref()),
            body: was.body.as_ref().map(|body| self.body(body, read, files)),
            capture: self.captures(&was.capture),
            options: was.options.clone(),
        }
    }

    /// An id for `was` in the folder `inside`: the name of its file, which can be a secret too.
    fn id(&mut self, was: &str, inside: Option<&str>, taken: &mut BTreeSet<String>) -> String {
        let last = last_of(was);
        let now = for_people(&self.without(last));
        let own = if now == last { last } else { "unnamed" };
        let own = super::free(taken, own);
        inside.map_or_else(|| own.clone(), |inside| format!("{inside}/{own}"))
    }

    fn folder(
        &mut self,
        was: &Folder,
        root: &Path,
        inside: Option<&str>,
        siblings: &mut BTreeSet<String>,
        files: &mut Files,
    ) -> Folder {
        let id = self.id(&was.id, inside, siblings);
        // The place is told to the person, and never written.
        self.place.push(for_people(was.name()));
        let defaults = match &was.defaults {
            Defaults::None => Defaults::None,
            Defaults::Loaded { file, says } => Defaults::Loaded {
                file: file.clone(),
                says: self.defaults(says),
            },
            Defaults::Broken(problem) => {
                self.tell(What::Broken(Box::new(problem.clone())));
                Defaults::None
            }
        };
        let mut own = BTreeSet::new();
        let folders = was
            .folders
            .iter()
            .map(|one| self.folder(one, root, Some(&id), &mut own, files))
            .collect();
        let mut own = BTreeSet::new();
        let mut requests = Vec::new();
        for entry in &was.requests {
            self.place.push(for_people(entry.name()));
            match &entry.content {
                Ok(says) => {
                    let read = |name: &str| read_file(root, &entry.id, &entry.file, name);
                    let mut sent = BTreeMap::new();
                    let says = self.request(says, &read, &mut sent);
                    let id = self.id(&entry.id, Some(&id), &mut own);
                    files.insert(id.clone(), sent);
                    requests.push(RequestEntry {
                        id,
                        file: entry.file.clone(),
                        content: Ok(says),
                    });
                }
                Err(problem) => self.tell(What::Broken(Box::new(problem.clone()))),
            }
            self.place.pop();
        }
        self.place.pop();
        Folder {
            id,
            path: was.path.clone(),
            defaults,
            folders,
            requests,
        }
    }

    /// Whether `text`, what the variable `name` is worth, is a secret by itself.
    fn is_secret(&self, name: &str, text: &str) -> bool {
        // What each person has is as a variable: what is around it is written here.
        let text = EACH_PERSONS
            .replace_all(text, "{{each}}")
            .replace("$$", "$");
        // An address is no secret because of its name, and what it has may be.
        let name = if text.contains("://") { "" } else { name };
        !places_in_value(name, &text).is_empty()
            || !in_parameters(&text).is_empty()
            || !in_address(&text).is_empty()
            || self.is_known_in(&text)
            || self.is_taken(&text)
            || has_secret(|hiding| drop(hiding.value(name, &text)))
    }

    /// Whether `text` is, whole, a secret that a request has written: one that is too short to be
    /// looked for in any text is one here too.
    fn is_taken(&self, text: &str) -> bool {
        let own = readings(text);
        let is_it = |one: &NewVariable| match &one.worth {
            Worth::Secret(secret) => {
                let mut both = readings(secret.expose());
                both.retain(|text| text.len() >= 4 && own.contains(text));
                !both.is_empty()
            }
            Worth::Text(_) | Worth::Asked => false,
        };
        self.taken.variables.iter().any(is_it)
    }

    /// Which variables are a secret in one of `environments`, and so in all of them. `secrets`
    /// are those that are known to be one.
    fn secrets_of(&mut self, environments: &[Given], secrets: &mut BTreeSet<String>) {
        let is_named = |own: &Self, name: &String| own.taken.named.contains(name);
        loop {
            let mut found = Vec::new();
            for (name, value) in environments.iter().flat_map(|one| &one.says.variables) {
                let Value::Text(text) = value else {
                    found.push((name.clone(), None));
                    continue;
                };
                let is_one = self.is_secret(name, text)
                    || secrets.contains(name)
                    || (is_named(self, name) && !text.contains("://"));
                if is_one && !text.trim().is_empty() {
                    found.push((name.clone(), Some(text.clone())));
                }
            }
            let mut is_new = false;
            for (name, text) in found {
                is_new |= secrets.insert(name.clone());
                if let Some(text) = text.as_deref().and_then(plain) {
                    self.learn(&name, &text);
                }
            }
            if !is_new {
                return;
            }
        }
    }

    fn environment(&mut self, was: &Environment, secrets: &BTreeSet<String>) -> Environment {
        let asked = || {
            Value::Secret(SecretAt {
                secret: "prompt".into(),
            })
        };
        let mut variables = BTreeMap::new();
        for (name, value) in &was.variables {
            if by_shape(name).next().is_some() {
                // The one that is written instead is among those that were put.
                self.tell(What::Hidden);
                continue;
            }
            let value = match value {
                Value::Text(text) if text.trim().is_empty() || !secrets.contains(name) => {
                    value.clone()
                }
                Value::Text(text) if is_only_each_persons(text) => value.clone(),
                Value::Text(_) => {
                    self.tell(What::Secret(name.clone()));
                    asked()
                }
                Value::Secret(at) => {
                    // The rest say how the person's own things are called.
                    let is_anybodys = matches!(at.secret.as_str(), "keychain" | "prompt")
                        || at.secret.starts_with("env:");
                    if is_anybodys { value.clone() } else { asked() }
                }
            };
            variables.insert(name.clone(), value);
        }
        for name in &self.put {
            let is_there = variables.keys().any(|own| own.eq_ignore_ascii_case(name));
            if !is_there {
                variables.insert(name.clone(), asked());
            }
        }
        let hosts = was.hosts.as_ref().map(|hosts| {
            let mut now = hosts.clone();
            now.retain(|host| self.name(host) == *host);
            now
        });
        Environment {
            schema_version: was.schema_version,
            name: was.name.as_ref().map(|name| self.name(name)),
            description: self.described(was.description.as_ref()),
            env: was.env.as_ref().map(|env| self.name(env)),
            tunnel: was.tunnel.as_ref().map(|tunnel| self.name(tunnel)),
            hosts,
            tls: was.tls.clone(),
            variables,
        }
    }

    /// The comments of a file of ours, which the zip keeps.
    pub(super) fn comment(&self, was: &str) -> String {
        description(&self.without(was))
    }

    /// Whether the file `name` can go: the last look at what is written, whatever was missed.
    pub(super) fn check(&self, name: &str, bytes: &[u8]) -> Result<(), NotExported> {
        let text = String::from_utf8_lossy(bytes);
        if by_shape(&text).next().is_some() || !self.long.places(&text).is_empty() {
            return Err(NotExported::StillSecret {
                file: name.to_owned(),
            });
        }
        Ok(())
    }
}

/// Whether each person has their own of all that `text` says.
fn is_only_each_persons(text: &str) -> bool {
    text.contains("${") && EACH_PERSONS.replace_all(text, "").trim().is_empty()
}

/// Every name of a variable that is there already: the ones that are used, given or taken.
fn names_of(folder: &Folder, environments: &[Given]) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut names = super::whole::used_in(folder);
    let mut secrets = BTreeSet::new();
    for one in environments {
        names.extend(one.says.variables.keys().cloned());
    }
    let mut folders = vec![folder];
    while let Some(folder) = folders.pop() {
        folders.extend(&folder.folders);
        let requests = folder
            .requests
            .iter()
            .filter_map(|one| one.content.as_ref().ok());
        for (name, capture) in requests.flat_map(|one| &one.capture) {
            names.insert(name.clone());
            if capture.secret {
                secrets.insert(name.clone());
            }
        }
    }
    (names, secrets)
}

/// `folder` and the chosen ones of `environments` without what may be secret. The rest of the
/// environments say what is one.
pub(super) fn clean(folder: &Folder, environments: Vec<Given>) -> (Clean, Cleaner) {
    let (names, mut secrets) = names_of(folder, &environments);
    let root = folder.path.clone();
    let mut first = Cleaner::new(&names);
    first.secrets_of(&environments, &mut secrets);
    // What a request has written is a secret in an environment too, and the other way round: until
    // neither says more.
    loop {
        first.folder(folder, &root, None, &mut BTreeSet::new(), &mut Files::new());
        first.learn_taken();
        secrets.extend(first.taken.credentials.iter().cloned());
        let known = secrets.len();
        first.secrets_of(&environments, &mut secrets);
        if secrets.len() == known {
            break;
        }
    }

    let mut cleaner = Cleaner::new(&names);
    for one in &first.taken.variables {
        if let Worth::Secret(secret) = &one.worth {
            cleaner.learn(&one.name, secret.expose());
        }
    }
    for (name, value) in environments.iter().flat_map(|one| &one.says.variables) {
        if let Value::Text(text) = value
            && secrets.contains(name)
            && let Some(text) = plain(text).filter(|text| !text.trim().is_empty())
        {
            cleaner.learn(name, &text);
            // What has it written gets the variable that is there already.
            cleaner.taken.variables.push(NewVariable {
                name: name.clone(),
                worth: Worth::Secret(Secret::new(text)),
            });
        }
    }
    let mut files = Files::new();
    let folder = cleaner.folder(folder, &root, None, &mut BTreeSet::new(), &mut files);
    secrets.extend(cleaner.put.iter().cloned());
    secrets.extend(cleaner.taken.credentials.iter().cloned());

    let mut now = Vec::new();
    let mut stems = BTreeSet::new();
    for one in environments.into_iter().filter(|one| one.is_chosen) {
        let own = one.stem();
        let name = one.says.name.clone().unwrap_or_else(|| own.clone());
        cleaner.place = vec![for_people(&name)];
        let mut says = cleaner.environment(&one.says, &secrets);
        let id = cleaner.id(&own, None, &mut stems);
        if says.name.is_none() && id != own {
            says.name = Some(cleaner.name(&own));
        }
        now.push(Given { id, says, ..one });
    }
    cleaner.place.clear();
    let clean = Clean {
        collection: Collections {
            collections: vec![folder],
            problems: Vec::new(),
        },
        files,
        environments: now,
        secrets,
        left_out: std::mem::take(&mut cleaner.left_out),
    };
    (clean, cleaner)
}
