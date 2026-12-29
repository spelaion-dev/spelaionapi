//! A collection as an OpenAPI 3.0: what can be asked of its servers. It has no secret and no
//! environment: who sends a request is said by its kind, and a value goes as an example.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::value::RawValue;

use super::whole::{Each, Whole, each, whole};
use super::{Clean, NewFile, What};
use crate::collections::{
    ApiKeyPlace, Auth, Body, Content, Defaults, Folder, Part, Row, as_file_name, replaced,
    variable_names,
};

#[derive(Serialize)]
struct Document {
    openapi: &'static str,
    info: Info,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    servers: Vec<Server>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<Tag>,
    paths: BTreeMap<String, BTreeMap<String, Operation>>,
    #[serde(skip_serializing_if = "Components::is_empty")]
    components: Components,
}

#[derive(Serialize)]
struct Info {
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    version: &'static str,
}

#[derive(Serialize, Clone, PartialEq)]
struct Server {
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
}

#[derive(Serialize)]
struct Tag {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
}

#[derive(Serialize)]
struct Components {
    #[serde(rename = "securitySchemes")]
    schemes: BTreeMap<String, Scheme>,
}

impl Components {
    fn is_empty(&self) -> bool {
        self.schemes.is_empty()
    }
}

#[derive(Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Scheme {
    Http {
        scheme: &'static str,
    },
    ApiKey {
        name: String,
        #[serde(rename = "in")]
        place: &'static str,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Operation {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    operation_id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    parameters: Vec<Parameter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_body: Option<RequestBody>,
    responses: BTreeMap<&'static str, Response>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    security: Vec<BTreeMap<String, Vec<String>>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    servers: Vec<Server>,
}

#[derive(Serialize)]
struct Response {
    description: &'static str,
}

#[derive(Serialize)]
struct Parameter {
    name: String,
    #[serde(rename = "in")]
    place: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "is_no")]
    required: bool,
    #[serde(rename = "allowEmptyValue", skip_serializing_if = "is_no")]
    can_be_empty: bool,
    schema: Schema,
    #[serde(skip_serializing_if = "Option::is_none")]
    example: Option<Example>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's signature.
fn is_no(value: &bool) -> bool {
    !*value
}

#[derive(Serialize)]
struct RequestBody {
    content: BTreeMap<String, Media>,
}

#[derive(Serialize)]
struct Media {
    schema: Schema,
    #[serde(skip_serializing_if = "Option::is_none")]
    example: Option<Example>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    encoding: BTreeMap<String, Encoding>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Encoding {
    content_type: String,
}

/// What a value is; with nothing, any.
#[derive(Serialize, Default)]
struct Schema {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    items: Option<Box<Schema>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    properties: BTreeMap<String, Schema>,
    #[serde(skip_serializing_if = "Option::is_none")]
    example: Option<Example>,
}

impl Schema {
    fn of(kind: &'static str) -> Self {
        Self {
            kind: Some(kind),
            ..Self::default()
        }
    }

    fn binary() -> Self {
        Self {
            format: Some("binary"),
            ..Self::of("string")
        }
    }

    /// Several of `one`.
    fn list(one: Self) -> Self {
        Self {
            items: Some(Box::new(one)),
            ..Self::of("array")
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
enum Example {
    Text(String),
    Texts(Vec<String>),
    /// As it was written: its order and its numbers are the same.
    Json(Box<RawValue>),
}

/// The methods that a path can have here.
const METHODS: [&str; 8] = [
    "get", "put", "post", "delete", "options", "head", "patch", "trace",
];

/// The ones with which a body says nothing.
const NO_BODY: [&str; 3] = ["get", "head", "trace"];

pub(super) fn write(clean: &mut Clean) -> Vec<NewFile> {
    let folder = clean.folder().clone();
    super::whole::leave_out_options(clean, true);
    for given in clean.environments.clone() {
        clean.leave_out_settings(&given);
    }
    let mut found = Vec::new();
    for one in each(&folder) {
        if let Some(whole) = whole(clean, &one) {
            found.push((one, whole));
        }
    }
    let mut times: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, whole) in &found {
        *times.entry(&whole.base).or_default() += 1;
    }
    let most = times
        .iter()
        .max_by_key(|(base, times)| (**times, std::cmp::Reverse(**base)));
    let most = most.map(|(base, _)| (*base).to_owned()).unwrap_or_default();
    let own = [folder.name().to_owned()];
    let mut writer = Writer {
        servers: servers(clean, &own, &most),
        base: most,
        paths: Paths::default(),
        schemes: BTreeMap::new(),
        used: BTreeSet::new(),
    };
    for (one, whole) in &found {
        writer.add(clean, one, whole);
    }
    let mut tags = Vec::new();
    add_tags(&folder, &mut Vec::new(), &writer.used, &mut tags);
    let description = match &folder.defaults {
        Defaults::Loaded { says, .. } => says.description.clone(),
        Defaults::None | Defaults::Broken(_) => None,
    };
    let document = Document {
        openapi: "3.0.3",
        info: Info {
            title: folder.name().to_owned(),
            description,
            version: "1.0.0",
        },
        servers: writer.servers,
        tags,
        paths: writer.paths.own,
        components: Components {
            schemes: writer.schemes,
        },
    };
    let name = format!("{}.openapi.json", as_file_name(folder.name()));
    vec![NewFile::json(name, &document)]
}

/// What `base` is in each environment. With none that says it, it is told.
fn servers(clean: &mut Clean, place: &[String], base: &str) -> Vec<Server> {
    let mut servers: Vec<Server> = Vec::new();
    if base.is_empty() {
        return servers;
    }
    let as_server = |url: &str| url.trim_end_matches('/').to_owned();
    let names = variable_names(base);
    if names.is_empty() {
        servers.push(Server {
            url: as_server(base),
            description: None,
        });
        return servers;
    }
    for given in &clean.environments {
        let url = replaced(base, |name| Clean::worth(&given.says, name));
        // A `{` would be the start of one of its own variables.
        if let Ok(url) = url
            && !url.trim().is_empty()
            && !url.contains(['{', '}'])
        {
            let url = as_server(url.trim());
            if !servers.iter().any(|one| one.url == url) {
                servers.push(Server {
                    url,
                    description: Some(given.name().to_owned()),
                });
            }
        }
    }
    if servers.is_empty() {
        clean.leave_out(place, What::NoServer(names.join(", ")));
    }
    servers
}

/// The name of the folder of a request: what is between the collection and it.
fn tag_of(place: &[String]) -> Option<String> {
    let inside = place.get(1..place.len().saturating_sub(1))?;
    (!inside.is_empty()).then(|| inside.join(" / "))
}

fn add_tags(
    folder: &Folder,
    place: &mut Vec<String>,
    used: &BTreeSet<String>,
    tags: &mut Vec<Tag>,
) {
    for inside in &folder.folders {
        place.push(inside.name().to_owned());
        let name = place.join(" / ");
        if used.contains(&name) && !tags.iter().any(|tag| tag.name == name) {
            let description = match &inside.defaults {
                Defaults::Loaded { says, .. } => says.description.clone(),
                Defaults::None | Defaults::Broken(_) => None,
            };
            tags.push(Tag { name, description });
        }
        add_tags(inside, place, used, tags);
        place.pop();
    }
}

/// The paths so far. Two that differ only in the names of what is in them are one.
#[derive(Default)]
struct Paths {
    own: BTreeMap<String, BTreeMap<String, Operation>>,
    /// By the path with no names: how it is written, and its names in order.
    by_shape: BTreeMap<String, (String, Vec<String>)>,
}

struct Writer {
    servers: Vec<Server>,
    base: String,
    paths: Paths,
    schemes: BTreeMap<String, Scheme>,
    /// The tags of the requests that are there.
    used: BTreeSet<String>,
}

/// A value of a path: its name, and what it is worth.
struct InPath {
    name: String,
    example: Option<String>,
}

/// A path without its variables: each is a value of it, as a `{name}` is.
fn in_path(path: &str, each: &Each) -> (String, Vec<InPath>) {
    let mut found: Vec<InPath> = Vec::new();
    let mut now = String::new();
    let mut left = path;
    while let Some(at) = left.find('{') {
        now.push_str(&left[..at]);
        let is_variable = left[at..].starts_with("{{");
        let start = at + if is_variable { 2 } else { 1 };
        let Some(len) = left[start..].find('}') else {
            break;
        };
        let name = &left[start..start + len];
        left = &left[start + len + if is_variable { 2 } else { 1 }..];
        let mut own = name.to_owned();
        // `{id}` and `{{id}}` are two.
        while is_variable && each.says.path.contains_key(&own) {
            own.push('_');
        }
        now.push_str(&format!("{{{own}}}"));
        if !found.iter().any(|one| one.name == own) {
            let example = each.says.path.get(name).filter(|_| !is_variable);
            found.push(InPath {
                name: own,
                example: example.filter(|value| !value.is_empty()).cloned(),
            });
        }
    }
    now.push_str(left);
    if !now.starts_with('/') {
        now.insert(0, '/');
    }
    (now, found)
}

impl Writer {
    fn add(&mut self, clean: &mut Clean, each: &Each, whole: &Whole) {
        let method = each.says.method.to_ascii_lowercase();
        if !METHODS.contains(&method.as_str()) {
            return clean.leave_out_method(&each.place, &each.says.method);
        }
        let (path, mut in_path) = in_path(&whole.path, each);
        let shape = around_names(&path);
        let there = self.paths.by_shape.entry(shape).or_insert_with(|| {
            let names = in_path.iter().map(|one| one.name.clone()).collect();
            (path, names)
        });
        let path = there.0.clone();
        // The first one that is written says how each is called.
        for (one, name) in in_path.iter_mut().zip(&there.1) {
            one.name.clone_from(name);
        }
        let same = self.paths.own.get(&path);
        if same.is_some_and(|operations| operations.contains_key(&method)) {
            return clean.leave_out(&each.place, What::SameOperation);
        }
        let mut parameters: Vec<Parameter> = in_path
            .into_iter()
            .map(|one| Parameter {
                name: one.name,
                place: "path",
                description: None,
                required: true,
                can_be_empty: false,
                schema: Schema::of("string"),
                example: one.example.map(Example::Text),
            })
            .collect();
        parameters.extend(rows(clean, &each.place, &each.says.query, "query"));
        let (headers, given) = of_a_header(&whole.headers);
        for header in headers.iter().filter(|header| is_left_out(&header.name)) {
            let is_of_the_body =
                each.says.body.is_some() && header.name.eq_ignore_ascii_case("content-type");
            if header.enabled && !is_of_the_body {
                clean.leave_out(&each.place, What::Header(header.name.clone()));
            }
        }
        let headers: Vec<Row> = headers
            .into_iter()
            .filter(|header| !is_left_out(&header.name))
            .collect();
        parameters.extend(rows(clean, &each.place, &headers, "header"));
        let auth = given.unwrap_or_else(|| whole.auth.clone());
        let security = self.security(&auth);
        let request_body = each.says.body.as_ref().and_then(|own| {
            if NO_BODY.contains(&method.as_str()) {
                clean.leave_out(&each.place, What::Body);
                return None;
            }
            let given = whole
                .headers
                .iter()
                .find(|row| row.enabled && row.name.eq_ignore_ascii_case("content-type"));
            let given = given.and_then(|row| row.value.as_deref());
            body(clean, each, own, given)
        });
        let tag = tag_of(&each.place);
        self.used.extend(tag.clone());
        let is_elsewhere = whole.base != self.base;
        let servers = if is_elsewhere {
            servers(clean, &each.place, &whole.base)
        } else {
            Vec::new()
        };
        let id = each.id.split_once('/').map_or(&*each.id, |(_, own)| own);
        let operation = Operation {
            tags: tag.into_iter().collect(),
            summary: each.place.last().cloned().unwrap_or_default(),
            description: each.says.description.clone(),
            operation_id: id.replace('/', "."),
            parameters,
            request_body,
            responses: BTreeMap::from([(
                "default",
                Response {
                    description: "Any response",
                },
            )]),
            security,
            servers,
        };
        self.paths
            .own
            .entry(path)
            .or_default()
            .insert(method, operation);
    }

    fn security(&mut self, auth: &Auth) -> Vec<BTreeMap<String, Vec<String>>> {
        let (name, scheme) = match auth {
            Auth::None => return Vec::new(),
            Auth::Basic { .. } => ("basic".to_owned(), Scheme::Http { scheme: "basic" }),
            Auth::Bearer { .. } => ("bearer".to_owned(), Scheme::Http { scheme: "bearer" }),
            Auth::ApiKey { name, place, .. } => {
                let place = match place {
                    ApiKeyPlace::Header => "header",
                    ApiKeyPlace::Query => "query",
                };
                let scheme = Scheme::ApiKey {
                    name: name.clone(),
                    place,
                };
                (format!("{place}-{}", as_file_name(name)), scheme)
            }
        };
        let mut own = name.clone();
        let mut n = 2;
        while self.schemes.get(&own).is_some_and(|there| *there != scheme) {
            own = format!("{name}-{n}");
            n += 1;
        }
        // Its name has only letters that one can have.
        let is_one = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
        let own = own.replace(|c: char| !is_one(c), "_");
        self.schemes.insert(own.clone(), scheme);
        vec![BTreeMap::from([(own, Vec::new())])]
    }
}

/// `path` with each `{name}` as `{}`.
fn around_names(path: &str) -> String {
    let mut now = String::new();
    let mut is_inside = false;
    for letter in path.chars() {
        is_inside &= letter != '}';
        if !is_inside {
            now.push(letter);
        }
        is_inside |= letter == '{';
    }
    now
}

/// The headers that an OpenAPI says in another place.
fn is_left_out(name: &str) -> bool {
    ["accept", "content-type", "authorization"]
        .iter()
        .any(|own| name.eq_ignore_ascii_case(own))
}

/// The headers without the one that says who sends, and what that one says.
fn of_a_header(headers: &[Row]) -> (Vec<Row>, Option<Auth>) {
    let is_who = |row: &Row| row.enabled && row.name.eq_ignore_ascii_case("authorization");
    let who = headers.iter().find(|row| is_who(row)).map(|row| {
        let value = row.value.clone().unwrap_or_default();
        let scheme = value.split_whitespace().next().unwrap_or_default();
        match scheme.to_ascii_lowercase().as_str() {
            "bearer" => Auth::Bearer { token: value },
            "basic" => Auth::Basic {
                username: String::new(),
                password: value,
            },
            _ => Auth::ApiKey {
                name: row.name.clone(),
                value,
                place: ApiKeyPlace::Header,
            },
        }
    });
    let left = headers.iter().filter(|row| !is_who(row)).cloned();
    (left.collect(), who)
}

/// The rows of a query or of the headers, each name once. What is turned off is told.
fn rows(clean: &mut Clean, place: &[String], rows: &[Row], at: &'static str) -> Vec<Parameter> {
    let mut found: Vec<Parameter> = Vec::new();
    for row in rows {
        if !row.enabled {
            clean.leave_out(place, What::Off(row.name.clone()));
            continue;
        }
        let is_it = |one: &&mut Parameter| match at {
            "header" => one.name.eq_ignore_ascii_case(&row.name),
            _ => one.name == row.name,
        };
        if let Some(there) = found.iter_mut().find(is_it) {
            let mut all = match there.example.take() {
                Some(Example::Text(text)) => vec![text],
                Some(Example::Texts(texts)) => texts,
                Some(Example::Json(_)) | None => Vec::new(),
            };
            all.extend(row.value.clone());
            there.schema = Schema::list(Schema::of("string"));
            there.example = Some(Example::Texts(all));
            continue;
        }
        found.push(Parameter {
            name: row.name.clone(),
            place: at,
            description: row.description.clone(),
            required: false,
            can_be_empty: at == "query" && row.value.is_none(),
            schema: Schema::of("string"),
            example: row.value.clone().map(Example::Text),
        });
    }
    found
}

/// The kind of what is sent, as a header says it, without what goes with it.
fn media_type(given: Option<&str>, own: &str) -> String {
    let given = given.map(|given| given.split(';').next().unwrap_or_default().trim());
    given
        .filter(|given| given.contains('/') && !given.contains("{{"))
        .unwrap_or(own)
        .to_owned()
}

fn body(clean: &mut Clean, each: &Each, own: &Body, given: Option<&str>) -> Option<RequestBody> {
    let place = &each.place;
    let mut encoding = BTreeMap::new();
    let (kind, schema, example) = match own {
        Body::Json(content) => {
            let (schema, text) = written(clean, each, content, Schema::default())?;
            let example = text.map(|text| {
                let json = RawValue::from_string(text.clone());
                json.map_or(Example::Text(text), Example::Json)
            });
            ("application/json", schema, example)
        }
        Body::Xml(content) => {
            let (schema, text) = written(clean, each, content, Schema::of("string"))?;
            ("application/xml", schema, text.map(Example::Text))
        }
        Body::Text(content) => {
            let (schema, text) = written(clean, each, content, Schema::of("string"))?;
            ("text/plain", schema, text.map(Example::Text))
        }
        Body::Form { fields } => {
            let mut schema = Schema::of("object");
            for one in rows(clean, place, fields, "field") {
                let field = Schema {
                    description: one.description,
                    example: one.example,
                    ..one.schema
                };
                schema.properties.insert(one.name, field);
            }
            ("application/x-www-form-urlencoded", schema, None)
        }
        Body::Multipart { parts } => {
            let schema = in_parts(clean, place, parts, &mut encoding);
            ("multipart/form-data", schema, None)
        }
        Body::File { file } => {
            tell_file(clean, place, file);
            ("application/octet-stream", Schema::binary(), None)
        }
    };
    let media = Media {
        schema,
        example,
        encoding,
    };
    Some(RequestBody {
        content: BTreeMap::from([(media_type(given, kind), media)]),
    })
}

fn tell_file(clean: &mut Clean, place: &[String], file: &str) {
    let last = file.rsplit('/').next().unwrap_or(file).to_owned();
    clean.leave_out(place, What::File(last));
}

/// What a body that is a text is, and what it says. `None`: it is empty, and none is sent.
fn written(
    clean: &mut Clean,
    each: &Each,
    content: &Content,
    schema: Schema,
) -> Option<(Schema, Option<String>)> {
    match content {
        Content::Text { text, .. } if text.is_empty() => None,
        Content::Text { text, .. } => Some((schema, Some(text.clone()))),
        Content::File { file } => {
            let text = clean.text_of_file(&each.id, file);
            if text.is_none() {
                tell_file(clean, &each.place, file);
                return Some((Schema::binary(), None));
            }
            Some((schema, text))
        }
    }
}

fn in_parts(
    clean: &mut Clean,
    place: &[String],
    parts: &[Part],
    encoding: &mut BTreeMap<String, Encoding>,
) -> Schema {
    let mut schema = Schema::of("object");
    for part in parts {
        if !part.enabled {
            clean.leave_out(place, What::Off(part.name.clone()));
            continue;
        }
        let mut own = if let Some(file) = &part.file {
            tell_file(clean, place, file);
            Schema::binary()
        } else {
            Schema {
                example: part.value.clone().map(Example::Text),
                ..Schema::of("string")
            }
        };
        if let Some(there) = schema.properties.remove(&part.name) {
            // Several files or values with one name.
            let is_list = there.kind == Some("array");
            own = if is_list { there } else { Schema::list(there) };
        } else {
            own.description.clone_from(&part.description);
        }
        let kind = part.content_type.as_deref().unwrap_or_default();
        if kind.contains('/') && !kind.contains("{{") {
            encoding.insert(
                part.name.clone(),
                Encoding {
                    content_type: kind.to_owned(),
                },
            );
        }
        schema.properties.insert(part.name.clone(), own);
    }
    schema
}
