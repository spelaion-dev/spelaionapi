//! A collection's folders and requests, with who sends them and what they send.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::address::{self, Address, parameters};
use super::reading::{is_true, list, name_of, text_of, used_in};
use super::secret_places::{
    Sensitive, TakenOut, description, for_people, sensitive_in, sensitive_of,
};
use super::variables::{Names, server_of};
use super::work::{AGAIN, Work};
use super::{LeftOut, NewFolder, NewRequest, What};
use crate::collections::{
    ApiKeyPlace, Auth, Body, Content, FolderDefaults, GraphQl, GraphQlDocument, Part, Request, Row,
    body_file_stays_inside, could_be_a_teams, has_made_up, has_mistyped, is_reserved,
    split_address, variable_names, with_lf, works_everywhere,
};
use crate::graphql;
use crate::secrets::{Said, is_secret_name};

/// What has been read, and what is known for what is left.
#[derive(Default)]
pub(super) struct Reader {
    pub names: Names,
    pub taken_out: TakenOut,
    pub left_out: Vec<LeftOut>,
    /// The same, to tell each once: there can be thousands.
    pub told: BTreeSet<String>,
    /// The variables that are a host with no scheme.
    pub hosts: BTreeSet<String>,
    /// The variables that the requests have.
    pub used: BTreeSet<String>,
    /// Those of them that say which server is asked.
    pub servers: BTreeSet<String>,
    /// Whether it is of another program, that says more than Postman: the headers of a folder,
    /// and how long is waited. In a file of Postman's nobody reads them.
    pub has_more: bool,
    pub work: Work,
}

/// The methods that Postman sends with no body, unless it is told to.
const NO_BODY: [&str; 5] = ["GET", "HEAD", "COPY", "PURGE", "UNLOCK"];

impl Reader {
    pub fn leave_out(&mut self, place: &[String], what: What) {
        let one = LeftOut {
            place: place.to_vec(),
            what,
        };
        // Two requests of a folder can have the same name: each one is told.
        let is_a_request = matches!(one.what, What::Refused(_));
        if self.told.insert(format!("{one:?}")) || is_a_request {
            self.left_out.push(one);
        }
    }

    pub fn collection(&mut self, says: &Value) -> NewFolder {
        let info = says.get("info").unwrap_or(&Value::Null);
        let mut place = Vec::new();
        let name = info.get("name");
        self.folder(says, name, info.get("description"), &mut place)
    }

    /// A folder, or a whole collection.
    fn folder(
        &mut self,
        says: &Value,
        name: Option<&Value>,
        description: Option<&Value>,
        place: &mut Vec<String>,
    ) -> NewFolder {
        let name = name_of(name);
        place.push(name.clone());
        self.scripts(says, place);
        // The collection's own go to each environment.
        if place.len() > 1 {
            self.variables_of(says, place);
        }
        let options = self.follows(says, place);
        let headers = says.get("header").filter(|_| self.has_more);
        let mut folder = NewFolder {
            says: FolderDefaults {
                description: described(description),
                headers: self.headers(headers, place),
                auth: self.auth(says.get("auth"), place),
                options,
                ..FolderDefaults::default()
            },
            name,
            folders: Vec::new(),
            requests: Vec::new(),
        };
        for (item, order) in list(says, "item").iter().zip((1..).map(|n: i64| n * 100)) {
            // Another program's says it, when it has one.
            let order = if self.has_more {
                item.get("order").and_then(Value::as_i64)
            } else {
                Some(order)
            };
            // As Postman tells them: a request may have no request yet.
            if item.get("item").is_some_and(Value::is_array) {
                let mut inside =
                    self.folder(item, item.get("name"), item.get("description"), place);
                inside.says.order = order;
                folder.folders.push(inside);
            } else {
                let request = self.request(item, place);
                folder.requests.extend(request.map(|mut request| {
                    request.says.order = order;
                    request
                }));
            }
        }
        place.pop();
        folder
    }

    /// A folder, or a request, has variables of its own in the format, and none here.
    fn variables_of(&mut self, says: &Value, place: &[String]) {
        for row in list(says, "variable") {
            let key = row.get("key").or_else(|| row.get("id"));
            let key = for_people(key.map(text_of).unwrap_or_default().trim());
            if !key.is_empty() {
                self.leave_out(place, What::FolderVariable(key));
            }
        }
    }

    fn scripts(&mut self, says: &Value, place: &[String]) {
        let is_script = |event: &Value| {
            let Some(script) = event.get("script") else {
                return false;
            };
            match script.get("exec").unwrap_or(script) {
                Value::Array(lines) => lines.iter().any(|line| !text_of(line).trim().is_empty()),
                Value::String(text) => !text.trim().is_empty(),
                Value::Object(_) => script.get("src").is_some(),
                Value::Null | Value::Bool(_) | Value::Number(_) => false,
            }
        };
        if list(says, "event").iter().any(is_script) {
            self.leave_out(place, What::Script);
        }
    }

    /// How it is sent, of what can be said here.
    fn follows(&mut self, says: &Value, place: &[String]) -> crate::collections::Options {
        let mut options = crate::collections::Options::default();
        let behavior = says.get("protocolProfileBehavior");
        for (name, value) in behavior.and_then(Value::as_object).into_iter().flatten() {
            match (name.as_str(), value) {
                ("followRedirects", Value::Bool(follows)) => {
                    options.follow_redirects = Some(*follows);
                }
                ("timeout", Value::Number(seconds)) if self.has_more => {
                    options.timeout = seconds.as_u64().and_then(|n| u32::try_from(n).ok());
                }
                ("strictSSL", Value::Bool(false)) => self.leave_out(place, What::VerificationOff),
                ("disableBodyPruning" | "strictSSL", _) => {}
                (name, _) => self.leave_out(place, What::Setting(for_people(name))),
            }
        }
        options
    }

    fn request(&mut self, item: &Value, place: &mut Vec<String>) -> Option<NewRequest> {
        let name = name_of(item.get("name"));
        place.push(name.clone());
        self.variables_of(item, place);
        let request = self.request_in(item, place);
        let request = match could_be_a_teams(&request) {
            Ok(()) => Some(NewRequest {
                name,
                says: request,
            }),
            Err(problem) => {
                self.leave_out(place, What::Refused(problem));
                None
            }
        };
        place.pop();
        request
    }

    fn request_in(&mut self, item: &Value, place: &[String]) -> Request {
        // One that is only an address.
        let says = item.get("request").unwrap_or(&Value::Null);
        let of_an_address = serde_json::json!({ "url": says });
        let says = if says.is_string() {
            &of_an_address
        } else {
            says
        };
        self.scripts(item, place);
        let answers = list(item, "response").len();
        if answers > 0 {
            self.leave_out(place, What::Examples(answers));
        }
        for (field, what) in [("certificate", What::Certificate), ("proxy", What::Proxy)] {
            let is_there = |one: &Value| one.as_object().is_some_and(|one| !one.is_empty());
            if says.get(field).is_some_and(is_there) {
                self.leave_out(place, what);
            }
        }
        let url = says.get("url").unwrap_or(&Value::Null);
        let read = address::read(url, &mut self.names);
        if read.has_fragment {
            self.leave_out(place, What::Fragment);
        }
        let method = says.get("method").map(text_of).unwrap_or_default();
        let method = if method.trim().is_empty() {
            "GET".to_owned()
        } else {
            method.trim().to_owned()
        };
        let whole = self.with_its_scheme(&read.whole);
        let mut request = Request::new(method, self.taken_out.address(&mut self.names, &whole));
        request.description = described(says.get("description").or(item.get("description")));
        request.options = self.follows(item, place);
        request.query = self.query(url, &read, place);
        // Those of a name that is not in the address too.
        for one in list(url, "variable") {
            let field = |name: &str| one.get(name).map(text_of).unwrap_or_default();
            let (name, value) = (field("key"), field("value"));
            self.marks(&Sensitive::Named { name, value });
        }
        for (name, value) in read.path {
            let value = self.taken_out.value(&mut self.names, &name, &value);
            request.path.insert(name, value);
        }
        request.headers = self.headers(says.get("header"), place);
        request.auth = self.auth(says.get("auth"), place);
        if let Some((user, password)) = read.user {
            if request.auth.is_none() {
                request.auth = Some(self.basic(&user, &password));
            } else {
                let fields = [("username", user), ("password", password)];
                let fields = fields.map(|(name, value)| (name.to_owned(), value));
                for one in sensitive_of(fields.into()) {
                    self.taken_out.marks(&one);
                }
                let what = What::SecondCredential("Authorization".to_owned());
                self.leave_out(place, what);
            }
        }
        self.one_credential(&mut request, place);
        self.body(says, item, &mut request, place);
        request
    }

    fn with_its_scheme(&self, address: &str) -> String {
        let host = variable_names(address).first().copied().unwrap_or_default();
        let starts = address.strip_prefix(&format!("{{{{{host}}}}}"));
        let is_whole = |rest: &str| rest.is_empty() || rest.starts_with(['/', ':', '.']);
        let has_one = starts.is_some_and(|rest| rest.starts_with("://"));
        if starts.is_some_and(is_whole) && !has_one && self.hosts.contains(host) {
            format!("http://{address}")
        } else {
            address.to_owned()
        }
    }

    /// A row of a header, a parameter or a field; `None` when its name cannot be sent.
    fn row(&mut self, says: &Value, place: &[String]) -> Option<Row> {
        let key = says.get("key").map(text_of).unwrap_or_default();
        let value = says.get("value").filter(|value| !value.is_null());
        let value = value.map(|value| self.names.written(&text_of(value)));
        self.made(key, value, !is_true(says, "disabled"), says, place)
    }

    /// The same, with the variables of its value as they are called here.
    fn made(
        &mut self,
        key: String,
        value: Option<String>,
        enabled: bool,
        says: &Value,
        place: &[String],
    ) -> Option<Row> {
        let key = key.trim().to_owned();
        if key.is_empty() && value.as_deref().unwrap_or_default().is_empty() {
            return None;
        }
        if key.is_empty() || key.contains("{{") || for_people(&key) != key {
            self.leave_out(place, What::Row(for_people(&key)));
            let value = value.unwrap_or_default();
            self.taken_out.marks(&Sensitive::Named { name: key, value });
            return None;
        }
        let value = value.map(|value| self.taken_out.value(&mut self.names, &key, &value));
        Some(Row {
            name: key,
            value,
            enabled,
            description: described(says.get("description")),
        })
    }

    fn query(&mut self, url: &Value, read: &Address, place: &[String]) -> Vec<Row> {
        let apart = list(url, "query");
        if apart.is_empty() {
            let written = parameters(read.query.as_deref().unwrap_or_default());
            let made = written
                .into_iter()
                .map(|(name, value)| self.made(name, value, true, &Value::Null, place));
            return made.collect::<Vec<_>>().into_iter().flatten().collect();
        }
        let mut rows = Vec::new();
        for one in apart {
            let key = one.get("key").map(text_of).unwrap_or_default();
            let value = one.get("value").filter(|value| !value.is_null());
            let value = value.map(|value| self.names.written(&address::decoded(&text_of(value))));
            let enabled = !is_true(one, "disabled");
            rows.extend(self.made(address::decoded(&key), value, enabled, one, place));
        }
        rows
    }

    fn headers(&mut self, says: Option<&Value>, place: &[String]) -> Vec<Row> {
        let mut found = Vec::new();
        let written: Vec<Value> = match says {
            Some(Value::Array(rows)) => rows.clone(),
            Some(Value::String(text)) => {
                let lines = text.lines().filter_map(|line| line.split_once(':'));
                let one = |(name, value): (&str, &str)| serde_json::json!({ "key": name.trim(), "value": value.trim() });
                lines.map(one).collect()
            }
            Some(_) | None => Vec::new(),
        };
        for says in &written {
            let Some(mut row) = self.row(says, place) else {
                continue;
            };
            // One with nothing is sent so.
            row.value.get_or_insert_default();
            let mut alone = Request::new("GET", "http://a");
            alone.headers = vec![row.clone()];
            if could_be_a_teams(&alone).is_ok() {
                found.push(row);
            } else {
                self.leave_out(place, What::Row(row.name));
            }
        }
        found
    }

    /// Only one says who sends it: what it says itself, then a header of its own, and then what
    /// its folders say.
    fn one_credential(&mut self, request: &mut Request, place: &[String]) {
        let says_who = |row: &Row| row.enabled && row.name.eq_ignore_ascii_case("authorization");
        match &request.auth {
            Some(auth) => {
                let auth = auth.clone();
                let mut second = Vec::new();
                request.headers.retain(|row| {
                    let is_second = row.enabled && auth.is_said_by(&row.name);
                    if is_second {
                        second.push(row.name.clone());
                    }
                    !is_second
                });
                for name in second {
                    self.leave_out(place, What::SecondCredential(name));
                }
            }
            None if request.headers.iter().any(says_who) => request.auth = Some(Auth::None),
            None => {}
        }
    }

    fn basic(&mut self, user: &str, password: &str) -> Auth {
        // Some services have their key as the user, with no password.
        let username = if password.is_empty() && !user.is_empty() {
            self.taken_out.credential(&mut self.names, "username", user)
        } else {
            self.taken_out.value(&mut self.names, "", user)
        };
        let password = if password.is_empty() && !user.is_empty() {
            self.taken_out.empty(&mut self.names, "no_password")
        } else {
            self.taken_out
                .credential(&mut self.names, "password", password)
        };
        Auth::Basic { username, password }
    }

    /// The variables of `one` are a secret, whether it is sent or not.
    pub fn marks(&mut self, one: &Sensitive) {
        self.work.adds(one.value().len() * AGAIN);
        let value = self.names.known(one.value());
        self.taken_out.marks(&one.with(value));
    }

    /// Where something that is worked out is a credential, what it is `made_of` is one too.
    pub fn marks_what_is_given(&mut self, made_of: &BTreeMap<String, BTreeSet<String>>) {
        for (worked, uses) in made_of {
            let Some(worked) = self.names.called(worked).cloned() else {
                continue;
            };
            let uses = uses.iter().filter_map(|name| self.names.called(name));
            let uses: Vec<String> = uses.cloned().collect();
            self.work.adds(uses.iter().map(String::len).sum());
            let taken_out = &mut self.taken_out;
            for place in [&mut taken_out.credentials, &mut taken_out.named] {
                if place.contains(&worked) {
                    place.extend(uses.iter().cloned());
                }
            }
        }
    }

    /// Who sends it; `None` when what it is in says it.
    fn auth(&mut self, says: Option<&Value>, place: &[String]) -> Option<Auth> {
        let says = says.filter(|says| says.is_object())?;
        for one in sensitive_in(says) {
            self.marks(&one);
        }
        let kind = says.get("type").map(text_of).unwrap_or_default();
        let own = says.get(&kind).unwrap_or(&Value::Null);
        // Rows, or an object in older files.
        let field = |name: &str| {
            let is_it = |one: &&Value| one.get("key").and_then(Value::as_str) == Some(name);
            let value = match own {
                Value::Array(rows) => rows.iter().find(is_it)?.get("value"),
                _ => own.get(name),
            };
            value.map(text_of)
        };
        let mut read = |name: &str| self.names.all_variables(&field(name).unwrap_or_default());
        Some(match kind.as_str() {
            "noauth" => Auth::None,
            "basic" => {
                let (user, password) = (read("username"), read("password"));
                self.basic(&user, &password)
            }
            "bearer" => {
                let token = read("token");
                Auth::Bearer {
                    token: self.taken_out.credential(&mut self.names, "token", &token),
                }
            }
            "apikey" => {
                let (name, value, at) = (read("key"), read("value"), read("in"));
                let at = if at == "query" {
                    ApiKeyPlace::Query
                } else {
                    ApiKeyPlace::Header
                };
                if !can_be_a_key(&name, at) {
                    self.leave_out(place, What::Auth(for_people(&kind)));
                    return Some(Auth::None);
                }
                Auth::ApiKey {
                    value: self.taken_out.credential(&mut self.names, &name, &value),
                    place: at,
                    name,
                }
            }
            // With none, and not with what a folder says: it would go where it was not meant to.
            _ => {
                self.leave_out(place, What::Auth(for_people(&kind)));
                Auth::None
            }
        })
    }

    fn body(&mut self, says: &Value, item: &Value, request: &mut Request, place: &[String]) {
        let Some(body) = says.get("body").filter(|body| body.is_object()) else {
            return;
        };
        let mode = body.get("mode").map(text_of).unwrap_or_default();
        let own = body.get(&mode).unwrap_or(&Value::Null);
        let is_empty = match own {
            Value::Null => true,
            Value::String(text) => text.is_empty(),
            Value::Array(rows) => rows.is_empty(),
            Value::Object(fields) => fields.is_empty(),
            Value::Bool(_) | Value::Number(_) => false,
        };
        if mode.is_empty() || mode == "none" || is_empty {
            return;
        }
        if is_true(body, "disabled") {
            return self.leave_out(place, What::BodyOff);
        }
        let behavior = item.get("protocolProfileBehavior").unwrap_or(&Value::Null);
        let method = request.method.to_uppercase();
        if NO_BODY.contains(&method.as_str()) && !is_true(behavior, "disableBodyPruning") {
            return self.leave_out(place, What::BodyNotSent);
        }
        request.body = match mode.as_str() {
            "raw" => {
                let language = body.pointer("/options/raw/language").map(text_of);
                let text = text_of(own);
                Some(self.raw(&text, language.as_deref(), request, place))
            }
            "graphql" => {
                let part = |name: &str| own.get(name).map(text_of).unwrap_or_default();
                Some(Body::Graphql(self.graphql(
                    &part("query"),
                    &part("variables"),
                    &part("operationName"),
                    place,
                )))
            }
            "urlencoded" => {
                let mut fields = Vec::new();
                for one in list(body, &mode) {
                    if let Some(mut row) = self.row(one, place) {
                        row.value.get_or_insert_default();
                        fields.push(row);
                    }
                }
                Some(Body::Form { fields })
            }
            "formdata" => {
                let mut parts = Vec::new();
                for one in list(body, &mode) {
                    self.part(one, &mut parts, place);
                }
                Some(Body::Multipart { parts })
            }
            "file" => Some(Body::File {
                file: self.file(&own.get("src").map(text_of).unwrap_or_default(), place),
            }),
            _ => {
                self.leave_out(place, What::BodyKind(for_people(&mode)));
                None
            }
        };
    }

    fn raw(
        &mut self,
        text: &str,
        language: Option<&str>,
        request: &mut Request,
        place: &[String],
    ) -> Body {
        let of_type = request
            .headers
            .iter()
            .find(|row| row.enabled && row.name.eq_ignore_ascii_case("content-type"))
            .and_then(|row| row.value.as_deref())
            .map(str::to_lowercase);
        let own_type = match language {
            Some("html") => Some("text/html"),
            Some("javascript") => Some("application/javascript"),
            Some(_) | None => None,
        };
        if let (Some(own), None) = (own_type, &of_type) {
            request.headers.push(Row::new("Content-Type", own));
        }
        let content = self.content(text, place);
        let says = |kind: &str| {
            language == Some(kind)
                || (language.is_none_or(|language| language == "text")
                    && of_type.as_deref().is_some_and(|own| own.contains(kind)))
        };
        if says("json") {
            Body::Json(content)
        } else if says("xml") {
            Body::Xml(content)
        } else {
            Body::Text(content)
        }
    }

    fn content(&mut self, text: &str, place: &[String]) -> Content {
        let text = self.names.written(&with_lf(text));
        let text = self.taken_out.text(&mut self.names, &text);
        Content::Text {
            variables: self.has_variables(&[&text], place),
            text,
        }
    }

    /// Whether the variables of the texts of a body are replaced: not when all that they have is
    /// a `{{` that starts none.
    fn has_variables(&mut self, texts: &[&str], place: &[String]) -> bool {
        let has_other_braces = texts.iter().any(|text| has_mistyped(text));
        let is_filled = |text: &&str| !variable_names(text).is_empty() || has_made_up(text);
        let are_filled = texts.iter().any(is_filled);
        if has_other_braces && are_filled {
            self.leave_out(place, What::Braces);
        }
        are_filled || !has_other_braces
    }

    fn graphql(
        &mut self,
        query: &str,
        variables: &str,
        operation: &str,
        place: &[String],
    ) -> GraphQl {
        let query = self.names.written(&with_lf(query));
        let given = self.names.written(&with_lf(variables));
        let (query, given) = (self.taken_out).graphql(&mut self.names, &query, given.trim());
        // It is the name of one of the document, which has no variables.
        let is_name = graphql::is_name(operation.trim());
        if !is_name && !operation.trim().is_empty() {
            self.leave_out(place, What::Row("operationName".to_owned()));
        }
        GraphQl {
            variables: self.has_variables(&[&query, &given], place),
            document: GraphQlDocument::Query { query },
            query_variables: (!given.is_empty()).then_some(given),
            operation: is_name.then(|| operation.trim().to_owned()),
        }
    }

    fn part(&mut self, says: &Value, parts: &mut Vec<Part>, place: &[String]) {
        let content_type = says.get("contentType").map(text_of);
        let content_type = content_type
            .map(|given| self.names.written(given.trim()))
            .filter(|given| !given.is_empty());
        let is_file = says.get("type").and_then(Value::as_str) == Some("file");
        // Its value is not looked at: what is sent is a file.
        let own = if is_file {
            serde_json::json!({
                "key": says.get("key"),
                "value": "",
                "disabled": says.get("disabled"),
                "description": says.get("description"),
            })
        } else {
            says.clone()
        };
        let Some(row) = self.row(&own, place) else {
            return;
        };
        let part = |value: Option<String>, file: Option<String>| Part {
            name: row.name.clone(),
            value,
            file,
            content_type: content_type.clone(),
            enabled: row.enabled,
            description: row.description.clone(),
        };
        if !is_file {
            parts.push(part(Some(row.value.clone().unwrap_or_default()), None));
            return;
        }
        let files: Vec<String> = match says.get("src") {
            Some(Value::Array(files)) if !files.is_empty() => files.iter().map(text_of).collect(),
            Some(file) => vec![text_of(file)],
            None => vec![String::new()],
        };
        for file in files {
            let file = self.file(&file, place);
            parts.push(part(None, Some(file)));
        }
    }

    /// How a file that Postman names is named here: beside the request, where it is not. A
    /// collection comes from anybody, and would name a private key to have it sent.
    fn file(&mut self, file: &str, place: &[String]) -> String {
        let own = file.rsplit(['/', '\\']).next().unwrap_or_default().trim();
        let can_be = !own.is_empty()
            && !own.contains("{{")
            && works_everywhere(own)
            && !is_reserved(own)
            && body_file_stays_inside("_/_", own)
            && for_people(own) == own;
        let own = if can_be { own } else { "choose-a-file" };
        self.leave_out(place, What::File(own.to_owned()));
        own.to_owned()
    }

    /// Notes the variables of `folder`, and which of them say what server is asked.
    pub fn note_used(&mut self, folder: &NewFolder) {
        let mut folders = vec![folder];
        while let Some(folder) = folders.pop() {
            folders.extend(&folder.folders);
            let mut texts: Vec<&str> = folder.says.base_url.iter().map(String::as_str).collect();
            let addresses = folder.requests.iter().map(|one| one.says.url.as_str());
            let servers = texts.iter().copied().chain(addresses).map(server_of);
            used_in(servers, &mut self.servers);
            texts.extend(texts_of_auth(folder.says.auth.as_ref()));
            let headers = folder.says.headers.iter();
            texts.extend(headers.filter_map(|row| row.value.as_deref()));
            for NewRequest { says, .. } in &folder.requests {
                texts.push(&says.url);
                texts.extend(says.path.values().map(String::as_str));
                let rows = says.query.iter().chain(&says.headers);
                texts.extend(rows.filter_map(|row| row.value.as_deref()));
                texts.extend(texts_of_auth(says.auth.as_ref()));
                match &says.body {
                    Some(Body::Json(own) | Body::Xml(own) | Body::Text(own)) => match own {
                        Content::Text {
                            text,
                            variables: true,
                        } => texts.push(text),
                        Content::Text { .. } | Content::File { .. } => {}
                    },
                    Some(Body::Form { fields }) => {
                        texts.extend(fields.iter().filter_map(|row| row.value.as_deref()));
                    }
                    Some(Body::Multipart { parts }) => {
                        let values = parts
                            .iter()
                            .flat_map(|part| [&part.value, &part.content_type]);
                        texts.extend(values.filter_map(|value| value.as_deref()));
                    }
                    Some(Body::Graphql(own)) if own.variables => {
                        if let GraphQlDocument::Query { query } = &own.document {
                            texts.push(query);
                        }
                        texts.extend(own.query_variables.as_deref());
                    }
                    Some(Body::File { .. } | Body::Graphql(_)) | None => {}
                }
            }
            used_in(texts, &mut self.used);
        }
    }
}

/// Whether a key can be sent in `name`: a folder is not written with one that cannot.
fn can_be_a_key(name: &str, place: ApiKeyPlace) -> bool {
    let mut alone = Request::new("GET", "http://a");
    alone.auth = Some(Auth::ApiKey {
        name: name.to_owned(),
        value: "{{key}}".to_owned(),
        place,
    });
    !name.contains("{{") && for_people(name) == name && could_be_a_teams(&alone).is_ok()
}

fn texts_of_auth(auth: Option<&Auth>) -> Vec<&str> {
    match auth {
        Some(Auth::Basic { username, password }) => vec![username, password],
        Some(Auth::Bearer { token }) => vec![token],
        Some(Auth::ApiKey { value, .. }) => vec![value],
        Some(Auth::Aws {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        }) => [access_key, secret_key, region, service]
            .into_iter()
            .chain(session_token)
            .map(String::as_str)
            .collect(),
        Some(Auth::None) | None => Vec::new(),
    }
}

/// A description: a text, or an object that has it.
fn described(says: Option<&Value>) -> Option<String> {
    let says = says?;
    let text = text_of(says.get("content").unwrap_or(says));
    let text = description(with_lf(&text).trim(), &Said::default());
    (!text.is_empty()).then_some(text)
}

/// The start of an address, and its path when it has one.
fn start_and_path(address: &str) -> Option<(&str, &str)> {
    let (_, path) = split_address(address)?;
    Some((&address[..address.len() - path.len()], path))
}

/// Gives the collection the `base_url` that most of its requests have, and writes them after it:
/// here, what a folder says of who sends goes only to its own server. One that goes to another
/// says it itself, as in Postman. All that is said again counts as `work`.
pub(super) fn go_after_one_address(collection: &mut NewFolder, work: &mut Work) {
    let mut times: BTreeMap<String, usize> = BTreeMap::new();
    let mut folders = vec![&*collection];
    while let Some(folder) = folders.pop() {
        folders.extend(&folder.folders);
        for request in &folder.requests {
            if let Some((start, _)) = start_and_path(&request.says.url) {
                *times.entry(start.to_owned()).or_default() += 1;
            }
        }
    }
    let most = times
        .iter()
        .max_by_key(|(start, times)| (**times, std::cmp::Reverse(*start)));
    let Some((base, _)) = most else {
        return;
    };
    let base = base.clone();
    write_after(collection, &base, None, &[], work);
    collection.says.base_url = Some(base);
}

fn write_after(
    folder: &mut NewFolder,
    base: &str,
    above: Option<&Auth>,
    headers: &[Row],
    work: &mut Work,
) {
    let given = folder.says.auth.clone().or_else(|| above.cloned());
    let letters = |rows: &[Row]| {
        let one = |row: &Row| {
            let texts = [&row.value, &row.description].into_iter().flatten();
            row.name.len() + texts.map(String::len).sum::<usize>()
        };
        rows.iter().map(one).sum::<usize>()
    };
    if work.adds(letters(headers) + letters(&folder.says.headers)) {
        return;
    }
    let mut headers = but_of(headers, &folder.says.headers);
    headers.extend(folder.says.headers.iter().cloned());
    let of_headers = letters(&headers);
    let of_auth: usize = texts_of_auth(given.as_ref())
        .into_iter()
        .map(str::len)
        .sum();
    for NewRequest { says, .. } in &mut folder.requests {
        let Some((start, path)) = start_and_path(&says.url) else {
            continue;
        };
        if start == base {
            if path.starts_with('/') {
                says.url = path.to_owned();
            }
            continue;
        }
        // The rows are only looked at, but for those that are written again.
        if work.adds(of_headers + of_auth * AGAIN) {
            return;
        }
        if says.auth.is_none() {
            says.auth = given.clone().filter(|auth| *auth != Auth::None);
        }
        // Every row of a name goes at once, when one of them can be a secret.
        let mut its_own = but_of(&headers, &says.headers);
        let kept: BTreeSet<String> = its_own
            .iter()
            .filter(|row| row.enabled && may_be_a_secret(row))
            .map(|row| row.name.to_lowercase())
            .collect();
        its_own.retain(|row| kept.contains(&row.name.to_lowercase()));
        if work.adds(letters(&its_own) * AGAIN) {
            return;
        }
        says.headers.extend(its_own);
    }
    for inside in &mut folder.folders {
        write_after(inside, base, given.as_ref(), &headers, work);
    }
}

/// The rows of `above` that `own` does not say again.
fn but_of(above: &[Row], own: &[Row]) -> Vec<Row> {
    let is_again = |row: &&Row| {
        own.iter()
            .any(|one| one.name.eq_ignore_ascii_case(&row.name))
    };
    let rows = above.iter().filter(|row| !is_again(row));
    rows.cloned().collect()
}

/// Whether what a folder says there goes only to its own server: the secrets that were written in
/// it are variables already.
fn may_be_a_secret(row: &Row) -> bool {
    is_secret_name(&row.name)
        || !variable_names(row.value.as_deref().unwrap_or_default()).is_empty()
}
