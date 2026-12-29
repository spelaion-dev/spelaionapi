//! Reading a request or a `_folder.toml`: what the file says, checked, or why it cannot be used
//! and in which line. No problem repeats a value: a secret may be written where none goes.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::Path;

use serde::Deserialize;
use spelaion_files::FileOf;
use toml_edit::{Document, Item, TableLike};
use url::form_urlencoded;

use super::guard::{body_file_stays_inside, is_by_variable};
use super::model::{
    ApiKeyPlace, Auth, Body, Capture, CaptureFrom, Content, FolderDefaults, Oauth2, Options, Part,
    REQUEST_SCHEMA_VERSION, Request, Row,
};
use super::path::{PathPiece, path_pieces};
use super::redirect_url::RedirectUrl;
use super::template::{Piece, is_variable_name, pieces};
use crate::captures::ToTake;
use crate::problem::{FileProblem, ProblemReason, check_version};

/// Names SpelaionSSH's `check` refuses anywhere in `.spelaion/`, in any case (ADR-002).
const RESERVED_FILES: [&str; 2] = ["agents.toml", "tools.toml"];

/// What a file says that it cannot, beyond the kind of each field.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RequestProblem {
    #[error("a method is a word such as GET, never a variable")]
    NotMethod,
    #[error("that is not a header's name")]
    NotHeaderName,
    #[error("the name is empty")]
    EmptyName,
    #[error("a name cannot have a variable")]
    VariableInName,
    #[error("it has no value: write `value = \"\"` for an empty one, or turn the row off")]
    NoValue,
    #[error("it has `{first}` and `{second}`: only one of them can be")]
    Both {
        first: &'static str,
        second: &'static str,
    },
    #[error("it has neither `{first}` nor `{second}`")]
    Neither {
        first: &'static str,
        second: &'static str,
    },
    #[error("a whole address starts with http://, https:// or a variable")]
    NotAddress,
    #[error("it has a `?` or a `#`: the query goes in `query`")]
    QueryInUrl,
    #[error("it has a user or a password: they go in `[auth]`")]
    CredentialsInUrl,
    #[error("a `{{` or a `}}` is not part of a `{{name}}` in the path, nor of a variable")]
    Braces,
    #[error("`{{{name}}}` has no value in `[path]`")]
    NoPathValue { name: String },
    #[error("`{name}` is not in `url` as `{{{name}}}`")]
    UnusedPathValue { name: String },
    #[error("it has no variable: a secret is written only in an environment")]
    LiteralSecret,
    #[error("it says nothing: it is the name that the server knows the client by")]
    NoClient,
    #[error("it has a `#`: what is after it is never sent")]
    AfterHash,
    #[error("its query has `{name}`, which is written when the browser is opened")]
    OwnParameter { name: String },
    #[error(
        "the browser comes back to this computer: http://127.0.0.1, with a port or not, and a path of letters and digits"
    )]
    NotRedirect,
    #[error("it is at least 1 second")]
    NoTime,
    #[error("the name of a variable has only letters, digits, `_`, `-` and `.`")]
    NotVariableName,
    #[error("what is taken of an answer is said without variables")]
    VariableInCapture,
    #[error(
        "that path cannot be followed: `json` takes a JSONPath such as `$.id`, and `xml` an XPath such as `/order/@id`"
    )]
    NotPath,
    #[error("the path has a function that does not exist")]
    NoSuchFunction,
    #[error("that is not the name of a cookie")]
    NotCookieName,
    #[error(
        "that is not a regular expression that can be used here: it may be too large, and it cannot look around nor go back to a group"
    )]
    NotPattern,
    #[error("the file is not inside the collection, or its path is not written with `/`")]
    FileOutside,
    #[error("a file here cannot be named agents.toml or tools.toml: SpelaionSSH reads them")]
    ReservedFile,
    #[error("it is not in a collection: a request goes in a folder of `apis`")]
    NotInCollection,
    #[error("it is a link: what is there is not read")]
    LinkedFolder,
    #[error("the name of the file is not text")]
    NameNotText,
}

/// A value a request or a folder cannot have: its place in the file, and why.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}{problem}", place(.field))]
pub struct InvalidRequest {
    /// `body.file`, or `headers[2].name` for the second row. Empty when it is the file itself.
    pub field: String,
    pub problem: RequestProblem,
}

fn place(field: &str) -> String {
    match field {
        "" => String::new(),
        field => format!("`{field}`: "),
    }
}

/// Where in a file: keys and rows, from the top.
#[derive(Debug, Clone, Default)]
struct Place(Vec<Step>);

#[derive(Debug, Clone)]
enum Step {
    Key(String),
    /// From 0.
    Row(usize),
}

impl Place {
    fn of(key: &str) -> Self {
        Self::default().key(key)
    }

    fn key(&self, key: &str) -> Self {
        self.with(Step::Key(key.to_owned()))
    }

    fn row(&self, row: usize) -> Self {
        self.with(Step::Row(row))
    }

    fn with(&self, step: Step) -> Self {
        let mut steps = self.0.clone();
        steps.push(step);
        Self(steps)
    }

    /// Where it is in `text`, or what it would be in when it is not there.
    fn find(&self, text: &str) -> Option<Range<usize>> {
        let document = Document::parse(text).ok()?;
        find_in(document.as_item(), &self.0)
    }
}

fn find_in(item: &Item, steps: &[Step]) -> Option<Range<usize>> {
    let inner = match steps {
        [] => None,
        [Step::Key(key), rest @ ..] => item
            .get(key.as_str())
            .and_then(|inner| find_in(inner, rest)),
        [Step::Row(row), rest @ ..] => find_in_row(item, *row, rest),
    };
    inner.or_else(|| item.span())
}

/// In a row of `headers = [{ … }]` or of `[[headers]]`.
fn find_in_row(rows: &Item, row: usize, steps: &[Step]) -> Option<Range<usize>> {
    let (table, span): (&dyn TableLike, _) = match rows {
        Item::Value(value) => {
            let value = value.as_array()?.get(row)?;
            (value.as_inline_table()?, value.span())
        }
        Item::ArrayOfTables(tables) => {
            let table = tables.get(row)?;
            (table, table.span())
        }
        Item::None | Item::Table(_) => return None,
    };
    let field = match steps {
        [Step::Key(key), rest @ ..] => table.get(key).and_then(|field| find_in(field, rest)),
        [] | [Step::Row(_), ..] => None,
    };
    field.or(span)
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (n, step) in self.0.iter().enumerate() {
            match step {
                Step::Key(key) if n == 0 => write!(f, "{key}")?,
                Step::Key(key) => write!(f, ".{key}")?,
                Step::Row(row) => write!(f, "[{}]", row + 1)?,
            }
        }
        Ok(())
    }
}

/// What is wrong, and where.
struct Wrong {
    at: Place,
    reason: ProblemReason,
}

impl Wrong {
    fn new(at: Place, problem: RequestProblem) -> Self {
        let field = at.to_string();
        Self {
            at,
            reason: ProblemReason::Request(InvalidRequest { field, problem }),
        }
    }

    fn missing(at: &Place, field: &str) -> Self {
        Self {
            at: at.clone(),
            reason: ProblemReason::MissingField {
                field: field.to_owned(),
            },
        }
    }

    fn unknown(at: &Place, field: &str) -> Self {
        Self {
            at: at.key(field),
            reason: ProblemReason::UnknownField {
                field: field.to_owned(),
            },
        }
    }

    fn in_file(self, file: &Path, text: &str) -> FileProblem {
        FileProblem::at(file, text, self.at.find(text), self.reason)
    }
}

type Checked<T> = Result<T, Wrong>;

/// Whose a request is and where, which decides what body files it can name.
#[derive(Debug, Clone, Copy)]
pub(super) struct Whose<'a> {
    pub of: FileOf,
    /// `<collection>/…/<request>`.
    pub id: &'a str,
}

/// Reads a request's text. `file` only names it in the problem.
pub(super) fn parse_request(
    file: &Path,
    text: &str,
    whose: Whose<'_>,
) -> Result<Request, FileProblem> {
    let text = &with_lf(text);
    check_version(file, text, REQUEST_SCHEMA_VERSION)?;
    let raw: RawRequest =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    let request = raw.checked().map_err(|wrong| wrong.in_file(file, text))?;
    check_request(&request, whose).map_err(|wrong| wrong.in_file(file, text))?;
    Ok(request)
}

/// Reads a `_folder.toml`'s text. `file` only names it in the problem.
pub(super) fn parse_defaults(file: &Path, text: &str) -> Result<FolderDefaults, FileProblem> {
    let text = &with_lf(text);
    check_version(file, text, REQUEST_SCHEMA_VERSION)?;
    let raw: RawDefaults =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    let defaults = raw.checked().map_err(|wrong| wrong.in_file(file, text))?;
    check_defaults(&defaults).map_err(|wrong| wrong.in_file(file, text))?;
    Ok(defaults)
}

/// Whether a request that was not read from a file could be one.
pub(super) fn check_new_request(
    file: &Path,
    request: &Request,
    whose: Whose<'_>,
) -> Result<(), FileProblem> {
    check_request(request, whose).map_err(|wrong| FileProblem::new(file, wrong.reason))
}

/// The same for one that is in no folder yet: whether it could be a team's, which can do less
/// than the person's own.
pub(crate) fn could_be_a_teams(request: &Request) -> Result<(), FileProblem> {
    let whose = Whose {
        of: FileOf::Team,
        id: "_/_",
    };
    check_new_request(Path::new(""), request, whose)
}

pub(super) fn check_new_defaults(
    file: &Path,
    defaults: &FolderDefaults,
) -> Result<(), FileProblem> {
    check_defaults(defaults).map_err(|wrong| FileProblem::new(file, wrong.reason))
}

/// What a file is, not what it says: `file` as a whole.
pub(super) fn misplaced(file: &Path, problem: RequestProblem) -> FileProblem {
    let field = String::new();
    FileProblem::new(
        file,
        ProblemReason::Request(InvalidRequest { field, problem }),
    )
}

/// Git may write CRLF on Windows: the same file, whose body is sent with LF (ADR-002).
pub(crate) fn with_lf(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// A request as its file is read: what depends on a `type` is checked after, so that each error
/// has the line of its field.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRequest {
    schema_version: u32,
    name: Option<String>,
    description: Option<String>,
    method: String,
    url: String,
    #[serde(default)]
    query: Vec<Row>,
    #[serde(default)]
    headers: Vec<Row>,
    #[serde(default)]
    path: BTreeMap<String, String>,
    auth: Option<RawAuth>,
    body: Option<RawBody>,
    #[serde(default)]
    capture: BTreeMap<String, RawCapture>,
    #[serde(default)]
    options: Options,
}

impl RawRequest {
    fn checked(self) -> Checked<Request> {
        let captures = self.capture.into_iter();
        let capture = captures.map(|(name, raw)| {
            let capture = raw.checked(&Place::of("capture").key(&name))?;
            Ok((name, capture))
        });
        Ok(Request {
            schema_version: self.schema_version,
            name: self.name,
            description: self.description,
            method: self.method,
            url: self.url,
            query: self.query,
            headers: self.headers,
            path: self.path,
            auth: self.auth.map(RawAuth::checked).transpose()?,
            body: self.body.map(RawBody::checked).transpose()?,
            capture: capture.collect::<Checked<_>>()?,
            options: self.options,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDefaults {
    schema_version: u32,
    name: Option<String>,
    description: Option<String>,
    base_url: Option<String>,
    #[serde(default)]
    headers: Vec<Row>,
    auth: Option<RawAuth>,
    #[serde(default)]
    options: Options,
}

impl RawDefaults {
    fn checked(self) -> Checked<FolderDefaults> {
        Ok(FolderDefaults {
            schema_version: self.schema_version,
            name: self.name,
            description: self.description,
            base_url: self.base_url,
            headers: self.headers,
            auth: self.auth.map(RawAuth::checked).transpose()?,
            options: self.options,
        })
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AuthKind {
    None,
    Basic,
    Bearer,
    ApiKey,
    Oauth2,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum GrantKind {
    ClientCredentials,
    AuthorizationCode,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAuth {
    r#type: AuthKind,
    username: Option<String>,
    password: Option<String>,
    token: Option<String>,
    name: Option<String>,
    value: Option<String>,
    r#in: Option<ApiKeyPlace>,
    grant: Option<GrantKind>,
    authorization_url: Option<String>,
    token_url: Option<String>,
    client_id: Option<String>,
    client_secret: Option<String>,
    scope: Option<String>,
    redirect_url: Option<String>,
}

impl RawAuth {
    fn checked(self) -> Checked<Auth> {
        let at = Place::of("auth");
        let mut fields = Fields::new(&at);
        fields.has("username", self.username.is_some());
        fields.has("password", self.password.is_some());
        fields.has("token", self.token.is_some());
        fields.has("name", self.name.is_some());
        fields.has("value", self.value.is_some());
        fields.has("in", self.r#in.is_some());
        fields.has("grant", self.grant.is_some());
        fields.has("authorization_url", self.authorization_url.is_some());
        fields.has("token_url", self.token_url.is_some());
        fields.has("client_id", self.client_id.is_some());
        fields.has("client_secret", self.client_secret.is_some());
        fields.has("scope", self.scope.is_some());
        fields.has("redirect_url", self.redirect_url.is_some());
        Ok(match self.r#type {
            AuthKind::None => {
                fields.only(&[])?;
                Auth::None
            }
            AuthKind::Basic => {
                fields.only(&["username", "password"])?;
                Auth::Basic {
                    username: need(&at, "username", self.username)?,
                    password: need(&at, "password", self.password)?,
                }
            }
            AuthKind::Bearer => {
                fields.only(&["token"])?;
                Auth::Bearer {
                    token: need(&at, "token", self.token)?,
                }
            }
            AuthKind::ApiKey => {
                fields.only(&["name", "value", "in"])?;
                Auth::ApiKey {
                    name: need(&at, "name", self.name)?,
                    value: need(&at, "value", self.value)?,
                    place: need(&at, "in", self.r#in)?,
                }
            }
            AuthKind::Oauth2 => Auth::Oauth2(match need(&at, "grant", self.grant)? {
                GrantKind::ClientCredentials => {
                    fields.only(&["grant", "token_url", "client_id", "client_secret", "scope"])?;
                    Oauth2::ClientCredentials {
                        token_url: need(&at, "token_url", self.token_url)?,
                        client_id: need(&at, "client_id", self.client_id)?,
                        client_secret: need(&at, "client_secret", self.client_secret)?,
                        scope: self.scope,
                    }
                }
                GrantKind::AuthorizationCode => {
                    fields.only(&[
                        "grant",
                        "authorization_url",
                        "token_url",
                        "client_id",
                        "client_secret",
                        "scope",
                        "redirect_url",
                    ])?;
                    Oauth2::AuthorizationCode {
                        authorization_url: need(&at, "authorization_url", self.authorization_url)?,
                        token_url: need(&at, "token_url", self.token_url)?,
                        client_id: need(&at, "client_id", self.client_id)?,
                        client_secret: self.client_secret,
                        scope: self.scope,
                        redirect_url: self.redirect_url,
                    }
                }
            }),
        })
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum BodyKind {
    Json,
    Xml,
    Text,
    Form,
    Multipart,
    File,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBody {
    r#type: BodyKind,
    text: Option<String>,
    file: Option<String>,
    variables: Option<bool>,
    fields: Option<Vec<Row>>,
    parts: Option<Vec<Part>>,
}

impl RawBody {
    fn checked(self) -> Checked<Body> {
        let at = Place::of("body");
        let mut fields = Fields::new(&at);
        fields.has("text", self.text.is_some());
        fields.has("file", self.file.is_some());
        fields.has("variables", self.variables.is_some());
        fields.has("fields", self.fields.is_some());
        fields.has("parts", self.parts.is_some());
        let content: fn(Content) -> Body = match self.r#type {
            BodyKind::Json => Body::Json,
            BodyKind::Xml => Body::Xml,
            BodyKind::Text => Body::Text,
            BodyKind::Form => {
                fields.only(&["fields"])?;
                return Ok(Body::Form {
                    fields: need(&at, "fields", self.fields)?,
                });
            }
            BodyKind::Multipart => {
                fields.only(&["parts"])?;
                return Ok(Body::Multipart {
                    parts: need(&at, "parts", self.parts)?,
                });
            }
            BodyKind::File => {
                fields.only(&["file"])?;
                return Ok(Body::File {
                    file: need(&at, "file", self.file)?,
                });
            }
        };
        fields.only(&["text", "file", "variables"])?;
        let (first, second) = ("text", "file");
        Ok(content(match (self.text, self.file) {
            // Also what is written as `\r\n` in a string: a body is sent with LF.
            (Some(text), None) => Content::Text {
                text: with_lf(&text),
                variables: self.variables.unwrap_or(true),
            },
            // A body file has no variables to turn off.
            (None, Some(_)) if self.variables.is_some() => {
                return Err(Wrong::unknown(&at, "variables"));
            }
            (None, Some(file)) => Content::File { file },
            (Some(_), Some(_)) => {
                let problem = RequestProblem::Both { first, second };
                return Err(Wrong::new(at.key(second), problem));
            }
            (None, None) => {
                return Err(Wrong::new(at, RequestProblem::Neither { first, second }));
            }
        }))
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CaptureKind {
    Json,
    Xml,
    Header,
    Cookie,
    Body,
    Status,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCapture {
    on: CaptureKind,
    at: Option<String>,
    matches: Option<String>,
    #[serde(default)]
    secret: bool,
    description: Option<String>,
}

impl RawCapture {
    fn checked(self, place: &Place) -> Checked<Capture> {
        let mut fields = Fields::new(place);
        fields.has("at", self.at.is_some());
        let at = || need(place, "at", self.at.clone());
        let from = match self.on {
            CaptureKind::Json => CaptureFrom::Json { at: at()? },
            CaptureKind::Xml => CaptureFrom::Xml { at: at()? },
            CaptureKind::Header => CaptureFrom::Header { at: at()? },
            CaptureKind::Cookie => CaptureFrom::Cookie { at: at()? },
            CaptureKind::Body => {
                fields.only(&[])?;
                CaptureFrom::Body
            }
            CaptureKind::Status => {
                fields.only(&[])?;
                CaptureFrom::Status
            }
        };
        Ok(Capture {
            from,
            matches: self.matches,
            secret: self.secret,
            description: self.description,
        })
    }
}

/// The fields a table with a `type` has, to refuse the ones of another type.
struct Fields<'a> {
    at: &'a Place,
    present: Vec<&'static str>,
}

impl<'a> Fields<'a> {
    fn new(at: &'a Place) -> Self {
        Self {
            at,
            present: Vec::new(),
        }
    }

    fn has(&mut self, field: &'static str, present: bool) {
        if present {
            self.present.push(field);
        }
    }

    fn only(&self, allowed: &[&str]) -> Checked<()> {
        match self.present.iter().find(|field| !allowed.contains(field)) {
            Some(field) => Err(Wrong::unknown(self.at, field)),
            None => Ok(()),
        }
    }
}

fn need<T>(at: &Place, field: &str, value: Option<T>) -> Checked<T> {
    value.ok_or_else(|| Wrong::missing(at, field))
}

fn check_request(request: &Request, whose: Whose<'_>) -> Checked<()> {
    if !is_token(&request.method) {
        return Err(Wrong::new(Place::of("method"), RequestProblem::NotMethod));
    }
    check_url(request)?;
    let query = Place::of("query");
    for (n, row) in request.query.iter().enumerate() {
        check_name(&query.row(n), &row.name)?;
    }
    check_headers(&request.headers)?;
    if let Some(auth) = &request.auth {
        check_auth(auth)?;
    }
    if let Some(body) = &request.body {
        check_body(body, whose)?;
    }
    for (name, capture) in &request.capture {
        let at = Place::of("capture").key(name);
        if !is_variable_name(name) {
            return Err(Wrong::new(at, RequestProblem::NotVariableName));
        }
        let ready = ToTake::read(capture);
        ready.map_err(|(field, problem)| Wrong::new(at.key(field), problem))?;
    }
    check_options(&request.options)
}

fn check_defaults(defaults: &FolderDefaults) -> Checked<()> {
    if let Some(base) = &defaults.base_url {
        let at = Place::of("base_url");
        check_whole_address(&at, base)?;
        // `{name}` is of a request's own `url`.
        if !path_names(&at, base)?.is_empty() {
            return Err(Wrong::new(at, RequestProblem::Braces));
        }
    }
    check_headers(&defaults.headers)?;
    if let Some(auth) = &defaults.auth {
        check_auth(auth)?;
    }
    check_options(&defaults.options)
}

fn check_url(request: &Request) -> Checked<()> {
    let at = Place::of("url");
    let url = &request.url;
    if url.starts_with('/') {
        check_no_query(&at, url)?;
    } else {
        check_whole_address(&at, url)?;
    }
    let used = path_names(&at, url)?;
    if let Some(name) = used.iter().find(|name| !request.path.contains_key(**name)) {
        let name = (*name).to_owned();
        return Err(Wrong::new(at, RequestProblem::NoPathValue { name }));
    }
    match request
        .path
        .keys()
        .find(|name| !used.contains(name.as_str()))
    {
        Some(name) => Err(Wrong::new(
            Place::of("path").key(name),
            RequestProblem::UnusedPathValue { name: name.clone() },
        )),
        None => Ok(()),
    }
}

fn check_no_query(at: &Place, url: &str) -> Checked<()> {
    if url.contains(['?', '#']) {
        return Err(Wrong::new(at.clone(), RequestProblem::QueryInUrl));
    }
    Ok(())
}

/// The scheme and the authority of a whole address, and what comes after them. `None` for the
/// first when a variable starts it.
pub(crate) fn split_address(url: &str) -> Option<(&str, &str)> {
    let lower = url.to_ascii_lowercase();
    let scheme = ["http://", "https://"]
        .into_iter()
        .find(|scheme| lower.starts_with(scheme))
        .map_or(0, str::len);
    if scheme == 0 && !matches!(pieces(url).first(), Some(Piece::Variable(_))) {
        return None;
    }
    let path = url[scheme..].find('/').map_or(url.len(), |at| scheme + at);
    // `{{base}}://host/x`: the slashes are the scheme's.
    let path = match url[path..].strip_prefix("//") {
        Some(rest) if url[..path].ends_with(':') => {
            let host = url.len() - rest.len();
            rest.find('/').map_or(url.len(), |at| host + at)
        }
        _ => path,
    };
    Some((&url[scheme..path], &url[path..]))
}

fn check_whole_address(at: &Place, url: &str) -> Checked<()> {
    check_server(at, url)?;
    check_no_query(at, url)
}

/// An address of a server of OAuth 2.0: whole, and it may have a query (RFC 6749, 3.1 and 3.2).
fn check_oauth_address(at: &Place, url: &str) -> Checked<()> {
    check_server(at, url)?;
    if url.contains('#') {
        return Err(Wrong::new(at.clone(), RequestProblem::AfterHash));
    }
    Ok(())
}

/// Whether `url` starts with who it is of, and says no user.
fn check_server(at: &Place, url: &str) -> Checked<()> {
    let wrong = |problem| Err(Wrong::new(at.clone(), problem));
    let Some((authority, _)) = split_address(url) else {
        return wrong(RequestProblem::NotAddress);
    };
    if authority.is_empty() {
        return wrong(RequestProblem::NotAddress);
    }
    if authority.contains('@') {
        return wrong(RequestProblem::CredentialsInUrl);
    }
    Ok(())
}

/// Every `{name}` of a url's path. Any other brace that is not a variable's is an error.
fn path_names<'a>(at: &Place, url: &'a str) -> Checked<BTreeSet<&'a str>> {
    let braces = || Wrong::new(at.clone(), RequestProblem::Braces);
    let (authority, path) = if url.starts_with('/') {
        ("", url)
    } else {
        split_address(url).unwrap_or(("", url))
    };
    let texts = |value: &'a str| -> Checked<Vec<&'a str>> {
        let mut texts = Vec::new();
        for piece in pieces(value) {
            match piece {
                Piece::Text(text) => texts.push(text),
                Piece::Variable(_) => {}
                Piece::Mistyped => return Err(braces()),
            }
        }
        Ok(texts)
    };
    if texts(authority)?
        .iter()
        .any(|text| text.contains(['{', '}']))
    {
        return Err(braces());
    }
    let mut names = BTreeSet::new();
    for text in texts(path)? {
        for piece in path_pieces(text).ok_or_else(braces)? {
            match piece {
                PathPiece::Text(_) => {}
                PathPiece::Name(name) => {
                    names.insert(name);
                }
            }
        }
    }
    Ok(names)
}

fn check_name(row: &Place, name: &str) -> Checked<()> {
    let problem = if name.is_empty() {
        RequestProblem::EmptyName
    } else if name.contains("{{") {
        RequestProblem::VariableInName
    } else {
        return Ok(());
    };
    Err(Wrong::new(row.key("name"), problem))
}

fn check_headers(headers: &[Row]) -> Checked<()> {
    let at = Place::of("headers");
    for (n, row) in headers.iter().enumerate() {
        if !is_token(&row.name) {
            let name = at.row(n).key("name");
            return Err(Wrong::new(name, RequestProblem::NotHeaderName));
        }
        check_value(&at.row(n), row)?;
    }
    Ok(())
}

/// A row that is sent says what: only in a query does a name with no value mean something.
fn check_value(at: &Place, row: &Row) -> Checked<()> {
    if row.enabled && row.value.is_none() {
        return Err(Wrong::new(at.clone(), RequestProblem::NoValue));
    }
    Ok(())
}

fn check_auth(auth: &Auth) -> Checked<()> {
    let at = Place::of("auth");
    let secret = |field: &str, value: &str| {
        if is_by_variable(value) {
            Ok(())
        } else {
            Err(Wrong::new(at.key(field), RequestProblem::LiteralSecret))
        }
    };
    match auth {
        Auth::None => Ok(()),
        Auth::Basic { password, .. } => secret("password", password),
        Auth::Bearer { token } => secret("token", token),
        Auth::ApiKey { name, value, place } => {
            match place {
                ApiKeyPlace::Header if !is_token(name) => {
                    return Err(Wrong::new(at.key("name"), RequestProblem::NotHeaderName));
                }
                ApiKeyPlace::Header => {}
                ApiKeyPlace::Query => check_name(&at, name)?,
            }
            secret("value", value)
        }
        Auth::Oauth2(oauth) => {
            if let Oauth2::AuthorizationCode {
                authorization_url,
                redirect_url,
                ..
            } = oauth
            {
                let own = at.key("authorization_url");
                check_oauth_address(&own, authorization_url)?;
                if let Some(name) = own_parameter(authorization_url) {
                    return Err(Wrong::new(own, RequestProblem::OwnParameter { name }));
                }
                if let Some(url) = redirect_url
                    && RedirectUrl::read(url).is_none()
                {
                    return Err(Wrong::new(
                        at.key("redirect_url"),
                        RequestProblem::NotRedirect,
                    ));
                }
            }
            check_oauth_address(&at.key("token_url"), oauth.token_url())?;
            if oauth.client_id().trim().is_empty() {
                return Err(Wrong::new(at.key("client_id"), RequestProblem::NoClient));
            }
            oauth
                .client_secret()
                .map_or(Ok(()), |value| secret("client_secret", value))
        }
    }
}

/// The first parameter of `url`, which the browser opens, that only a send can say: with two of
/// one, which of them counts is up to whoever reads them.
pub(crate) fn own_parameter(url: &str) -> Option<String> {
    const OWN: [&str; 8] = [
        "response_type",
        "response_mode",
        "client_id",
        "redirect_uri",
        "scope",
        "state",
        "code_challenge",
        "code_challenge_method",
    ];
    let (_, query) = url.split_once('?')?;
    let mut names = form_urlencoded::parse(query.as_bytes()).map(|(name, _)| name.into_owned());
    names.find(|name| OWN.contains(&name.as_str()))
}

fn check_body(body: &Body, whose: Whose<'_>) -> Checked<()> {
    let at = Place::of("body");
    match body {
        Body::Json(Content::Text { .. })
        | Body::Xml(Content::Text { .. })
        | Body::Text(Content::Text { .. }) => Ok(()),
        Body::Json(Content::File { file })
        | Body::Xml(Content::File { file })
        | Body::Text(Content::File { file })
        | Body::File { file } => check_file(at.key("file"), file, whose),
        Body::Form { fields } => {
            for (n, row) in fields.iter().enumerate() {
                let at = at.key("fields").row(n);
                check_name(&at, &row.name)?;
                check_value(&at, row)?;
            }
            Ok(())
        }
        Body::Multipart { parts } => {
            let (first, second) = ("value", "file");
            for (n, part) in parts.iter().enumerate() {
                let at = at.key("parts").row(n);
                check_name(&at, &part.name)?;
                match (&part.value, &part.file) {
                    (Some(_), Some(_)) => {
                        let problem = RequestProblem::Both { first, second };
                        return Err(Wrong::new(at.key(second), problem));
                    }
                    (None, None) if part.enabled => {
                        return Err(Wrong::new(at, RequestProblem::Neither { first, second }));
                    }
                    (None, Some(file)) => check_file(at.key(second), file, whose)?,
                    (Some(_) | None, None) => {}
                }
            }
            Ok(())
        }
    }
}

fn check_file(at: Place, file: &str, whose: Whose<'_>) -> Checked<()> {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let problem = if name.is_empty() {
        RequestProblem::EmptyName
    } else if is_reserved(name) {
        RequestProblem::ReservedFile
    } else if whose.of == FileOf::Team && !body_file_stays_inside(whose.id, file) {
        RequestProblem::FileOutside
    } else {
        return Ok(());
    };
    Err(Wrong::new(at, problem))
}

fn check_options(options: &Options) -> Checked<()> {
    let at = Place::of("options");
    for (field, time) in [
        ("connect_timeout", options.connect_timeout),
        ("timeout", options.timeout),
    ] {
        if time == Some(0) {
            return Err(Wrong::new(at.key(field), RequestProblem::NoTime));
        }
    }
    Ok(())
}

pub(crate) fn is_reserved(file_name: &str) -> bool {
    RESERVED_FILES
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(file_name))
}

/// A `token` of RFC 9110: what a method and the name of a header or of a cookie are.
pub(crate) fn is_token(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c))
}
