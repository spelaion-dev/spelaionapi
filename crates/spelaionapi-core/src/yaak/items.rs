//! A folder and a request of Yaak's.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use percent_encoding::percent_decode_str;
use serde_json::Value;

use super::templates::{json, known};
use crate::collections::OnlyHttp;
use crate::importing::{
    Body, Common, Folder, Part, Request, Row, Variable, Variables, Who, Written,
};
use crate::postman::{
    LARGEST, NotPostman, Sensitive, What, for_people, is_true, list, sensitive_in, text_of,
};

pub(super) fn text(says: &Value, field: &str) -> String {
    says.get(field).map(text_of).unwrap_or_default()
}

/// How much is written for what is inside of something, all together.
#[derive(Default)]
pub(super) struct Room(u64);

impl Room {
    fn takes(&mut self, letters: usize) -> Result<(), NotPostman> {
        self.0 += letters as u64;
        if self.0 > LARGEST {
            return Err(NotPostman::TooLarge);
        }
        Ok(())
    }
}

/// What a workspace and its folders give to what is in them, and has no place in a folder here.
#[derive(Clone, Default)]
pub(super) struct Given {
    /// The parameters of each one, from the workspace in, with their names as they are known.
    parameters: Vec<Rc<Vec<(String, Row)>>>,
    follow_redirects: Option<bool>,
    http_version: Option<OnlyHttp>,
    /// Only when they do not: that they do is what is usual here too.
    send_cookies: Option<bool>,
    accept_cookies: Option<bool>,
    timeout: Option<u64>,
}

impl Given {
    /// The same, for what is in `says` too.
    pub fn with(&self, says: &Value) -> Self {
        let mut now = self.clone();
        now.settle(says);
        let own = rows(says, "urlParameters");
        if !own.is_empty() {
            let own = own.into_iter().map(|row| (known(&row.name), row));
            now.parameters.push(Rc::new(own.collect()));
        }
        now
    }

    fn settle(&mut self, says: &Value) {
        if let Some(follows) = setting(says, "settingFollowRedirects") {
            self.follow_redirects = follows.as_bool();
        }
        if let Some(version) = setting(says, "settingHttpVersion") {
            self.http_version = only_http(&text_of(version));
        }
        for (field, kept) in [
            ("settingSendCookies", &mut self.send_cookies),
            ("settingStoreCookies", &mut self.accept_cookies),
        ] {
            if let Some(own) = setting(says, field) {
                *kept = own.as_bool().filter(|own| !own);
            }
        }
        // In milliseconds, and 0 is none.
        if let Some(timeout) = setting(says, "settingRequestTimeout") {
            let own = timeout.as_u64().filter(|own| *own > 0);
            self.timeout = own.map(|own| own.div_ceil(1000));
        }
    }

    /// The parameters that a request to `url` with `own` gets. The nearest one that has a name
    /// says it, also when it is off there: then none is sent. The address is the nearest of all:
    /// the key of all is not for a server that has another one written there.
    fn parameters(&self, own: &[Row], url: &str, room: &mut Room) -> Result<Vec<Row>, NotPostman> {
        if self.parameters.is_empty() {
            return Ok(Vec::new());
        }
        let mut here = said_in(&known(url));
        here.extend(own.iter().map(|row| known(&row.name)));
        let mut said: BTreeSet<&str> = here.iter().map(String::as_str).collect();
        let mut found: Vec<Vec<Row>> = Vec::new();
        for level in self.parameters.iter().rev() {
            let letters = level
                .iter()
                .map(|(_, row)| row.name.len() + row.value.len() + 64);
            room.takes(letters.sum())?;
            let sent = level.iter().filter(|(name, row)| {
                row.enabled && !name.is_empty() && !said.contains(name.as_str())
            });
            found.push(sent.map(|(_, row)| row.clone()).collect());
            said.extend(level.iter().map(|(name, _)| name.as_str()));
        }
        Ok(found.into_iter().rev().flatten().collect())
    }
}

/// The names that an address says by itself: those of its query, as they are read there, and each
/// `:name` of its path, which only a parameter of the request itself fills.
fn said_in(url: &str) -> BTreeSet<String> {
    let parts = url.split('/').skip(1);
    let parts = parts.filter_map(|part| part.strip_prefix(':'));
    let of_path = parts.map(|name| {
        let end = name.find([':', '?', '#']).unwrap_or(name.len());
        format!(":{}", &name[..end])
    });
    let address = url.split_once('#').map_or(url, |(address, _)| address);
    let query = address.split_once('?').map(|(_, query)| query);
    let of_query = query.into_iter().flat_map(|query| query.split('&'));
    let of_query = of_query.map(|pair| {
        let name = pair.split_once('=').map_or(pair, |(name, _)| name);
        let name = name.replace('+', " ");
        let name = percent_decode_str(&name).decode_utf8();
        name.unwrap_or_default().into_owned()
    });
    of_path.chain(of_query).collect()
}

/// What `says` says of a setting: a workspace always says something, and all else only when it
/// is turned on there.
fn setting<'a>(says: &'a Value, field: &str) -> Option<&'a Value> {
    let own = says.get(field)?;
    if own.is_object() {
        return own.get("value").filter(|_| is_true(own, "enabled"));
    }
    Some(own).filter(|own| !own.is_null())
}

/// The only version of HTTP that `named` is there. `None`: any, or one that is not here.
fn only_http(named: &str) -> Option<OnlyHttp> {
    match named {
        "http1" => Some(OnlyHttp::Http1_1),
        "http2" => Some(OnlyHttp::Http2),
        _ => None,
    }
}

pub(super) fn folder(says: &Value, variables: Variables, left_out: Vec<What>) -> Folder {
    let mut common = common(says);
    common.variables = variables;
    common.left_out.extend(left_out);
    Folder {
        name: text(says, "name"),
        description: text(says, "description"),
        says: common,
        ..Folder::default()
    }
}

fn common(says: &Value) -> Common {
    let mut left_out = Vec::new();
    let validates = setting(says, "settingValidateCertificates");
    if validates.and_then(Value::as_bool) == Some(false) {
        left_out.push(What::VerificationOff);
    }
    let version = setting(says, "settingHttpVersion").map(text_of);
    if version.is_some_and(|version| version != "auto" && only_http(&version).is_none()) {
        left_out.push(What::Setting("httpVersion".to_owned()));
    }
    if !list(says, "settingDnsOverrides").is_empty() {
        left_out.push(What::Setting("dnsOverrides".to_owned()));
    }
    Common {
        headers: with_one_cookie(rows(says, "headers")),
        auth: who(says, &mut left_out),
        variables: Variables::default(),
        sensitive: sensitive(says),
        left_out,
    }
}

/// The same as `sensitive`, of a request that has no place here: with what its address has.
pub(super) fn sensitive_of_other(says: &Value) -> Vec<Sensitive> {
    let mut found = sensitive(says);
    found.push(Sensitive::address(text(says, "url")));
    found
}

/// All that `says` has in the place of a credential, sent or not.
fn sensitive(says: &Value) -> Vec<Sensitive> {
    let mut found = sensitive_in(says.get("authentication").unwrap_or(&Value::Null));
    for field in ["headers", "metadata", "urlParameters"] {
        found.extend(rows(says, field).iter().map(Row::sensitive));
    }
    found
}

fn rows(says: &Value, field: &str) -> Vec<Row> {
    list(says, field).iter().map(row).collect()
}

fn row(says: &Value) -> Row {
    Row {
        name: text(says, "name"),
        value: text(says, "value"),
        enabled: says.get("enabled").and_then(Value::as_bool) != Some(false),
        description: String::new(),
    }
}

/// The headers `Cookie` that are on are sent as one.
fn with_one_cookie(mut rows: Vec<Row>) -> Vec<Row> {
    let is_one = |row: &Row| row.enabled && row.name.trim().eq_ignore_ascii_case("cookie");
    let all: Vec<&str> = rows
        .iter()
        .filter(|row| is_one(row))
        .map(|row| row.value.as_str())
        .collect();
    if all.len() < 2 {
        return rows;
    }
    let mut whole = Some(all.join("; "));
    rows.retain_mut(|row| {
        if !is_one(row) {
            return true;
        }
        let first = whole.take();
        let is_first = first.is_some();
        row.value = first.unwrap_or_default();
        is_first
    });
    rows
}

/// Who sends it. `None` when it is what it is in that says it.
fn who(says: &Value, left_out: &mut Vec<What>) -> Option<Who> {
    let kind = text(says, "authenticationType");
    if kind.is_empty() {
        return None;
    }
    let own = says.get("authentication").unwrap_or(&Value::Null);
    let is_off = match own.get("disabled") {
        None | Some(Value::Null | Value::Bool(false)) => false,
        // It is worked out each time: nobody can say here who sends it.
        Some(Value::String(says)) if !matches!(says.trim(), "" | "true" | "false") => {
            left_out.push(What::Auth(for_people(&kind)));
            return Some(Who::Nobody);
        }
        Some(Value::String(says)) => says.trim() != "false",
        Some(_) => true,
    };
    if kind == "none" || is_off {
        return Some(Who::Nobody);
    }
    let text = |field: &str| text(own, field);
    Some(match kind.as_str() {
        "basic" => Who::Basic {
            username: text("username"),
            password: text("password"),
        },
        "bearer" => {
            let prefix = own.get("prefix").filter(|own| !own.is_null());
            let prefix = prefix.map_or_else(|| "Bearer".to_owned(), text_of);
            let (prefix, token) = (prefix.trim(), text("token"));
            if prefix.eq_ignore_ascii_case("bearer") {
                Who::Bearer(token.trim().to_owned())
            } else {
                Who::Key {
                    name: "Authorization".to_owned(),
                    value: format!("{prefix} {token}").trim().to_owned(),
                    is_in_query: false,
                }
            }
        }
        "apikey" => Who::Key {
            name: text("key"),
            value: text("value"),
            is_in_query: text("location") == "query",
        },
        _ => Who::Other(kind),
    })
}

/// What a request of `inside` sends, in what gives it `given`.
pub(super) fn request(says: &Value, given: &Given, room: &mut Room) -> Result<Request, NotPostman> {
    let mut common = common(says);
    let mut settled = given.clone();
    settled.settle(says);
    let mut own = rows(says, "urlParameters");
    let url = with_its_scheme(text(says, "url").trim());
    let mut query = given.parameters(&own, &url, room)?;
    let (url, path) = in_path(&url, &mut own, &mut common.variables);
    query.append(&mut own);
    let method = text(says, "method");
    let mut body = body(says, &mut common.left_out);
    if method.trim().eq_ignore_ascii_case("get")
        && let Body::Graphql {
            query: asked,
            variables,
            operation,
        } = &body
    {
        // Then it is in the address.
        let parts = [
            ("query", asked),
            ("variables", variables),
            ("operationName", operation),
        ];
        query.retain(|row| !row.enabled || parts.iter().all(|(name, _)| row.name != *name));
        for (name, value) in parts {
            if name == "query" || !value.trim().is_empty() {
                query.push(Row {
                    name: name.to_owned(),
                    value: value.clone(),
                    enabled: true,
                    description: String::new(),
                });
            }
        }
        body = Body::None;
    }
    Ok(Request {
        name: text(says, "name"),
        description: text(says, "description"),
        says: common,
        wins: None,
        method,
        url,
        query,
        written: Written::Apart,
        path,
        body,
        follow_redirects: settled.follow_redirects,
        max_redirects: None,
        http_version: settled.http_version,
        send_cookies: settled.send_cookies,
        accept_cookies: settled.accept_cookies,
        encodes_nothing: false,
        timeout: settled.timeout,
        key: None,
    })
}

/// Yaak sends to `https://` what does not say it, when its name ends in one of these. All else
/// goes to `http://`, as Postman's does.
fn with_its_scheme(url: &str) -> String {
    let host = url.split(['/', '?', '#', ':']).next().unwrap_or_default();
    let is_secure = !url.contains("://")
        && [".app", ".dev", ".page"]
            .into_iter()
            .any(|end| host.to_lowercase().ends_with(end));
    if is_secure {
        format!("https://{url}")
    } else {
        url.to_owned()
    }
}

/// `url`, and what each `:name` of its path is worth: that is what a parameter called so says,
/// which is not one then. A name ends at another `:`, and here only a whole part of a path has
/// one: the others are variables, of this request alone.
fn in_path(url: &str, own: &mut Vec<Row>, variables: &mut Variables) -> (String, Path) {
    let mut values: BTreeMap<&str, &str> = BTreeMap::new();
    for row in own.iter().filter(|row| row.enabled) {
        if row.name.len() > 1 && row.name.starts_with(':') {
            values.entry(&row.name).or_insert(&row.value);
        }
    }
    if values.is_empty() {
        return (url.to_owned(), Path::new());
    }
    let (address, others) = url.split_at(url.find(['?', '#']).unwrap_or(url.len()));
    let mut now = String::with_capacity(url.len());
    let mut path: BTreeMap<&str, &str> = BTreeMap::new();
    let mut apart: BTreeMap<&str, &str> = BTreeMap::new();
    let mut rest = address;
    while let Some(at) = rest.find("/:") {
        now.push_str(&rest[..=at]);
        rest = &rest[at + 1..];
        let len = rest[1..].find(['/', ':']).map_or(rest.len(), |len| len + 1);
        let (name, after) = rest.split_at(len);
        rest = after;
        match values.get(name) {
            Some(value) if after.starts_with(':') => {
                apart.insert(name, value);
                now.push_str(&format!("${{[ {} ]}}", as_a_variable(name)));
            }
            Some(value) => {
                path.insert(name, value);
                now.push_str(name);
            }
            None => now.push_str(name),
        }
    }
    now.push_str(rest);
    now.push_str(others);
    let text = |(name, value): (&&str, &&str)| (name[1..].to_owned(), (*value).to_owned());
    let found = path.iter().map(text).collect();
    for (name, value) in &apart {
        variables.all.push(Variable {
            name: as_a_variable(name),
            value: (*value).to_owned(),
            inside: Vec::new(),
        });
    }
    let used: BTreeSet<String> = path
        .keys()
        .chain(apart.keys())
        .map(|one| (*one).to_owned())
        .collect();
    own.retain(|row| !row.enabled || !used.contains(&row.name));
    (now, found)
}

/// What each `:name` of a path is worth.
type Path = Vec<(String, String)>;

/// `:id` as a variable that can be written in a template, and that is no other of the person's.
fn as_a_variable(name: &str) -> String {
    let is_one = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
    let own = name[1..].chars().map(|c| if is_one(c) { c } else { '_' });
    format!("path.{}", own.collect::<String>())
}

fn body(says: &Value, left_out: &mut Vec<What>) -> Body {
    let kind = text(says, "bodyType");
    let own = says.get("body").unwrap_or(&Value::Null);
    match kind.as_str() {
        "" => Body::None,
        "binary" => Body::File {
            name: text(own, "filePath"),
            media: String::new(),
        },
        "graphql" => Body::Graphql {
            query: text(own, "query"),
            variables: json(&text(own, "variables")),
            operation: text(own, "operationName"),
        },
        "application/x-www-form-urlencoded" => Body::Form(rows(own, "form")),
        "multipart/form-data" => {
            let form = list(own, "form").iter();
            Body::Parts(form.map(|says| part(says, left_out)).collect())
        }
        _ if own.get("text").is_none() => {
            left_out.push(What::BodyKind(for_people(&kind)));
            Body::None
        }
        _ => {
            let written = text(own, "text");
            let is_a_json = kind == "application/json" && !is_true(own, "sendJsonComments");
            Body::Text {
                text: if is_a_json { json(&written) } else { written },
                media: if kind.contains('/') {
                    kind
                } else {
                    String::new()
                },
            }
        }
    }
}

fn part(says: &Value, left_out: &mut Vec<What>) -> Part {
    let mut row = row(says);
    let file = text(says, "file");
    let is_file = !file.is_empty();
    if is_file {
        let named = text(says, "filename");
        let last = file.rsplit(['/', '\\']).next().unwrap_or_default();
        if row.enabled && !named.is_empty() && named != last {
            left_out.push(What::Setting("filename".to_owned()));
        }
        row.value = file;
    }
    Part {
        row,
        is_file,
        media: text(says, "contentType"),
    }
}
