//! What a browser saves of a page's traffic (a HAR), as a collection: the requests that the
//! person chooses. It has the sessions of whoever saved it. No value of a secret goes to a file
//! nor to the keychain: each is a variable that is asked for.
//!
//! - `secret_places`: what is a secret here, and where else each one is.
//!
//! Nothing that a server answered is kept. It is only read for the secrets that it gave.

mod secret_places;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use serde_json::Value;
use url::form_urlencoded;

pub(crate) use secret_places::{Forgotten, more_in_address, more_in_text, more_in_value};

use crate::collections::{
    Body, Content, FolderDefaults, Request, Row, encoded_in_path, split_address, variable_names,
};
use crate::curl::{Pasted, sent};
use crate::importing::{MOST, Sent, item_of, title_of};
use crate::postman::{
    Import, LeftOut, NewEnvironment, NewFolder, NewRequest, NewVariable, NotPostman, Reader, What,
    Worth, for_people, go_after_one_address, texts_of,
};

/// What a page asked for a thing for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// What a script of the page asked for, and all that nothing says what it is.
    Data,
    Page,
    Script,
    Style,
    Image,
    Font,
    Media,
}

impl Kind {
    /// Whether one arrives when nobody says another thing.
    fn is_chosen(self) -> bool {
        match self {
            Self::Data | Self::Page | Self::Script | Self::Font | Self::Media => true,
            Self::Style | Self::Image => false,
        }
    }
}

/// The requests of a HAR. No value of their secrets is here.
pub(crate) struct Recorded {
    name: String,
    requests: Vec<One>,
    /// Of what is not a request that can be one here.
    left_out: Vec<LeftOut>,
    /// The variables in the place of the secrets, each with the server it is of.
    secrets: Vec<(String, String)>,
}

struct One {
    kind: Kind,
    method: String,
    name: String,
    server: String,
    /// Nothing, when it cannot be a request here.
    says: Option<Request>,
    what: Vec<What>,
    /// The variables that it has.
    uses: BTreeSet<String>,
}

/// Whether `says` is a HAR.
pub(crate) fn is_one(says: &Value) -> bool {
    says.pointer("/log/entries").is_some_and(Value::is_array)
}

/// The headers that a browser writes by itself, of itself, of its page or of what it has kept: a
/// request that somebody else sends is the same without them. `Referer` is a whole address of
/// the page, and the two last ones ask for no answer when nothing changed.
const OF_THE_BROWSER: [&str; 14] = [
    "accept-encoding",
    "alt-used",
    "connection",
    "dnt",
    "host",
    "keep-alive",
    "priority",
    "proxy-connection",
    "referer",
    "te",
    "upgrade-insecure-requests",
    "x-client-data",
    "if-modified-since",
    "if-none-match",
];

fn is_of_the_browser(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("sec-") || OF_THE_BROWSER.contains(&name.as_str())
}

/// The longest answer that is looked at for the secrets that it gave.
const LONGEST_ANSWER: usize = 256 * 1024;

fn text<'a>(says: &'a Value, at: &str) -> &'a str {
    says.pointer(at).and_then(Value::as_str).unwrap_or_default()
}

fn list<'a>(says: &'a Value, at: &str) -> &'a [Value] {
    let list = says.pointer(at).and_then(Value::as_array);
    list.map_or(&[], Vec::as_slice)
}

/// The name and the value of each row, as they are written.
fn pairs<'a>(says: &'a Value, at: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    let one = |row: &'a Value| (text(row, "/name"), text(row, "/value"));
    list(says, at).iter().map(one)
}

impl Recorded {
    /// Reads the HAR `says`, of the file `name`. One request that is not as it should be never
    /// stops the others.
    pub fn read(name: &str, says: &Value) -> Result<Self, NotPostman> {
        let entries = list(says, "/log/entries");
        if entries.len() > MOST {
            return Err(NotPostman::TooManyRequests);
        }
        let mut reader = Reader::default();
        reader.taken_out.forgotten = Some(Forgotten::default());
        let mut requests = Vec::new();
        let mut left_out = Vec::new();
        for entry in entries {
            match read_one(entry, &mut reader) {
                Ok(one) => requests.push(one),
                Err(what) => left_out.push(LeftOut {
                    place: Vec::new(),
                    what,
                }),
            }
        }
        let forgotten = reader.taken_out.forgotten.take().unwrap_or_default();
        let everywhere = forgotten.everywhere()?;
        for one in &mut requests {
            if let Some(says) = &mut one.says {
                everywhere.take_out_of(says);
                without_names(says, &mut one.what, |name| everywhere.is_in(name));
            }
            for what in &mut one.what {
                if let What::File(name) | What::Row(name) | What::LiteralBraces(name) = what
                    && everywhere.is_in(name)
                {
                    "…".clone_into(name);
                }
            }
            if let Some(says) = &one.says {
                one.name = title_of(&says.url);
                let texts = texts_of(says).into_iter();
                let names = texts.flat_map(variable_names).map(str::to_owned);
                one.uses = names.collect();
            }
        }
        let name = for_people(name);
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(Self {
            name: if name.is_empty() {
                "HAR".to_owned()
            } else {
                name
            },
            requests,
            left_out,
            secrets: forgotten.servers.into_iter().collect(),
        })
    }

    pub fn len(&self) -> usize {
        self.requests.len()
    }

    pub fn sent(&self) -> impl Iterator<Item = Sent> {
        self.requests.iter().map(|one| Sent {
            method: one.method.clone(),
            name: one.name.clone(),
            server: one.server.clone(),
            kind: one.kind,
            is_chosen: one.kind.is_chosen() && one.says.is_some(),
        })
    }

    fn of<'a>(&'a self, chosen: &'a BTreeSet<usize>) -> impl Iterator<Item = &'a One> {
        chosen.iter().filter_map(|at| self.requests.get(*at))
    }

    /// The variables of the `chosen` ones, by their server.
    fn used<'a>(&'a self, chosen: &BTreeSet<usize>) -> Vec<&'a (String, String)> {
        let uses: BTreeSet<&String> = self.of(chosen).flat_map(|one| &one.uses).collect();
        let secrets = self.secrets.iter();
        secrets.filter(|(name, _)| uses.contains(name)).collect()
    }

    pub fn forgotten(&self, chosen: &BTreeSet<usize>) -> Vec<crate::importing::Forgotten> {
        let used = self.used(chosen);
        let servers: BTreeSet<&String> = used.iter().map(|(_, server)| server).collect();
        let count = |server: &String| used.iter().filter(|(_, own)| own == server).count();
        let one = |server: &String| crate::importing::Forgotten {
            server: server.clone(),
            secrets: count(server),
        };
        servers.into_iter().map(one).collect()
    }

    /// The `chosen` ones as a collection, with a folder for each server when they are of several,
    /// and an environment that asks for their secrets.
    pub fn import(&self, chosen: &BTreeSet<usize>) -> Import {
        let folder = |name: &str| NewFolder {
            name: name.to_owned(),
            says: FolderDefaults::default(),
            folders: Vec::new(),
            requests: Vec::new(),
        };
        let servers: BTreeSet<&str> = self.of(chosen).map(|one| one.server.as_str()).collect();
        let mut collection = folder(&self.name);
        if servers.len() > 1 {
            collection.folders = servers.iter().map(|server| folder(server)).collect();
        }
        let mut left_out: Vec<LeftOut> = Vec::new();
        let mut of_the_browser = BTreeSet::new();
        for one in self.of(chosen) {
            let mut place = vec![self.name.clone()];
            place.extend((servers.len() > 1).then(|| one.server.clone()));
            place.push(one.name.clone());
            for what in &one.what {
                match what {
                    // Every request has the same ones: they are told once.
                    What::BrowserHeader(name) => {
                        of_the_browser.insert(name.to_ascii_lowercase());
                    }
                    what => left_out.push(LeftOut {
                        place: place.clone(),
                        what: what.clone(),
                    }),
                }
            }
            let inside = collection.folders.iter_mut();
            let inside = { inside }.find(|folder| folder.name == one.server);
            if let Some(says) = &one.says {
                let request = NewRequest {
                    name: one.name.clone(),
                    says: says.clone(),
                };
                inside
                    .map_or(&mut collection.requests, |folder| &mut folder.requests)
                    .push(request);
            }
        }
        left_out.extend(of_the_browser.into_iter().map(|name| LeftOut {
            place: vec![self.name.clone()],
            what: What::BrowserHeader(name),
        }));
        left_out.extend(self.left_out.iter().cloned());
        go_after_one_address(&mut collection);
        let asked = |(name, _): &(String, String)| NewVariable {
            name: name.clone(),
            worth: Worth::Asked,
        };
        let environment = NewEnvironment {
            name: self.name.clone(),
            variables: self.used(chosen).into_iter().map(asked).collect(),
        };
        let is_empty = chosen.is_empty();
        Import {
            collections: if is_empty {
                Vec::new()
            } else {
                vec![collection]
            },
            environments: if environment.variables.is_empty() {
                Vec::new()
            } else {
                vec![environment]
            },
            left_out,
            no_value: Vec::new(),
        }
    }
}

/// A request of the traffic. What is no request that can be sent here is told by its scheme.
fn read_one(entry: &Value, reader: &mut Reader) -> Result<One, What> {
    let url = text(entry, "/request/url");
    let scheme = url.split(':').next().unwrap_or_default().to_lowercase();
    if !["http", "https"].contains(&scheme.as_str()) {
        let is_word = scheme.len() <= 20
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        let scheme = if is_word { scheme } else { String::new() };
        return Err(What::RequestKind(scheme));
    }
    let mut what = Vec::new();
    let method = text(entry, "/request/method").to_owned();
    let address = without_braces(url, &mut what);
    let mut headers = Vec::new();
    for (name, value) in pairs(entry, "/request/headers") {
        if is_of_the_browser(name) {
            what.push(What::BrowserHeader(name.to_owned()));
        } else if value.contains("{{") {
            what.push(What::LiteralBraces(for_people(name)));
        } else {
            headers.push((name.to_owned(), value.to_owned()));
        }
    }
    let body = body_of(entry, &mut headers, &mut what);
    let pasted = sent(&method, &address, headers, body);
    let mut pasted = pasted.map_err(|_| What::RequestKind(scheme))?;
    without_braces_in_the_body(&mut pasted, &mut what);

    let server = server_of(&pasted.address);
    if let Some(forgotten) = &mut reader.taken_out.forgotten {
        forgotten.starts(&server);
        for (name, value) in pairs(entry, "/response/headers") {
            if name.eq_ignore_ascii_case("set-cookie") {
                // Firefox writes several in one value, each in its line.
                for line in value.lines() {
                    let own = line.split(';').next().unwrap_or_default();
                    let (name, value) = own.split_once('=').unwrap_or(("", own));
                    forgotten.cookie(&mut reader.names, name, value);
                }
            }
        }
        let answer = text(entry, "/response/content/text");
        let is_json = text(entry, "/response/content/mimeType").contains("json");
        if is_json && answer.len() <= LONGEST_ANSWER {
            forgotten.answered(&mut reader.names, answer);
        }
        for Row { name, value, .. } in &pasted.headers {
            let value = value.as_deref().unwrap_or_default();
            if let Some((scheme, own)) = value.trim().split_once(' ')
                && scheme.eq_ignore_ascii_case("basic")
                && name.to_lowercase().ends_with("authorization")
            {
                forgotten.basic(&mut reader.names, own);
            }
        }
        // What was answered is not of this request.
        forgotten.starts(&server);
    }
    let item = item_of("request", &pasted);
    let read = reader.request(&item, &mut Vec::new());
    let left_out = std::mem::take(&mut reader.left_out);
    what.extend(left_out.into_iter().map(|one| one.what));
    Ok(One {
        kind: kind_of(entry, url),
        name: server.clone(),
        server,
        says: read.map(|one| one.says),
        what,
        uses: BTreeSet::new(),
        method,
    })
}

/// The host of an address, with its port.
fn server_of(address: &str) -> String {
    let start = split_address(address).map_or(address, |(start, _)| start);
    let host = start.split_once("://").map_or(start, |(_, host)| host);
    let host = host.split(['/', '?', '#']).next().unwrap_or_default();
    host.rsplit('@').next().unwrap_or_default().to_lowercase()
}

/// `address` with none of the `{{` that would be a variable here.
fn without_braces(address: &str, what: &mut Vec<What>) -> String {
    let address = address.split('#').next().unwrap_or_default();
    let (path, query) = match address.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (address, None),
    };
    let mut now = path.replace("{{", &encoded_in_path("{{"));
    let mut sign = '?';
    for piece in query.unwrap_or_default().split('&') {
        let (name, value) = form_urlencoded::parse(piece.as_bytes())
            .next()
            .unwrap_or_default();
        if name.contains("{{") || value.contains("{{") {
            what.push(What::LiteralBraces(for_people(&name)));
        } else if !piece.is_empty() {
            now.push(sign);
            now.push_str(piece);
            sign = '&';
        }
    }
    now
}

/// The text of the body. A browser may only have its fields, apart.
fn body_of(
    entry: &Value,
    headers: &mut Vec<(String, String)>,
    what: &mut Vec<What>,
) -> Option<String> {
    let sent = entry.pointer("/request/postData")?;
    let mut kind = text(sent, "/mimeType").to_owned();
    let is_type = |(name, _): &&(String, String)| name.eq_ignore_ascii_case("content-type");
    match headers.iter().find(is_type) {
        Some((_, own)) => own.clone_into(&mut kind),
        None if !kind.is_empty() && !kind.contains("{{") => {
            headers.push(("Content-Type".to_owned(), kind.clone()));
        }
        None => {}
    }
    let media = kind.split(';').next().unwrap_or_default().trim();
    let written = text(sent, "/text");
    let is_binary = !text(sent, "/encoding").is_empty()
        || written.contains(['\0', '\u{fffd}'])
        || media == "application/octet-stream";
    if !written.is_empty() && is_binary && media != "multipart/form-data" {
        what.push(What::BodyKind(for_people(media)));
        return None;
    }
    if !written.is_empty() {
        return Some(written.to_owned());
    }
    if media == "application/x-www-form-urlencoded" {
        let mut form = form_urlencoded::Serializer::new(String::new());
        for (name, value) in pairs(sent, "/params") {
            // As they are written in it, encoded.
            let own = format!("{name}={value}");
            form.extend_pairs(form_urlencoded::parse(own.as_bytes()));
        }
        return Some(form.finish()).filter(|form| !form.is_empty());
    }
    if !list(sent, "/params").is_empty() || media == "multipart/form-data" {
        what.push(What::BodyKind(for_people(media)));
    }
    None
}

/// Takes out of the body what has a `{{`: a JSON can say it in another way.
fn without_braces_in_the_body(pasted: &mut Pasted, what: &mut Vec<What>) {
    let mut told = |name: &str| what.push(What::LiteralBraces(for_people(name)));
    let has = |text: Option<&String>| text.is_some_and(|text| text.contains("{{"));
    match &mut pasted.body {
        Some(Body::Json(Content::Text { text, .. })) if text.contains("{{") => {
            if serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok() {
                // Only a string of it can have two together.
                *text = text.replace("{{", "{\\u007b");
            } else {
                told("");
                pasted.body = None;
            }
        }
        Some(Body::Xml(Content::Text { text, .. }) | Body::Text(Content::Text { text, .. }))
            if text.contains("{{") =>
        {
            told("");
            pasted.body = None;
        }
        Some(Body::Form { fields }) => fields.retain(|row| {
            let is_one = has(row.value.as_ref()) || row.name.contains("{{");
            if is_one {
                told(&row.name);
            }
            !is_one
        }),
        Some(Body::Multipart { parts }) => parts.retain(|part| {
            let mut texts = [&part.value, &part.content_type].into_iter();
            let is_one = part.name.contains("{{") || texts.any(|text| has(text.as_ref()));
            if is_one {
                told(&part.name);
            }
            !is_one
        }),
        Some(Body::Json(_) | Body::Xml(_) | Body::Text(_) | Body::File { .. }) | None => {}
    }
}

/// Leaves out the rows whose name has a secret in it: a variable cannot be there.
fn without_names(says: &mut Request, what: &mut Vec<What>, is_secret: impl Fn(&str) -> bool) {
    let mut left = false;
    let mut keeps = |name: &str| {
        let is_one = is_secret(name);
        left |= is_one;
        !is_one
    };
    says.query.retain(|row| keeps(&row.name));
    says.headers.retain(|row| keeps(&row.name));
    match &mut says.body {
        Some(Body::Form { fields }) => fields.retain(|row| keeps(&row.name)),
        Some(Body::Multipart { parts }) => {
            parts.retain(|part| keeps(&part.name) && part.file.as_deref().is_none_or(&mut keeps))
        }
        Some(Body::Json(_) | Body::Xml(_) | Body::Text(_) | Body::File { .. }) | None => {}
    }
    if left {
        what.push(What::Row("…".to_owned()));
    }
}

/// Chrome says what each one was for. Of the others, what was answered tells it, or the address
/// when it was kept from before.
fn kind_of(entry: &Value, url: &str) -> Kind {
    match text(entry, "/_resourceType") {
        "document" => return Kind::Page,
        "script" => return Kind::Script,
        "stylesheet" => return Kind::Style,
        "image" => return Kind::Image,
        "font" => return Kind::Font,
        "media" | "texttrack" => return Kind::Media,
        "xhr" | "fetch" | "eventsource" | "ping" | "preflight" | "beacon" => return Kind::Data,
        _ => {}
    }
    let kind = text(entry, "/response/content/mimeType").to_ascii_lowercase();
    let media = kind.split(';').next().unwrap_or_default().trim();
    let of_media = match media {
        "text/css" => Some(Kind::Style),
        "text/html" | "application/xhtml+xml" => Some(Kind::Page),
        media if media.starts_with("image/") => Some(Kind::Image),
        media if media.contains("font") => Some(Kind::Font),
        media if media.starts_with("audio/") || media.starts_with("video/") => Some(Kind::Media),
        media if media.ends_with("javascript") || media.ends_with("ecmascript") => {
            Some(Kind::Script)
        }
        "" | "x-unknown" | "application/x-unknown" | "text/plain" => None,
        _ => Some(Kind::Data),
    };
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let end = path.rsplit(['/', '.']).next().unwrap_or_default();
    of_media.unwrap_or_else(|| match end.to_ascii_lowercase().as_str() {
        "css" => Kind::Style,
        "js" | "mjs" => Kind::Script,
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "avif" | "ico" => Kind::Image,
        "woff" | "woff2" | "ttf" | "otf" => Kind::Font,
        "mp4" | "webm" | "mp3" | "ogg" => Kind::Media,
        _ => Kind::Data,
    })
}
