//! A collection of another program's as one of Postman's, which `postman` reads: there, and
//! only there, is what is a secret decided. What Postman has no place for is said here in
//! another way that sends the same, or is in the report.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use serde_json::{Map, Value, json};

use super::order::{self, Key, Sequence};
use super::scopes::{Named, Pieces, Scopes, Variables};
use crate::postman::{
    AGAIN, Import, LeftOut, NotPostman, What, for_people, name_of, put_together_more,
};
use crate::secrets::is_secret_name;

/// Folders in folders, at most. What is deeper is told, and is not read.
pub(crate) const DEEPEST: usize = 32;

/// What some files of a program have, as they say it.
pub(crate) struct Theirs {
    /// None when there are only environments.
    pub collection: Option<Folder>,
    /// The variables that the collection has in each environment, unless that gives them.
    pub base: Variables,
    pub environments: Named<Variables>,
    pub left_out: Vec<LeftOut>,
}

/// How a program reads its own files, and what it sends when they say something twice.
#[derive(Clone, Copy)]
pub(crate) struct Language {
    pub pieces: Pieces,
    /// Whether a variable that nobody gives a value to is a secret that is asked for.
    pub is_asked: fn(&str) -> bool,
    /// Whether all the headers of a name are sent, also those of its folders. If not, the last.
    pub headers_add_up: bool,
    /// Whether a header `Authorization` is sent, and not what the authentication says.
    pub header_wins: bool,
    /// Whether the value of a `:name` of a path is sent as it is, and not as one part of it.
    pub path_as_it_is: bool,
    pub sequence: Sequence,
}

#[derive(Default)]
pub(crate) struct Folder {
    pub name: String,
    pub description: String,
    pub says: Common,
    pub folders: Vec<Folder>,
    pub requests: Vec<Request>,
    /// What is in it and has no place here, by its name.
    pub others: Vec<(String, What)>,
    /// Its place in what it is in, when the program says one.
    pub key: Option<Key>,
}

/// What a folder and a request both have.
#[derive(Default)]
pub(crate) struct Common {
    pub headers: Vec<Row>,
    /// `None` when what it is in says it.
    pub auth: Option<Who>,
    pub variables: Variables,
    /// What it has that has no place here.
    pub left_out: Vec<What>,
}

#[derive(Default)]
pub(crate) struct Request {
    pub name: String,
    pub description: String,
    pub says: Common,
    pub method: String,
    /// With the parameters that are written in it, which are sent too.
    pub url: String,
    pub query: Vec<Row>,
    pub written: Written,
    pub path: Vec<(String, String)>,
    pub body: Body,
    pub follow_redirects: Option<bool>,
    /// In seconds.
    pub timeout: Option<u64>,
    /// Its place in what it is in, when the program says one.
    pub key: Option<Key>,
}

/// How a parameter that is sent is written.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Written {
    /// As in an address: `%20` and `+` are spaces.
    #[default]
    AsSent,
    /// The same, but a `+` is one.
    WithPlus,
    /// As it is read: a `%` is one too.
    Plain,
}

impl Written {
    /// `text` as an address has it.
    fn as_sent(self, text: &str) -> String {
        match self {
            Self::AsSent => text.to_owned(),
            Self::WithPlus => text.replace('+', "%2B"),
            Self::Plain => text.replace('%', "%25").replace('+', "%2B"),
        }
    }
}

#[derive(Default, Clone)]
pub(crate) struct Row {
    pub name: String,
    pub value: String,
    pub enabled: bool,
    pub description: String,
}

/// Who sends a request.
pub(crate) enum Who {
    Nobody,
    Basic {
        username: String,
        password: String,
    },
    Bearer(String),
    Key {
        name: String,
        value: String,
        is_in_query: bool,
    },
    /// A way that is not here, by its name there.
    Other(String),
}

impl Who {
    fn called(&self) -> &str {
        match self {
            Self::Nobody => "none",
            Self::Basic { .. } => "basic",
            Self::Bearer(_) => "bearer",
            Self::Key { .. } => "apikey",
            Self::Other(name) => name,
        }
    }

    pub fn is_nobody(&self) -> bool {
        matches!(self, Self::Nobody)
    }

    /// What a header `Authorization` says.
    fn of_header(value: &str) -> Self {
        match value.trim().split_once(' ') {
            Some((scheme, token)) if scheme.eq_ignore_ascii_case("bearer") => {
                Self::Bearer(token.trim().to_owned())
            }
            Some(_) | None => Self::Key {
                name: "Authorization".to_owned(),
                value: value.to_owned(),
                is_in_query: false,
            },
        }
    }
}

#[derive(Default)]
pub(crate) enum Body {
    #[default]
    None,
    /// With its type, which is sent when no header says it.
    Text {
        text: String,
        media: String,
    },
    Graphql {
        query: String,
        variables: String,
    },
    Form(Vec<Row>),
    Parts(Vec<Part>),
    File {
        name: String,
        media: String,
    },
}

pub(crate) struct Part {
    /// Its value is the name of a file, when it is one.
    pub row: Row,
    pub is_file: bool,
    pub media: String,
}

pub(crate) fn import(theirs: Theirs, language: Language) -> Result<Import, NotPostman> {
    let Theirs {
        collection,
        base,
        environments,
        mut left_out,
    } = theirs;
    let mut walk = Walk {
        scopes: Scopes::new(language.pieces, language.is_asked, base, environments),
        language,
        place: Vec::new(),
        left_out: Vec::new(),
    };
    let collection = collection.map(|collection| {
        let mut says = walk.folder(collection, &Given::default());
        let info =
            json!({ "name": says["name"].take(), "description": says["description"].take() });
        says["info"] = info;
        says
    });
    let (base, mut environments) = walk.scopes.rows();
    if walk.scopes.is_too_much() {
        return Err(NotPostman::TooLarge);
    }
    let shown = walk.scopes.shown;
    let mut collections = Vec::new();
    match collection {
        Some(mut says) => {
            says["variable"] = Value::Array(base);
            collections.push(says);
        }
        // With no collection that has them, each environment does.
        None => {
            for (_, rows) in &mut environments {
                let is_there = |one: &&Value| rows.iter().any(|row| row["key"] == one["key"]);
                let others: Vec<Value> =
                    base.iter().filter(|one| !is_there(one)).cloned().collect();
                rows.extend(others);
            }
        }
    }
    let environments: Vec<Value> = environments
        .into_iter()
        .map(|(name, rows)| json!({ "name": name, "values": rows }))
        .collect();
    let mut import = put_together_more(&collections, &environments)?;
    left_out.extend(walk.left_out);
    left_out.extend(walk.scopes.left_out);
    left_out.append(&mut import.left_out);
    for one in &mut left_out {
        if let What::Dynamic { from, .. } = &mut one.what
            && let Some(shown) = shown.get(from)
        {
            from.clone_from(shown);
        }
    }
    import.left_out = left_out;
    Ok(import)
}

struct Walk {
    scopes: Scopes,
    language: Language,
    place: Vec<String>,
    left_out: Vec<LeftOut>,
}

/// A header that is sent, with its value as it is here.
#[derive(Clone)]
struct Held {
    row: Rc<Row>,
    now: String,
}

/// What a folder gives to what is in it.
#[derive(Clone, Default)]
struct Given {
    /// The ones that are on, by their names in lowercase. `Authorization` is not here.
    headers: BTreeMap<String, Vec<Held>>,
    /// What says who sends: the authentication and the header `Authorization`, each of the
    /// nearest one that has it.
    by_auth: Option<Rc<Who>>,
    by_header: Option<Rc<Who>>,
    /// Which of the two does, as Postman says it. Null when none.
    who: Value,
    /// The header that it is sent in, when a header of the same name is not.
    instead: Option<String>,
}

impl Given {
    fn sent(&self, name: &str) -> &[Held] {
        let is_sent = self.instead.as_deref() != Some(name);
        let held = self.headers.get(name).filter(|_| is_sent);
        held.map_or(&[], Vec::as_slice)
    }

    fn sends_the_same(&self, other: &Self, name: &str) -> bool {
        let values = |one: &Self| -> Vec<String> {
            let values = one.sent(name).iter();
            values.map(|held| held.now.clone()).collect()
        };
        values(self) == values(other)
    }
}

/// What is written of who sends it.
#[derive(Default)]
struct Said {
    /// In a header of its own.
    is_a_header: bool,
    /// When it is not what it is in that says it.
    says: Option<Value>,
}

/// The headers that are sent once, whatever says them: the nearest one is.
const ONCE: [&str; 10] = [
    "proxy-authorization",
    "content-length",
    "content-type",
    "content-encoding",
    "content-location",
    "connection",
    "host",
    "upgrade",
    "range",
    "trailer",
];

impl Walk {
    fn leave_out(&mut self, what: What) {
        self.left_out.push(LeftOut {
            place: self.place.clone(),
            what,
        });
    }

    /// Goes into what is called `name`. Its variables are known from here on.
    fn enter(&mut self, name: &str, says: &mut Common) {
        self.place.push(name_of(Some(&name.into())));
        for what in std::mem::take(&mut says.left_out) {
            self.leave_out(what);
        }
        let variables = std::mem::take(&mut says.variables);
        // Whatever is said of one of these has the whole place.
        let place: usize = self.place.iter().map(|name| name.len() + 1).sum();
        self.scopes
            .works(place.saturating_mul(variables.all.len() + says.headers.len() + 1));
        self.scopes.enter(variables, &self.place);
    }

    fn leave(&mut self) {
        self.scopes.leave();
        self.place.pop();
    }

    fn folder(&mut self, mut folder: Folder, above: &Given) -> Value {
        self.enter(&folder.name, &mut folder.says);
        for (name, what) in std::mem::take(&mut folder.others) {
            // This one has the name in it.
            if matches!(what, What::NotRead(_)) {
                self.leave_out(what);
                continue;
            }
            self.place.push(name_of(Some(&name.into())));
            self.leave_out(what);
            self.place.pop();
        }
        let own = folder.says.auth.take().map(Rc::new);
        let (given, headers, auth) = self.level(&folder.says, own, above, false);
        let (of_folders, of_requests) =
            order::numbers(self.language.sequence, &folder.folders, &folder.requests);
        let mut items = Vec::new();
        for (inside, order) in folder.folders.into_iter().zip(of_folders) {
            if self.scopes.is_too_much() {
                break;
            }
            if self.place.len() > DEEPEST {
                self.leave_out(What::NotRead(name_of(Some(&inside.name.into()))));
            } else {
                let mut inside = self.folder(inside, &given);
                inside["order"] = order.into();
                items.push(inside);
            }
        }
        for (request, order) in folder.requests.into_iter().zip(of_requests) {
            if self.scopes.is_too_much() {
                break;
            }
            let mut request = self.request(request, &given);
            request["order"] = order.into();
            items.push(request);
        }
        self.leave();
        let mut says = json!({
            "name": folder.name,
            "description": folder.description,
            "header": headers,
            "item": items,
        });
        if let Some(auth) = auth {
            says["auth"] = auth;
        }
        says
    }

    /// What a folder or a request says of its headers and of who sends it, when it is in what
    /// gives `above`: only what is not the same there.
    fn level(
        &mut self,
        says: &Common,
        auth: Option<Rc<Who>>,
        above: &Given,
        is_request: bool,
    ) -> (Given, Vec<Value>, Option<Value>) {
        let held = above.headers.values().flatten();
        let held = held.map(|held| held.row.value.len() + held.now.len() + 1);
        if self.scopes.works(held.sum()) {
            return (Given::default(), Vec::new(), None);
        }
        let mut now = above.clone();
        if self.scopes.has_own() {
            for held in now.headers.values_mut().flatten() {
                held.now = self.scopes.text(&held.row.value);
            }
        }
        let mut own: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
        let mut names: Vec<String> = Vec::new();
        let mut written = None;
        for row in &says.headers {
            let name = row.name.trim().to_lowercase();
            if name == "authorization" && row.enabled {
                written = Some(row);
                continue;
            }
            if !own.contains_key(&name) {
                names.push(name.clone());
            }
            own.entry(name).or_default().push(row);
        }
        // Those that are not sent, though they are here.
        let mut off: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
        for (name, rows) in &own {
            let (on, mut others): (Vec<&Row>, Vec<&Row>) = rows.iter().partition(|row| row.enabled);
            if !on.is_empty() {
                let mut held = now.headers.remove(name).unwrap_or_default();
                let mut on = on.as_slice();
                if !self.language.headers_add_up || ONCE.contains(&name.as_str()) {
                    held.clear();
                }
                if !self.language.headers_add_up {
                    let (before, last) = on.split_at(on.len() - 1);
                    others.extend(before);
                    on = last;
                }
                for row in on {
                    held.push(Held {
                        now: self.scopes.text(&row.value),
                        row: Rc::new((*row).clone()),
                    });
                }
                now.headers.insert(name.clone(), held);
            }
            off.insert(name, others);
        }
        let auth = self.who(auth, written, &mut now, above, is_request);
        if let Some(name) = now.instead.clone()
            && now.headers.contains_key(&name)
            && (now.instead != above.instead || own.contains_key(&name))
        {
            self.leave_out(What::SecondCredential(name));
        }

        let changed: Vec<String> = now
            .headers
            .keys()
            .filter(|name| !own.contains_key(*name) && !now.sends_the_same(above, name))
            .cloned()
            .collect();
        names.extend(changed);
        let mut rows = Vec::new();
        if let Some(row) = written.filter(|_| auth.is_a_header) {
            let value = self.scopes.text(&row.value);
            rows.push(self.row(row, &value));
        }
        for name in names {
            let sent = now.sent(&name);
            for held in sent {
                let row = &held.row;
                let len = row.name.len() + row.description.len() + held.now.len();
                if !own.contains_key(&name) && self.scopes.works(len * AGAIN) {
                    break;
                }
                rows.push(self.row(row, &held.now));
            }
            let is_cut = sent.is_empty() && !above.sent(&name).is_empty();
            let mut off = off.get(name.as_str()).cloned().unwrap_or_default();
            let none = Row {
                name: name.clone(),
                ..Row::default()
            };
            if is_cut && off.is_empty() {
                // One that is off is what stops those of the folders.
                off.push(&none);
            }
            for row in off {
                let row = Row {
                    enabled: false,
                    ..row.clone()
                };
                let value = self.scopes.text(&row.value);
                rows.push(self.row(&row, &value));
            }
        }
        (now, rows, auth.says)
    }

    /// Which of the two says who sends it, with what there is to write for that.
    fn who(
        &mut self,
        auth: Option<Rc<Who>>,
        written: Option<&Row>,
        now: &mut Given,
        above: &Given,
        is_request: bool,
    ) -> Said {
        let is_the_same = auth.is_none() && written.is_none() && !self.scopes.has_own();
        if is_the_same {
            return Said::default();
        }
        if auth.is_some() {
            now.by_auth.clone_from(&auth);
        }
        if let Some(row) = written {
            now.by_header = Some(Rc::new(Who::of_header(&row.value)));
        }
        let by_auth = now.by_auth.clone().filter(|who| !who.is_nobody());
        let is_by_header =
            now.by_header.is_some() && (self.language.header_wins || by_auth.is_none());
        let who = if is_by_header {
            now.by_header.clone()
        } else {
            by_auth
        };
        // What is said here and is not sent.
        let second = if is_by_header {
            auth.filter(|own| !own.is_nobody())
                .map(|own| own.called().to_owned())
        } else {
            written.map(|_| "Authorization".to_owned())
        };
        if let Some(second) = second {
            self.leave_out(What::SecondCredential(second));
        }
        now.instead = None;
        now.who = match who.as_deref() {
            Some(who) => {
                if let Who::Key {
                    name,
                    is_in_query: false,
                    ..
                } = who
                    && !name.trim().eq_ignore_ascii_case("authorization")
                {
                    now.instead = Some(name.trim().to_lowercase());
                }
                self.as_postmans(who)
            }
            None => Value::Null,
        };
        // A request that says it in a header goes on saying it there.
        let is_a_header = is_request && is_by_header && written.is_some();
        let says = (!is_a_header && now.who != above.who).then(|| {
            if now.who.is_null() {
                json!({ "type": "noauth" })
            } else {
                now.who.clone()
            }
        });
        Said { is_a_header, says }
    }

    fn as_postmans(&mut self, who: &Who) -> Value {
        match who {
            Who::Nobody => Value::Null,
            Who::Basic { username, password } => json!({
                "type": "basic",
                "basic": {
                    "username": self.scopes.text(username),
                    "password": self.scopes.text(password),
                },
            }),
            Who::Bearer(token) => json!({
                "type": "bearer",
                "bearer": { "token": self.scopes.text(token) },
            }),
            Who::Key {
                name,
                value,
                is_in_query,
            } => json!({
                "type": "apikey",
                "apikey": {
                    "key": self.scopes.text(name.trim()),
                    "value": self.scopes.text(value),
                    "in": if *is_in_query { "query" } else { "header" },
                },
            }),
            Who::Other(name) => json!({ "type": name }),
        }
    }

    fn request(&mut self, mut request: Request, above: &Given) -> Value {
        if matches!(request.body, Body::Parts(_)) {
            // What separates the parts is written when they are.
            request.says.headers.retain(|row| {
                let is_type = row.name.trim().eq_ignore_ascii_case("content-type");
                !(is_type && row.value.to_lowercase().contains("boundary"))
            });
        }
        self.enter(&request.name, &mut request.says);
        let own = request.says.auth.take().map(Rc::new);
        let (given, mut headers, auth) = self.level(&request.says, own, above, true);
        let given_type = given.sent("content-type").first();
        let given_type = given_type.map(|held| held.now.clone());
        let url = self.url(&request);
        let (body, media) = self.body(&request.body, given_type.as_deref());
        // Here each of these says its own type.
        let is_said = given_type.is_some()
            || matches!(
                media.as_str(),
                "" | "application/json" | "application/xml" | "text/plain"
            );
        if !body.is_null() && !is_said {
            headers.push(json!({ "key": "Content-Type", "value": media }));
        }
        let mut behavior = Map::new();
        if !body.is_null() {
            behavior.insert("disableBodyPruning".to_owned(), true.into());
        }
        if let Some(follows) = request.follow_redirects {
            behavior.insert("followRedirects".to_owned(), follows.into());
        }
        if let Some(seconds) = request.timeout {
            behavior.insert("timeout".to_owned(), seconds.into());
        }
        let mut says = json!({
            "method": request.method.trim(),
            "description": request.description,
            "header": headers,
            "url": url,
            "body": body,
        });
        if let Some(auth) = auth {
            says["auth"] = auth;
        }
        self.leave();
        json!({ "name": request.name, "protocolProfileBehavior": behavior, "request": says })
    }

    /// The address, with all its parameters apart.
    fn url(&mut self, request: &Request) -> Value {
        let mut url = request.url.trim().to_owned();
        let mut path = request.path.clone();
        if self.language.path_as_it_is {
            url = self.with_paths(&url, &mut path);
        }
        let url = self.scopes.text(&url);
        let (whole, fragment) = match url.split_once('#') {
            Some((whole, fragment)) => (whole, format!("#{fragment}")),
            None => (url.as_str(), String::new()),
        };
        let (address, own) = whole.split_once('?').unwrap_or((whole, ""));
        let mut query = Vec::new();
        for part in own.split('&').filter(|part| !part.is_empty()) {
            let (name, value) = match part.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (part, None),
            };
            query.push(json!({
                "key": request.written.as_sent(name),
                "value": value.map(|value| request.written.as_sent(value)),
            }));
        }
        for row in &request.query {
            let (name, value) = (self.scopes.text(&row.name), self.scopes.text(&row.value));
            // As it is sent there: with nothing after its name, nor a `=`.
            let value = match request.written {
                Written::WithPlus if value.is_empty() => None,
                Written::WithPlus | Written::AsSent | Written::Plain => {
                    Some(request.written.as_sent(&value))
                }
            };
            query.push(json!({
                "key": request.written.as_sent(&name),
                "value": value,
                "disabled": !row.enabled,
                "description": row.description,
            }));
        }
        let path: Vec<Value> = path
            .iter()
            .map(|(name, value)| json!({ "key": name, "value": self.scopes.text(value) }))
            .collect();
        json!({ "raw": format!("{address}{fragment}"), "query": query, "variable": path })
    }

    /// `url` with each `:name` of its path that is several parts of it as `path` says it, which is
    /// how it is sent. Those are not in `path` any more.
    fn with_paths(&mut self, url: &str, path: &mut Vec<(String, String)>) -> String {
        let mut many: BTreeMap<String, String> = BTreeMap::new();
        for (name, value) in path.iter().rev() {
            if self.scopes.is_many(value) {
                many.insert(name.clone(), value.clone());
            } else {
                many.remove(name);
            }
        }
        if many.is_empty() {
            return url.to_owned();
        }
        let (own, rest) = url.split_at(url.find(['?', '#']).unwrap_or(url.len()));
        let mut written = BTreeSet::new();
        let mut parts = Vec::new();
        for (n, part) in own.split('/').enumerate() {
            let name = part.strip_prefix(':').filter(|_| n > 0);
            let known = name.and_then(|name| many.get_key_value(name));
            let Some((name, value)) = known else {
                parts.push(part);
                continue;
            };
            // Its name says that it is a secret, and in the address it has none.
            if is_secret_name(name) {
                self.leave_out(What::PathVariable(for_people(name)));
                parts.push(part);
                continue;
            }
            if self.scopes.works(value.len() * AGAIN) {
                break;
            }
            written.insert(name.as_str());
            parts.push(value);
        }
        path.retain(|(name, _)| !written.contains(name.as_str()));
        parts.join("/") + rest
    }

    /// The body, and its type.
    fn body(&mut self, body: &Body, given_type: Option<&str>) -> (Value, String) {
        match body {
            Body::None => (Value::Null, String::new()),
            Body::Text { text, .. } if text.is_empty() => (Value::Null, String::new()),
            Body::Text { text, media } => {
                let media = media.trim().to_lowercase();
                let own = if media.is_empty() {
                    given_type.unwrap_or_default().to_lowercase()
                } else {
                    media.clone()
                };
                let language = ["json", "xml"].into_iter().find(|one| own.contains(one));
                let says = json!({
                    "mode": "raw",
                    "raw": self.scopes.text(text),
                    "options": { "raw": { "language": language.unwrap_or("text") } },
                });
                (says, media)
            }
            Body::Graphql { query, variables } => {
                let own = json!({
                    "query": self.scopes.text(query),
                    "variables": self.scopes.text(variables),
                });
                (json!({ "mode": "graphql", "graphql": own }), String::new())
            }
            Body::Form(rows) => {
                let rows: Vec<Value> = rows
                    .iter()
                    .map(|row| {
                        let value = self.scopes.text(&row.value);
                        self.row(row, &value)
                    })
                    .collect();
                let says = json!({ "mode": "urlencoded", "urlencoded": rows });
                (says, String::new())
            }
            Body::Parts(parts) => {
                let mut rows = Vec::new();
                for Part {
                    row,
                    is_file,
                    media,
                } in parts
                {
                    let value = self.scopes.text(&row.value);
                    let mut says = self.row(row, &value);
                    if *is_file {
                        says["type"] = "file".into();
                        says["src"] = says["value"].take();
                    }
                    says["contentType"] = self.scopes.text(media).into();
                    rows.push(says);
                }
                let says = json!({ "mode": "formdata", "formdata": rows });
                (says, String::new())
            }
            Body::File { name, media } => {
                let src = self.scopes.text(name);
                let says = json!({ "mode": "file", "file": { "src": src } });
                (says, media.trim().to_owned())
            }
        }
    }

    fn row(&mut self, row: &Row, value: &str) -> Value {
        json!({
            "key": self.scopes.text(row.name.trim()),
            "value": value,
            "disabled": !row.enabled,
            "description": row.description,
        })
    }
}
