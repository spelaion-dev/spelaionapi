//! A request as it is typed in a tab, and what it is once its variables are replaced.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::Limits;
use super::auth_secret::{self as auth, check_auth};
use super::content::{self, For, Written};
use super::outgoing::{Outgoing, OutgoingProblem};
use super::signing::{AwsField, JwtProblem};
use crate::collections::{
    Auth, Body, BodyFileProblem, Content, FolderDefaults, Inherited, NotReplaced, Options,
    PathProblem, Request, Row, Together, encoded_in_path, fill_path, replace_in_address, replaced,
    start_of_address, variable_names, with_made_up,
};
use crate::environments::Values;
use crate::made_up::{self, MadeUp};
use crate::trust::FileNow;

/// What a tab has. It may hold a secret that the person typed: `Debug` shows only its method.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub method: String,
    /// As typed, its query with it: what the address says is what is sent. In a folder, it may
    /// start with `/` and go after the folder's `base_url`.
    pub address: String,
    /// The value of each `{name}` in the address's path. One that is not there is not used.
    pub path: BTreeMap<String, String>,
    /// In order. A row that is turned off is not sent, and neither is one with nothing written.
    pub headers: Vec<Row>,
    /// One with nothing written is none. Its files are named from the folder it is in.
    pub body: Option<Body>,
    /// As its file says; `None`, its folder's.
    pub auth: Option<Auth>,
    pub options: Options,
}

impl fmt::Debug for Draft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Draft")
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

/// Why a draft cannot be sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DraftProblem {
    #[error(transparent)]
    Outgoing(#[from] OutgoingProblem),
    #[error(transparent)]
    Path(#[from] PathProblem),
    /// `{{name}}` is never sent as text, and nothing gives it a value.
    #[error("the variable `{name}` has no value")]
    Variable { name: String },
    /// With its `$`. It is never sent as text either.
    #[error(
        "`{{{{{name}}}}}` cannot be made up: there is none that is called so, or its options are wrong"
    )]
    NotMadeUp { name: String },
    #[error(
        "`{{{{{name}}}}}` is not made up in the server of an address, nor in the name of a file"
    )]
    MadeUpHere { name: String },
    #[error("what it makes up is too much for one send")]
    TooMuchMadeUp,
    #[error("a `{{{{` starts no variable")]
    Mistyped,
    #[error("the name `{name}` cannot have a variable")]
    VariableInName { name: String },
    #[error("the address starts with `/`, and no folder has a `base_url`")]
    NoBaseUrl,
    /// The review of a team's folder would not show it as the server (`trust`).
    #[error("the server is in what is written as the path of the address, and not before it")]
    ServerInPath,
    #[error("a header and the authentication both say who sends: only one can")]
    TwoCredentials,
    #[error("a user name has no `:`: it is what separates it from the password")]
    ColonInUser,
    #[error("the header or the parameter of the authentication has no name")]
    NoKeyName,
    /// It would say which server the request is for, and not who sends it.
    #[error("the authentication cannot be in the header `{name}`")]
    KeyInHeader { name: String },
    #[error("the `{field}` that AWS is told is empty, or has what it cannot have")]
    NotForAws { field: AwsField },
    #[error("the token is not signed: {problem}")]
    NotJwt { problem: JwtProblem },
    #[error("the file {file} is not sent: {problem}")]
    BodyFile {
        /// As the request names it.
        file: String,
        problem: BodyFileProblem,
    },
    #[error(
        "with a body in parts, `Content-Type` is written with them: it says what separates them"
    )]
    TypeOfParts,
    /// It is not sent there: an inherited secret stays with its folder's `base_url` (ADR-002).
    #[error("`{name}` is given by {} for its own `base_url`, and the address or its `Host` is of another server", file.display())]
    CredentialElsewhere { name: String, file: PathBuf },
    /// Nothing of a team is sent before the person reviewed it (`trust`).
    #[error("the team's folder is not trusted, or changed after it was")]
    NotTrusted,
    /// The same, of a file of its body.
    #[error("a file of the body is not as it was trusted")]
    FileNotTrusted(Box<FileNow>),
}

/// What the values of `auth` say, in the order they are looked at, but for the key of a token.
fn texts_of(auth: &Auth) -> Vec<&String> {
    match auth {
        Auth::None => Vec::new(),
        Auth::Basic { username, password } => vec![username, password],
        Auth::Bearer { token } => vec![token],
        Auth::ApiKey { name, value, .. } => vec![name, value],
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        } => [access_key, secret_key]
            .into_iter()
            .chain(session_token)
            .chain([region, service])
            .collect(),
        Auth::Jwt {
            algorithm: _,
            key: _,
            claims,
            header,
            expires_in: _,
            place: _,
            name,
            prefix,
        } => [claims]
            .into_iter()
            .chain(header)
            .chain(name)
            .chain(prefix)
            .collect(),
    }
}

/// The key of a token, if it is what says who sends it: it signs, and is never sent.
fn key_of(auth: &Auth) -> Option<&String> {
    match auth {
        Auth::Jwt { key, .. } => Some(key),
        Auth::None
        | Auth::Basic { .. }
        | Auth::Bearer { .. }
        | Auth::ApiKey { .. }
        | Auth::Aws { .. } => None,
    }
}

fn names_in(text: &str) -> Vec<String> {
    variable_names(text).into_iter().map(Into::into).collect()
}

/// The variables of what is sent, each once and in order.
#[derive(Default)]
pub(crate) struct Uses {
    pub names: Vec<String>,
    /// The whole address, as it is typed. It may have a secret: this has no `Debug`.
    pub address: String,
    /// The ones of the name of a file.
    pub in_files: Vec<String>,
    /// The ones that are only in the key of a token. They are not sent.
    pub only_sign: Vec<String>,
    /// The ones that only say which server a folder's credential is for. They are not sent.
    pub to_compare: Vec<String>,
    /// The first thing that is never replaced: a `{{` that starts none, or what cannot be made up.
    pub wrong: Option<DraftProblem>,
}

impl Uses {
    fn add(&mut self, text: &str) -> Vec<String> {
        let names = names_in(text);
        for name in &names {
            if !self.names.contains(name) {
                self.names.push(name.clone());
            }
        }
        if self.wrong.is_none() {
            // Each variable is asked for apart.
            let left = replaced(text, |_| Some(String::new())).err();
            self.wrong = left.map(DraftProblem::from);
        }
        names
    }
}

impl Draft {
    /// What the saved request `says`, as a tab that has just opened it would send it.
    pub fn of(says: &Request) -> Self {
        Self {
            method: says.method.clone(),
            address: address_with(&says.url, &says.query),
            path: says.path.clone(),
            headers: says.headers.clone(),
            body: says.body.clone(),
            auth: says.auth.clone(),
            options: says.options.clone(),
        }
    }

    /// What the folder that `says` this gives, as if it was a request.
    pub(crate) fn of_folder(says: &FolderDefaults) -> Self {
        Self {
            address: says.base_url.clone().unwrap_or_default(),
            headers: says.headers.clone(),
            auth: says.auth.clone(),
            ..Self::default()
        }
    }
}

/// `url` with the rows of its query that are turned on, as the page writes them (`address.ts`):
/// they are all of its query.
pub(crate) fn address_with(url: &str, query: &[Row]) -> String {
    let text = url.trim_end();
    let (whole, after) = text.split_at(text.find('#').unwrap_or(text.len()));
    let (before, _) = whole.split_at(whole.find('?').unwrap_or(whole.len()));
    let written = |row: &Row| {
        let name = encoded_in_query(&row.name, true);
        match &row.value {
            None => name,
            Some(value) => format!("{name}={}", encoded_in_query(value, false)),
        }
    };
    let rows = query.iter().filter(|row| row.enabled).map(written);
    let rows: Vec<String> = rows.filter(|one| !one.is_empty()).collect();
    let sign = if rows.is_empty() { "" } else { "?" };
    format!("{before}{sign}{}{after}", rows.join("&"))
}

/// `text` as a part of a query: only what would mean something else is encoded.
fn encoded_in_query(text: &str, is_name: bool) -> String {
    let mut whole = String::with_capacity(text.len());
    for letter in text.chars() {
        let means = matches!(letter, '%' | '&' | '#' | '+' | '\u{feff}')
            || (is_name && letter == '=')
            || letter.is_whitespace()
            || letter.is_control();
        if means {
            let mut bytes = [0; 4];
            for byte in letter.encode_utf8(&mut bytes).bytes() {
                whole.push_str(&format!("%{byte:02X}"));
            }
        } else {
            whole.push(letter);
        }
    }
    whole
}

impl Draft {
    /// With what `making` makes up, but for what cannot be: it is told when it is sent.
    pub(crate) fn made_up(&mut self, making: &mut MadeUp, in_a_folder: bool) {
        let written = self.address.trim();
        self.address = if in_a_folder && written.starts_with('/') {
            // Its server is the folder's to say.
            with_made_up(written, |one| making.one_of_address(one))
        } else {
            making.in_address(written)
        };
        for value in self.path.values_mut() {
            making.in_value(value);
        }
        for header in &mut self.headers {
            making.in_header(header);
        }
        if let Some(auth) = &mut self.auth {
            making.in_auth(auth);
        }
        if let Some(body) = &mut self.body {
            making.in_body(body);
        }
    }

    /// In no folder and in no environment. Opens the files of its body, which can take a while.
    pub fn outgoing(&self) -> Result<Outgoing, DraftProblem> {
        self.outgoing_with(None, &Values::default(), For::Sending)
            .map(|made| made.outgoing)
    }

    /// With what its folders give, and how long it may take, in no environment. Opens the files
    /// of its body too.
    pub fn outgoing_in(&self, given: Inherited) -> Result<(Outgoing, Limits), DraftProblem> {
        self.outgoing_with(Some(given), &Values::default(), For::Sending)
            .map(|made| (made.outgoing, made.limits))
    }

    /// The variables that it uses with what its folders give.
    pub(crate) fn uses(&self, given: Option<Inherited>) -> Result<Uses, DraftProblem> {
        let whole = self.whole(given, |_| false)?;
        let mut uses = Uses {
            address: whole.address(),
            ..Uses::default()
        };
        uses.add(&whole.address());
        for text in self.texts(&whole.given) {
            uses.add(text);
        }
        for file in self
            .body
            .iter()
            .flat_map(|body| content::values_of(body).files)
        {
            let names = uses.add(file);
            uses.in_files.extend(names);
        }
        // The last ones: what is there already is sent too.
        let is_new = |name: &&String| !uses.names.contains(name);
        let key = key_of(&whole.given.auth);
        let of_the_key: Vec<String> = key.iter().flat_map(|key| names_in(key)).collect();
        let only_sign: Vec<String> = of_the_key.iter().filter(is_new).cloned().collect();
        uses.only_sign = only_sign;
        if let Some(key) = key {
            uses.add(key);
        }
        for base in &whole.given.own_servers {
            let names = variable_names(base).into_iter().map(str::to_owned);
            uses.to_compare.extend(names);
        }
        Ok(uses)
    }

    /// The first variable that `worth` does not know and that would be in what says which server
    /// the request goes to: by where it is, whatever it is worth. `uses` is this draft's.
    pub(crate) fn unknown_in_server(
        &self,
        uses: &Uses,
        worth: impl Fn(&str) -> Option<String>,
    ) -> Option<String> {
        // Each one is a word in its place, and the address is made as the one that is sent.
        let word = |at: usize| format!("zz{at}unknownzz");
        let with_words = |name: &str| {
            let at = uses.names.iter().position(|own| own == name)?;
            Some(worth(name).unwrap_or_else(|| word(at)))
        };
        let address = &uses.address;
        let (path, _) = address.split_at(address.find(['?', '#']).unwrap_or(address.len()));
        let mut in_path = BTreeMap::new();
        for (name, value) in &self.path {
            in_path.insert(name.clone(), replaced(value, with_words).ok()?);
        }
        // What is wrong with it is told when it is made to be sent.
        let made = replace_in_address(path, with_words).ok()?;
        let made = fill_path(&made, &in_path).ok()?;
        let server = up_to_path(&made);
        let is_in_it = |at: &usize| server.contains(&word(*at));
        let at = (0..uses.names.len()).find(is_in_it)?;
        uses.names.get(at).cloned()
    }

    /// Every value but the address and the names of files, in the order they are looked at.
    fn texts<'a>(&'a self, given: &'a Together) -> impl Iterator<Item = &'a String> {
        self.path
            .values()
            .chain(given.headers.iter().filter_map(|row| row.value.as_ref()))
            .chain(texts_of(&given.auth))
            .chain(self.body.iter().flat_map(|b| content::values_of(b).texts))
    }

    /// What goes together: nothing is replaced nor opened yet. `has_secret` says whether a value
    /// has a variable that is a secret.
    pub(crate) fn whole(
        &self,
        given: Option<Inherited>,
        has_secret: impl Fn(&str) -> bool,
    ) -> Result<Whole, DraftProblem> {
        let own: Vec<Row> = self
            .headers
            .iter()
            .map(|row| Row {
                name: row.name.trim().to_owned(),
                ..row.clone()
            })
            .filter(|row| !row.name.is_empty() || row.value.as_ref().is_some_and(|v| !v.is_empty()))
            .collect();
        let in_a_folder = given.is_some();
        let given =
            given
                .unwrap_or_default()
                .with(&own, self.auth.as_ref(), &self.options, has_secret);
        let written = self.address.trim().to_owned();
        let goes_after = written.starts_with('/');
        if goes_after && in_a_folder && given.base_url.is_none() {
            return Err(DraftProblem::NoBaseUrl);
        }
        check_auth(&given)?;
        Ok(Whole { written, given })
    }

    /// With its variables as `values` says, in what its folders give. To be sent, opens the
    /// files of its body.
    pub(crate) fn outgoing_with(
        &self,
        given: Option<Inherited>,
        values: &Values,
        made_for: For,
    ) -> Result<Made, DraftProblem> {
        if given.as_ref().is_some_and(|given| !given.can_be_sent()) {
            return Err(DraftProblem::NotTrusted);
        }
        let whole = self.whole(given, |value| values.has_secret_in(value))?;
        self.made(whole, values, made_for)
    }

    /// The same, of what goes together already.
    pub(crate) fn made(
        &self,
        whole: Whole,
        values: &Values,
        made_for: For,
    ) -> Result<Made, DraftProblem> {
        let worth = |name: &str| values.get(name);
        let address = whole.address();
        let start = whole.start().to_owned();
        let files = self.body.iter().flat_map(|b| content::values_of(b).files);
        let texts = self.texts(&whole.given).chain(key_of(&whole.given.auth));
        let texts = [&address].into_iter().chain(texts);
        content::check_variables(texts.chain(files), worth)?;
        let given = whole.given;

        let mut headers: Vec<(String, String)> = Vec::new();
        let mut from: Vec<HeaderFrom> = Vec::new();
        for (row, file) in given.headers.into_iter().zip(given.header_files) {
            let value = replaced(&row.value.unwrap_or_default(), worth)?;
            headers.push((row.name, value));
            from.push(file.map_or(HeaderFrom::Request, HeaderFrom::Folder));
        }

        let start = replaced(&start, worth)?;
        let (path, query) = replaced_address(&address, worth)?;
        let address = format!("{path}{query}");

        for credential in given.credentials {
            // As the address: a `base_url` may be one variable.
            // What its folder makes up in the path of its `base_url` says nothing of the server.
            let replace = |value: &str| {
                let any = made_up::in_address(value, |_| Some(String::new()));
                replaced(&any, worth).ok()
            };
            if !credential.is_for(&address, replace) {
                return Err(DraftProblem::CredentialElsewhere {
                    name: credential.name,
                    file: credential.folder.file.clone(),
                });
            }
        }

        let mut in_query = String::new();
        let mut signs = None;
        match auth::written(&given.auth, made_for, |value| Ok(replaced(value, worth)?))? {
            None => {}
            Some(auth::Written::Header { name, value }) => {
                headers.push((name, value));
                from.push(HeaderFrom::Auth(given.auth_file));
            }
            Some(auth::Written::Parameter { pair }) => in_query = pair,
            Some(auth::Written::Signs(all)) => signs = Some((Arc::new(all), given.auth_file)),
        }

        let mut in_path = BTreeMap::new();
        for (name, value) in &self.path {
            in_path.insert(name.clone(), replaced(value, worth)?);
        }
        let address =
            fill_path(&path, &in_path)? + &with_parameter(&as_it_reads(&query), &in_query);

        let is_type = |name: &str| name.eq_ignore_ascii_case("content-type");
        let given_type = headers.iter().find(|(name, _)| is_type(name));
        let written = match &self.body {
            None => Written::default(),
            Some(body) => {
                let given_type = given_type.map(|(_, value)| value.as_str());
                let body = content::with_values(body, worth)?;
                content::write(&body, given.beside.as_ref(), given_type, made_for)?
            }
        };
        // A header says what the body is, unless it is in parts: then it lacks what separates
        // them.
        let in_parts = matches!(self.body, Some(Body::Multipart { .. }));
        let own_type = written
            .content_type
            .filter(|_| in_parts || given_type.is_none())
            .map(|own| ("Content-Type".to_owned(), own));
        let instead = own_type.is_some();
        let (headers, from): (Vec<_>, Vec<_>) = own_type
            .map(|own| (own, HeaderFrom::Body))
            .into_iter()
            .chain(
                (headers.into_iter().zip(from))
                    .filter(|((name, _), _)| !(instead && is_type(name))),
            )
            .unzip();
        let from = headers.iter().map(|(name, _)| name.clone()).zip(from);
        let mut from: Vec<_> = from.collect();
        let mut outgoing = Outgoing::new(&self.method, &address, &headers, written.payload)?;
        if let Some((signs, file)) = signs {
            let by = |name| (name, HeaderFrom::Auth(file.clone()));
            from.extend(signs.header_names().into_iter().map(by));
            outgoing.signs = Some(signs);
        }
        // `{{a}}//b.test` goes to `b.test` when `a` is `https:`, and a review takes it for a path.
        if !outgoing.is_for_server_of(&start) {
            return Err(DraftProblem::ServerInPath);
        }
        let seconds = |given: Option<u32>| given.map(|n| Duration::from_secs(n.into()));
        let usual = Limits::default();
        let limits = Limits {
            connect: seconds(given.connect_timeout).unwrap_or(usual.connect),
            whole: seconds(given.timeout).or(usual.whole),
        };
        Ok(Made {
            outgoing,
            from,
            limits,
            follows: given.follows,
        })
    }
}

/// `address` with its variables as `worth` says: what is before its query, and the rest.
fn replaced_address(
    address: &str,
    worth: impl Fn(&str) -> Option<String>,
) -> Result<(String, String), DraftProblem> {
    // A brace after the path is a character as any other.
    let (path, query) = address.split_at(address.find(['?', '#']).unwrap_or(address.len()));
    let path = replace_in_address(path, &worth).map_err(|problem| match problem {
        NotReplaced::Left(left) => DraftProblem::from(left),
        NotReplaced::Path(problem) => problem.into(),
    })?;
    let query = replaced(query, |name| Some(encoded_in_path(&worth(name)?)))?;
    Ok((path, query))
}

/// What a request is, once its folders gave what they give, with its variables in it.
#[derive(Clone)]
pub(crate) struct Parts {
    pub address: String,
    pub path: BTreeMap<String, String>,
    pub headers: Vec<Row>,
    pub auth: Auth,
    pub body: Option<Body>,
}

/// The same with its variables replaced, as they go in what is sent. No file is opened.
pub(crate) struct Filled {
    pub address: String,
    /// The user and the password that it is sent with.
    pub user: Option<(String, String)>,
    pub headers: Vec<Row>,
    pub body: Option<Body>,
}

impl Parts {
    /// With what `make` gives in the place of each `{{$name}}`, wherever one can be.
    pub fn made_up(&mut self, mut make: impl FnMut(&str) -> String) {
        let mut one = |text: &mut String| *text = with_made_up(text, |name| Some(make(name)));
        one(&mut self.address);
        self.path.values_mut().for_each(&mut one);
        let of_headers = self.headers.iter_mut();
        of_headers
            .filter_map(|row| row.value.as_mut())
            .for_each(&mut one);
        match &mut self.auth {
            Auth::None => {}
            Auth::Basic { username, password } => {
                one(username);
                one(password);
            }
            Auth::Bearer { token } => one(token),
            Auth::ApiKey { value, .. } => one(value),
            Auth::Aws {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            } => {
                let keys = [access_key, secret_key, region, service];
                keys.into_iter().chain(session_token).for_each(&mut one);
            }
            Auth::Jwt {
                algorithm: _,
                key,
                claims,
                header,
                expires_in: _,
                place: _,
                name: _,
                prefix,
            } => {
                let texts = [key, claims].into_iter().chain(header).chain(prefix);
                texts.for_each(&mut one);
            }
        }
        match &mut self.body {
            Some(Body::Json(content) | Body::Xml(content) | Body::Text(content)) => match content {
                Content::Text {
                    text,
                    variables: true,
                } => one(text),
                Content::Text {
                    variables: false, ..
                } => {}
                Content::File { file } => one(file),
            },
            Some(Body::Form { fields }) => {
                let values = fields.iter_mut().filter_map(|row| row.value.as_mut());
                values.for_each(&mut one);
            }
            Some(Body::Multipart { parts }) => {
                for part in parts {
                    let all = [&mut part.value, &mut part.file, &mut part.content_type];
                    all.into_iter().flatten().for_each(&mut one);
                }
            }
            Some(Body::File { file }) => one(file),
            None => {}
        }
    }

    /// The same with what `worth` gives for each variable; the ones that it does not know stay.
    pub fn with(&self, worth: impl Fn(&str) -> Option<String>) -> Result<Self, DraftProblem> {
        let kept = |name: &str| Some(worth(name).unwrap_or_else(|| format!("{{{{{name}}}}}")));
        let value = |text: &str| Ok::<_, DraftProblem>(replaced(text, kept)?);
        let end = self.address.find(['?', '#']).unwrap_or(self.address.len());
        let (before, query) = self.address.split_at(end);
        let query = replaced(query, |name| match worth(name) {
            Some(worth) => Some(encoded_in_path(&worth)),
            None => kept(name),
        })?;
        let mut auth = self.auth.clone();
        match &mut auth {
            Auth::None => {}
            Auth::Basic { username, password } => {
                *username = value(username)?;
                *password = value(password)?;
            }
            Auth::Bearer { token } => *token = value(token)?,
            Auth::ApiKey { value: key, .. } => *key = value(key)?,
            Auth::Aws {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            } => {
                let keys = [access_key, secret_key, region, service];
                for key in keys.into_iter().chain(session_token) {
                    *key = value(key)?;
                }
            }
            Auth::Jwt {
                algorithm: _,
                key,
                claims,
                header,
                expires_in: _,
                place: _,
                name: _,
                prefix,
            } => {
                for text in [key, claims].into_iter().chain(header).chain(prefix) {
                    *text = value(text)?;
                }
            }
        }
        let mut path = BTreeMap::new();
        for (name, text) in &self.path {
            path.insert(name.clone(), value(text)?);
        }
        let mut headers = self.headers.clone();
        for row in &mut headers {
            row.value = row.value.as_deref().map(value).transpose()?;
        }
        let body = self.body.as_ref();
        Ok(Self {
            address: value(before)? + &query,
            path,
            headers,
            auth,
            body: body
                .map(|body| content::with_values(body, kept))
                .transpose()?,
        })
    }

    /// `worth` gives each variable, as in a send.
    pub fn filled(self, worth: impl Fn(&str) -> Option<String>) -> Result<Filled, DraftProblem> {
        let worth = |name: &str| worth(name);
        let value = |text: &str| Ok::<_, DraftProblem>(replaced(text, worth)?);
        let (before, query) = replaced_address(&self.address, worth)?;
        let mut headers = Vec::new();
        for row in self.headers {
            headers.push(Row::new(row.name, value(&row.value.unwrap_or_default())?));
        }
        let (mut user, mut in_query) = (None, String::new());
        if let Auth::Basic { username, password } = &self.auth {
            user = Some((value(username)?, value(password)?));
        } else {
            match auth::written(&self.auth, For::Seeing, value)? {
                None => {}
                Some(auth::Written::Header { name, value }) => headers.push(Row::new(name, value)),
                Some(auth::Written::Parameter { pair }) => in_query = pair,
                // Only a send signs. Whoever writes it in a program leaves it out before.
                Some(auth::Written::Signs(_)) => {}
            }
        }
        let mut path = BTreeMap::new();
        for (name, text) in self.path {
            path.insert(name, value(&text)?);
        }
        let address = fill_path(&before, &path)? + &with_parameter(&as_it_reads(&query), &in_query);
        let body = self.body.map(|body| content::with_values(&body, worth));
        Ok(Filled {
            address,
            user,
            headers,
            body: body.transpose()?,
        })
    }
}

/// What a draft is sent as.
pub(crate) struct Made {
    pub outgoing: Outgoing,
    /// Who gives each header that somebody wrote, by its name and in order.
    pub from: Vec<(String, HeaderFrom)>,
    pub limits: Limits,
    /// Whether an answer that points somewhere else is followed.
    pub follows: bool,
}

/// Who gives a header that is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderFrom {
    /// It is written in the request.
    Request,
    /// The folder of this file.
    Folder(PathBuf),
    /// How the request says who sends it: itself or, with a file, its folder.
    Auth(Option<PathBuf>),
    /// The type of its body.
    Body,
    Cookies,
    /// The app, in every request.
    App,
}

/// A tab with what its folders give.
pub(crate) struct Whole {
    /// The address, as it is typed.
    written: String,
    pub given: Together,
}

impl Whole {
    /// With `written` as its whole address, whatever its folders say.
    pub fn at(self, written: String) -> Self {
        let mut given = self.given;
        given.base_url = None;
        Self { written, given }
    }

    /// After the `base_url`, if it goes there.
    pub fn address(&self) -> String {
        match &self.given.base_url {
            Some(base) if self.written.starts_with('/') => {
                format!("{}{}", base.trim_end_matches('/'), self.written)
            }
            Some(_) | None => self.written.clone(),
        }
    }

    /// What is before the path, where the server has to be: in the `base_url` alone, if it goes
    /// after one.
    fn start(&self) -> &str {
        start_of_address(match &self.given.base_url {
            Some(base) if self.written.starts_with('/') => base,
            Some(_) | None => &self.written,
        })
    }
}

/// `address` before its path, as whoever reads an address finds it: `https:/a.test` and
/// `https:\\a.test` say a server too, and what is taken out of an address hides none.
pub(crate) fn up_to_path(address: &str) -> String {
    let read = address.replace(['\t', '\n', '\r'], "");
    let after_scheme = read.find(':').map_or(0, |at| at + 1);
    let slashes = |c: char| matches!(c, '/' | '\\');
    let server = read[after_scheme..].trim_start_matches(slashes);
    let start = read.len() - server.len();
    let end = server.find(|c| slashes(c) || matches!(c, '?' | '#'));
    read[..start + end.unwrap_or(server.len())].to_owned()
}

/// `query`, which starts with `?` when it has something, with one more parameter at its end.
fn with_parameter(query: &str, pair: &str) -> String {
    // What is after `#` is not sent.
    let (query, after) = query.split_at(query.find('#').unwrap_or(query.len()));
    let sign = match query {
        _ if pair.is_empty() => "",
        "" => "?",
        "?" => "",
        _ if query.ends_with('&') => "",
        _ => "&",
    };
    format!("{query}{sign}{pair}{after}")
}

/// `query` with what would not arrive as it reads encoded: a `%` that encodes nothing, which a
/// server may refuse, and the characters that whoever reads an address takes out of it.
pub(crate) fn as_it_reads(query: &str) -> String {
    let encodes = |after: &str| {
        let digits = after.as_bytes().get(..2);
        digits.is_some_and(|two| two.iter().all(u8::is_ascii_hexdigit))
    };
    let mut whole = String::with_capacity(query.len());
    for (at, letter) in query.char_indices() {
        match letter {
            '%' if !encodes(&query[at + 1..]) => whole.push_str("%25"),
            '\t' => whole.push_str("%09"),
            '\n' => whole.push_str("%0A"),
            '\r' => whole.push_str("%0D"),
            letter => whole.push(letter),
        }
    }
    whole
}

#[cfg(test)]
mod tests {
    use spelaion_files::FileOf;

    use super::*;
    use crate::collections::{ApiKeyPlace, CollectionsFolder, Content, JwtAlgorithm, Part};

    fn draft(address: &str) -> Draft {
        Draft {
            method: "POST".into(),
            address: address.into(),
            ..Draft::default()
        }
    }

    fn with_body(kind: fn(Content) -> Body, text: &str) -> Draft {
        let content = Content::Text {
            text: text.to_owned(),
            variables: true,
        };
        Draft {
            body: Some(kind(content)),
            ..draft("http://a")
        }
    }

    fn off(name: &str, value: &str) -> Row {
        Row {
            enabled: false,
            ..Row::new(name, value)
        }
    }

    fn refused(draft: &Draft) -> DraftProblem {
        draft.outgoing().map(|_| ()).unwrap_err()
    }

    #[test]
    fn a_body_says_what_it_is_unless_a_header_does() {
        for (kind, said) in [
            (Body::Json as fn(Content) -> Body, "application/json"),
            (Body::Xml, "application/xml"),
            (Body::Text, "text/plain; charset=utf-8"),
        ] {
            let sent = with_body(kind, "a\r\nb").outgoing().unwrap();
            assert_eq!(sent.headers["content-type"], said);
            assert_eq!(sent.body.read(), b"a\nb");
            // Nothing written is no body, of any type.
            let sent = with_body(kind, "").outgoing().unwrap();
            assert!(!sent.headers.contains_key("content-type"));
        }
        let mut own = with_body(Body::Json, "{}");
        own.headers = vec![Row::new("content-TYPE", "application/vnd.a+json")];
        let sent = own.outgoing().unwrap();
        let types = sent.headers.get_all("content-type");
        assert_eq!(
            types.iter().collect::<Vec<_>>(),
            ["application/vnd.a+json"],
            "one, and the person's"
        );
        own.headers = vec![off("Content-Type", "text/csv")];
        let sent = own.outgoing().unwrap();
        assert_eq!(sent.headers["content-type"], "application/json");
    }

    #[test]
    fn a_row_that_is_turned_off_is_not_sent_nor_read() {
        let mut draft = draft("http://a");
        draft.headers = vec![
            Row::new("X-A", "1"),
            off("X-A", "2"),
            Row::new(" X-A ", "3"),
            Row::new("", ""),
            off("not a name", "{{token}}"),
        ];
        let sent = draft.outgoing().unwrap();
        let values = sent.headers.get_all("x-a");
        assert_eq!(values.iter().collect::<Vec<_>>(), ["1", "3"]);

        draft.headers.push(Row::new("", "a value for nobody"));
        let name = String::new();
        let problem = OutgoingProblem::NotHeaderName { name };
        assert_eq!(refused(&draft), DraftProblem::Outgoing(problem));
    }

    #[test]
    fn a_variable_is_never_sent_as_text() {
        let variable = |name: &str| DraftProblem::Variable { name: name.into() };
        for (address, expected) in [
            ("https://{{host}}/a", variable("host")),
            ("https://a/{{id}}?k={{key}}", variable("id")),
            ("https://a/{id}?k={{key}}", variable("key")),
            ("https://a/{{ id }}", DraftProblem::Mistyped),
            (
                "localhost:3000",
                DraftProblem::Outgoing(OutgoingProblem::NotAddress),
            ),
        ] {
            assert_eq!(refused(&draft(address)), expected);
        }
        let body = with_body(Body::Text, "{\"token\": \"{{token}}\"}");
        assert_eq!(refused(&body), variable("token"));
        let mut header = draft("https://a");
        header.headers = vec![Row::new("Authorization", "Bearer {{token}}")];
        assert_eq!(refused(&header), variable("token"));
        let mut path = draft("https://a/{id}");
        path.path = BTreeMap::from([("id".into(), "{{id}}".into())]);
        assert_eq!(refused(&path), variable("id"));
    }

    /// The review of a team's folder shows as the server what is before the path of an address,
    /// and each address on its own.
    #[test]
    fn the_server_is_not_in_what_is_written_as_the_path() {
        let send = |base: &str, address: &str, a: &str, b: &str| {
            let values = Values::of_texts([("a", a), ("b", b)]);
            let given = Inherited::of_base_url(base);
            let made = draft(address).outgoing_with(Some(given), &values, For::Sending);
            made.map(|made| made.outgoing.address())
        };
        for (base, address, a, b) in [
            ("", "{{a}}//x.test/y", "https:", ""),
            ("", "{{a}}//x.test/y", "https:/", ""),
            ("", "{{a}}/x.test/y", "https://\\", ""),
            ("", "{{a}}/x.test/y", "https://\t", ""),
            ("", "{{a}}\\x.test/y", "https://", ""),
            ("", "{{a}}//{{b}}/y", "https:", "x.test"),
            ("", "{{a}}{{b}}//x.test/y", "https", ":"),
            ("", "https://{{a}}//x.test/y", "", ""),
            ("", "https://{{a}}//x.test/y", "/", ""),
            ("", "https://{{a}}\\x.test/y", "\\", ""),
            ("https://\\", "/x.test/y", "", ""),
            ("{{a}}", "//x.test/y", "https:", ""),
            // With what comes after it, it would be a scheme and its slashes.
            ("{{a}}:", "//x.test/y", "https", ""),
            ("{{a}}:", "//{{b}}/y", "https", "x.test"),
        ] {
            let refused = send(base, address, a, b);
            let expected = Err(DraftProblem::ServerInPath);
            assert_eq!(refused, expected, "{base} {address}: {a}, {b}");
        }
        for (base, address, a, b, expected) in [
            ("", "{{a}}/y", "https://x.test/", "", "https://x.test/y"),
            ("", "{{a}}/y", " https://x.test/v", "", "https://x.test/v/y"),
            ("", "{{a}}//y", "https://x.test", "", "https://x.test//y"),
            ("", "{{a}}\\y", "https://x.test", "", "https://x.test/y"),
            (
                "",
                "{{a}}://{{b}}/y",
                "http",
                "x.test:81",
                "http://x.test:81/y",
            ),
            ("", "{{a}}:{{b}}/y", "https", "//x.test", "https://x.test/y"),
            (
                "",
                "{{a}}{{b}}",
                "https:/",
                "/x.test/y?z",
                "https://x.test/y?z",
            ),
            ("", "http{{a}}://{{b}}/y", "s", "x.test", "https://x.test/y"),
            (
                "",
                "https://{{a}}{{b}}?z",
                "x.te",
                "st",
                "https://x.test/?z",
            ),
            ("", "https://\\{{a}}/y", "x.test", "", "https://x.test/y"),
            ("{{a}}", "//y", "https://x.test", "", "https://x.test//y"),
            ("{{a}}/v/", "/y", "https://x.test", "", "https://x.test/v/y"),
            ("{{a}}://{{b}}", "/y", "https", "x.test", "https://x.test/y"),
        ] {
            let sent = send(base, address, a, b);
            assert_eq!(sent.as_deref(), Ok(expected), "{base} {address}: {a}, {b}");
        }
    }

    /// What the folders `c` and `c/d` give, from these `_folder.toml`.
    fn given(outer: &str, inner: &str) -> Inherited {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("apis/c/d");
        std::fs::create_dir_all(&folder).unwrap();
        for (file, text) in [("../_folder.toml", outer), ("_folder.toml", inner)] {
            let text = format!("schema_version = 1\n{text}");
            std::fs::write(folder.join(file), text).unwrap();
        }
        CollectionsFolder::new(dir.path(), FileOf::Person)
            .given_in("c/d")
            .unwrap()
    }

    #[test]
    fn what_the_folders_give_goes_with_it() {
        let outer = r#"base_url = "http://a/v1/"
            headers = [{ name = "X-A", value = "outer" }, { name = "X-B", value = "outer" }]
            options = { timeout = 9, connect_timeout = 3 }"#;
        let inner = r#"headers = [{ name = "x-a", value = "inner" }]
            options = { timeout = 5 }"#;
        let mut draft = draft("/users/{id}?q=1");
        draft.path = BTreeMap::from([("id".into(), "7".into())]);
        draft.headers = vec![off("X-B", ""), Row::new("X-C", "own")];
        let (sent, limits) = draft.outgoing_in(given(outer, inner)).unwrap();
        assert_eq!(sent.target, "/v1/users/7?q=1");
        assert_eq!(sent.headers["x-a"], "inner");
        assert_eq!(sent.headers["x-c"], "own");
        assert!(!sent.headers.contains_key("x-b"), "a row turned it off");
        assert_eq!(limits.connect, Duration::from_secs(3));
        assert_eq!(limits.whole, Some(Duration::from_secs(5)));

        draft.options.timeout = Some(1);
        draft.address = "http://b/whole".into();
        draft.path.clear();
        let (sent, limits) = draft.outgoing_in(given(outer, inner)).unwrap();
        assert_eq!(
            (sent.server.name(), sent.target.as_str()),
            ("b".into(), "/whole")
        );
        assert_eq!(limits.whole, Some(Duration::from_secs(1)));
    }

    #[test]
    fn a_folder_cannot_have_it_sent_without_what_it_asks_for() {
        let refused = |draft: &Draft, outer: &str| {
            let sent = draft.outgoing_in(given(outer, ""));
            sent.map(|_| ()).unwrap_err()
        };
        let variable = |name: &str| DraftProblem::Variable { name: name.into() };
        let auth = "auth = { type = \"bearer\", token = \"{{token}}\" }";
        assert_eq!(refused(&draft("/x"), ""), DraftProblem::NoBaseUrl);
        assert_eq!(
            refused(&draft("/x"), "base_url = \"{{base}}/v1\""),
            variable("base")
        );
        assert_eq!(refused(&draft("http://a"), auth), variable("token"));
        let header = "headers = [{ name = \"X-A\", value = \"{{a}}\" }]";
        assert_eq!(refused(&draft("http://a"), header), variable("a"));

        let mut own = draft("http://a");
        own.headers = vec![Row::new("authorization", "x")];
        assert_eq!(refused(&own, auth), DraftProblem::TwoCredentials);
        own.auth = Some(Auth::None);
        let (sent, _) = own.outgoing_in(given(auth, "")).unwrap();
        assert_eq!(sent.headers["authorization"], "x");
        own.headers.clear();
        own.auth = Some(Auth::Bearer {
            token: "typed".into(),
        });
        let (sent, _) = own.outgoing_in(given(auth, "")).unwrap();
        assert_eq!(sent.headers["authorization"], "Bearer typed");
    }

    fn key(name: &str, value: &str, place: ApiKeyPlace) -> Auth {
        Auth::ApiKey {
            name: name.into(),
            value: value.into(),
            place,
        }
    }

    fn basic(username: &str, password: &str) -> Auth {
        Auth::Basic {
            username: username.into(),
            password: password.into(),
        }
    }

    fn with_auth(address: &str, auth: Auth) -> Draft {
        Draft {
            auth: Some(auth),
            ..draft(address)
        }
    }

    #[test]
    fn each_authentication_is_written_where_it_goes() {
        // The one of RFC 7617, and what is not ASCII in UTF-8.
        for (user, password, said) in [
            (
                "Aladdin",
                "open sesame",
                "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==",
            ),
            ("test", "123£", "Basic dGVzdDoxMjPCow=="),
            ("", "a:b", "Basic OmE6Yg=="),
        ] {
            let sent = with_auth("http://a", basic(user, password));
            let sent = sent.outgoing().unwrap();
            assert_eq!(sent.headers["authorization"], said);
        }
        let sent = with_auth("http://a?q=1", key(" X-Team ", "a b", ApiKeyPlace::Header));
        let sent = sent.outgoing().unwrap();
        assert_eq!(sent.headers["x-team"], "a b");
        assert_eq!(sent.target, "/?q=1");
        for (address, target) in [
            ("http://a", "/?k%26=%26a+%3D%23"),
            ("http://a/b?", "/b?k%26=%26a+%3D%23"),
            ("http://a?q=1#top", "/?q=1&k%26=%26a+%3D%23"),
            ("http://a?q=1&", "/?q=1&k%26=%26a+%3D%23"),
        ] {
            let sent = with_auth(address, key("k&", "&a =#", ApiKeyPlace::Query));
            let sent = sent.outgoing().unwrap();
            assert_eq!(sent.target, target, "{address}");
            assert!(!sent.headers.contains_key("authorization"));
        }
    }

    #[test]
    fn an_authentication_says_who_sends_and_nothing_else() {
        assert_eq!(
            refused(&with_auth("http://a", basic("ana:x", "hunter2"))),
            DraftProblem::ColonInUser
        );
        for name in ["", " "] {
            let nameless = with_auth("http://a", key(name, "hunter2", ApiKeyPlace::Query));
            assert_eq!(refused(&nameless), DraftProblem::NoKeyName);
        }
        let in_header = |name: &str| {
            let place = Some(ApiKeyPlace::Header);
            [
                key(name, "x", ApiKeyPlace::Header),
                token(None, Some(name), None),
                token(place, Some(name), Some("")),
            ]
        };
        let own = ["Host", " host", "content-type", "Connection", "TE"];
        // By HTTP/2 these are not sent, with nothing said.
        for name in own.into_iter().chain(["Keep-Alive", "proxy-connection"]) {
            for auth in in_header(name) {
                let told = refused(&with_auth("http://a", auth));
                assert!(matches!(told, DraftProblem::KeyInHeader { .. }), "{name}");
                // It can be either.
                assert!(!told.to_string().contains("API key"), "{told}");
            }
        }
        // They say where the body ends, and what they have is written again for each send.
        for name in ["Content-Length", "transfer-encoding"] {
            for auth in in_header(name) {
                let told = refused(&with_auth("http://a", auth));
                let name = name.to_owned();
                let expected = OutgoingProblem::HeaderOfTheBody { name };
                assert_eq!(told, DraftProblem::Outgoing(expected));
            }
        }
        // It ends the header and starts another, and no error repeats it.
        for auth in [
            Auth::Bearer {
                token: "hunter2\r\nX-Evil: 1".into(),
            },
            key("X-Key", "hunter2\n", ApiKeyPlace::Header),
            key("X-Key: 1\r\nX", "hunter2", ApiKeyPlace::Header),
            key("{{name}}", "hunter2", ApiKeyPlace::Header),
        ] {
            let told = refused(&with_auth("http://a", auth));
            assert!(!format!("{told} {told:?}").contains("hunter2"), "{told:?}");
        }
        // One header is not two credentials, whoever it is that gives it.
        let mut both = with_auth("http://a", key("X-Key", "x", ApiKeyPlace::Header));
        for name in ["x-KEY", "Authorization"] {
            both.headers = vec![Row::new(name, "y")];
            assert_eq!(refused(&both), DraftProblem::TwoCredentials);
            both.headers = vec![off(name, "y")];
            assert!(both.outgoing().is_ok(), "it is not sent");
        }
    }

    fn aws(change: impl FnOnce(&mut [String; 5])) -> Auth {
        let mut all = ["AKID", "s3cr/et+", "tok/en==", "eu-west-1", "s3"].map(str::to_owned);
        change(&mut all);
        let [access_key, secret_key, token, region, service] = all;
        Auth::Aws {
            access_key,
            secret_key,
            session_token: Some(token),
            region,
            service,
        }
    }

    #[test]
    fn a_signature_is_not_made_with_what_would_say_something_else() {
        let fields = [
            AwsField::AccessKey,
            AwsField::SecretKey,
            AwsField::SessionToken,
            AwsField::Region,
            AwsField::Service,
        ];
        let told = |at: usize, value: &str| {
            let auth = aws(|all| all[at] = value.to_owned());
            with_auth("http://a", auth).outgoing().map(|_| ())
        };
        for (at, field) in fields.into_iter().enumerate() {
            let expected = Err(DraftProblem::NotForAws { field });
            for value in ["hunter2\r\nX-Evil: 1", "hunter2\n"] {
                let told = told(at, value);
                let is_trimmed = at > 2 && value.trim() == "hunter2";
                let expected = if is_trimmed { Ok(()) } else { expected.clone() };
                assert_eq!(told, expected, "{field}");
                assert!(!format!("{told:?}").contains("hunter2"));
            }
            // Only the token of a session can be none.
            let expected = if at == 2 { Ok(()) } else { expected };
            assert_eq!(told(at, ""), expected, "{field}");
        }
        for (at, value) in [
            (
                0,
                "AKID/20150830/eu-west-1/s3/aws4_request, SignedHeaders=host",
            ),
            (0, "a b"),
            (0, "AKID/20150830"),
            (0, "AKID,SignedHeaders=host"),
            (3, "eu/s3"),
            (4, "s3, Signature=0"),
            (4, "{{service}}"),
        ] {
            assert!(told(at, value).is_err(), "{value}");
        }
    }

    #[test]
    fn a_signature_is_alone_in_its_headers() {
        let mut both = with_auth("http://a", aws(|_| {}));
        for name in [
            "authorization",
            "X-Amz-Date",
            "x-amz-content-sha256",
            "X-Amz-Security-Token",
        ] {
            both.headers = vec![Row::new(name, "y")];
            assert_eq!(refused(&both), DraftProblem::TwoCredentials, "{name}");
            both.headers = vec![off(name, "y")];
            assert!(both.outgoing().is_ok(), "it is not sent");
        }
        // With no session it is as any other header, and is signed as it.
        both.headers = vec![Row::new("X-Amz-Security-Token", "y")];
        let Some(Auth::Aws { session_token, .. }) = &mut both.auth else {
            panic!("it is another");
        };
        *session_token = None;
        let shown = both.outgoing().unwrap().signed_headers("later");
        let (_, authorization) = shown.last().unwrap();
        assert!(
            authorization.contains(";x-amz-security-token,"),
            "{authorization}"
        );
    }

    fn token(place: Option<ApiKeyPlace>, name: Option<&str>, prefix: Option<&str>) -> Auth {
        Auth::Jwt {
            algorithm: JwtAlgorithm::Hs256,
            key: "s3cret".into(),
            claims: "{}".into(),
            header: None,
            expires_in: None,
            place,
            name: name.map(Into::into),
            prefix: prefix.map(Into::into),
        }
    }

    #[test]
    fn a_token_is_alone_in_its_header() {
        for (name, own) in [
            (None, "authorization"),
            (Some("X-Token"), "x-token"),
            // Of two that say who sends it, a server takes the one that it wants.
            (Some("X-Token"), "Authorization"),
        ] {
            let mut both = with_auth("http://a", token(None, name, None));
            both.headers = vec![Row::new(own, "y")];
            assert_eq!(refused(&both), DraftProblem::TwoCredentials, "{own}");
        }
        let mut both = with_auth("http://a", token(Some(ApiKeyPlace::Query), None, None));
        both.headers = vec![Row::new("Authorization", "y")];
        assert_eq!(refused(&both), DraftProblem::TwoCredentials);
    }

    #[test]
    fn a_token_goes_where_it_is_said_and_with_what_is_said_before() {
        use ApiKeyPlace::{Header, Query};
        for (auth, headers, parameter) in [
            (
                token(None, None, None),
                vec![("authorization", "Bearer later")],
                None,
            ),
            (
                token(Some(Header), Some("X-Token"), Some("")),
                vec![("x-token", "later")],
                None,
            ),
            (
                token(None, None, Some(" JWT ")),
                vec![("authorization", "JWT later")],
                None,
            ),
            (
                token(Some(Query), None, None),
                vec![],
                Some("?access_token=later"),
            ),
            (
                token(Some(Query), Some("a&b"), Some("x")),
                vec![],
                Some("?a%26b=x+later"),
            ),
        ] {
            let outgoing = with_auth("http://a", auth).outgoing().unwrap();
            let shown = outgoing.signed_headers("later");
            let shown: Vec<_> = shown
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect();
            assert_eq!(shown, headers);
            assert_eq!(outgoing.signed_parameter("later").as_deref(), parameter);
        }
        for (auth, problem) in [
            (
                token(None, Some("Host"), None),
                DraftProblem::KeyInHeader {
                    name: "Host".into(),
                },
            ),
            (token(None, Some(" "), None), DraftProblem::NoKeyName),
            (
                token(None, None, Some("a\r\nX-Evil: 1")),
                DraftProblem::Outgoing(OutgoingProblem::NotHeaderValue {
                    name: "Authorization".into(),
                }),
            ),
        ] {
            assert_eq!(refused(&with_auth("http://a", auth)), problem);
        }
    }

    #[test]
    fn the_authentication_of_a_folder_goes_only_to_its_server() {
        let base = "base_url = \"https://api.test/v1\"";
        for auth in [
            r#"{ type = "aws", access_key = "{{p}}", secret_key = "{{p}}", region = "r", service = "s3" }"#,
            r#"{ type = "jwt", algorithm = "HS256", key = "{{p}}", claims = "{}" }"#,
            r#"{ type = "jwt", algorithm = "HS256", key = "{{p}}", claims = "{}", in = "query" }"#,
            r#"{ type = "basic", username = "a", password = "{{p}}" }"#,
            r#"{ type = "bearer", token = "{{p}}" }"#,
            r#"{ type = "api_key", name = "X-Team", value = "{{p}}", in = "header" }"#,
            r#"{ type = "api_key", name = "team", value = "{{p}}", in = "query" }"#,
        ] {
            let outer = format!("{base}\nauth = {auth}");
            let values = Values::of_a_secret("p", "hunter2");
            let to = |draft: &Draft, outer: &str, inner: &str| {
                let sent = draft.outgoing_with(Some(given(outer, inner)), &values, For::Sending);
                sent.map(|_| ())
            };
            let is_elsewhere = |told: &Result<(), DraftProblem>| {
                matches!(told, Err(DraftProblem::CredentialElsewhere { .. }))
            };
            for address in ["/x", "https://API.test:443/other"] {
                assert_eq!(to(&draft(address), &outer, ""), Ok(()), "{auth}");
            }
            for address in [
                "http://api.test/v1/x",
                "https://api.test:8443/v1/x",
                "https://api.test.evil.example/v1/x",
                "https://other.test/?https://api.test/v1",
            ] {
                let told = to(&draft(address), &outer, "");
                assert!(is_elsewhere(&told), "{auth}, {address}: {told:?}");
            }
            let inner = "base_url = \"https://other.test\"";
            assert!(is_elsewhere(&to(&draft("/x"), &outer, inner)), "{auth}");
            let mut hosted = draft("/x");
            hosted.headers = vec![Row::new("Host", "other.test")];
            assert!(is_elsewhere(&to(&hosted, &outer, "")), "{auth}");
            let nowhere = format!("auth = {auth}");
            let told = to(&draft("https://api.test/x"), &nowhere, "");
            assert!(is_elsewhere(&told), "{auth}: {told:?}");

            // With its own, or with none, nothing of the folder's goes.
            for own in [Auth::None, basic("me", "mine")] {
                let own = with_auth("https://other.test/", own);
                let (sent, _) = own.outgoing_in(given(&outer, "")).unwrap();
                assert!(!sent.headers.contains_key("x-team"));
                assert_eq!(sent.target, "/");
            }
            let (sent, _) = draft("https://other.test/")
                .outgoing_in(given(&outer, "auth = { type = \"none\" }"))
                .unwrap();
            assert!(!sent.headers.contains_key("authorization"));
        }
    }

    #[test]
    fn what_may_be_secret_in_a_folder_goes_only_to_its_server() {
        let gives = |base: &str, header: &str| {
            format!("{base}\nheaders = [{{ name = \"{header}\", value = \"hunter2\" }}]")
        };
        let base = "base_url = \"https://api.test/v1\"";
        let is_stopped = |address: &str, outer: &str, inner: &str| {
            let sent = draft(address).outgoing_in(given(outer, inner));
            match sent.map(|_| ()) {
                Err(DraftProblem::CredentialElsewhere { name, file }) => {
                    assert!(file.ends_with("_folder.toml"));
                    assert!(!name.is_empty());
                    true
                }
                Ok(()) => false,
                other => panic!("{other:?}"),
            }
        };
        for header in ["Authorization", "Cookie", "X-Api-Key", "X-Auth"] {
            let outer = gives(base, header);
            for address in [
                "/x",
                "https://api.test/other",
                "HTTPS://API.test:443/",
                // A `\\` ends the server's name, as a `/` does.
                "https://api.test\\@other.test/",
            ] {
                assert!(!is_stopped(address, &outer, ""), "{header}, {address}");
            }
            for address in [
                "http://api.test/v1/x",
                "https://api.test:8443/v1/x",
                "https://api.test.evil.example/v1/x",
                "https://other.test/?https://api.test/v1",
            ] {
                assert!(is_stopped(address, &outer, ""), "{header}, {address}");
            }
            // A folder in it that is of another server does not take it there.
            let elsewhere = "base_url = \"https://other.test\"";
            assert!(is_stopped("/x", &outer, elsewhere), "{header}");
            assert!(!is_stopped("https://api.test/x", &outer, elsewhere));
            // One that does not say where it may go.
            assert!(is_stopped("https://api.test/x", &gives("", header), ""));
        }
        // The `Host` says which of the servers that are there it is for.
        let to_host = |host: &str, outer: &str, inner: &str| {
            let mut sent = draft("https://api.test/x");
            sent.headers = vec![Row::new("host", host)];
            sent.headers.retain(|_| !host.is_empty());
            let sent = sent.outgoing_in(given(outer, inner));
            match sent.map(|_| ()) {
                Err(DraftProblem::CredentialElsewhere { .. }) => true,
                Ok(()) => false,
                other => panic!("{other:?}"),
            }
        };
        let outer = gives(base, "X-Api-Key");
        for host in ["api.test", "API.test", "api.test:443"] {
            assert!(!to_host(host, &outer, ""), "{host}");
        }
        for host in [
            "other.test",
            "api.test:8443",
            "api.test@other.test",
            "api.test.",
        ] {
            assert!(to_host(host, &outer, ""), "{host}");
        }
        let host = "{ name = \"Host\", value = \"other.test\" }";
        let inner = format!("headers = [{host}]");
        assert!(to_host("", &outer, &inner), "another folder's");
        assert!(!to_host("api.test", &outer, &inner));
        // Who gives the credential can say that it is for another one of the same place.
        let own = outer.replace("headers = [", &format!("headers = [{host}, "));
        assert!(!to_host("", &own, ""));
        assert!(to_host("third.test", &own, ""));

        let plain = gives(base, "X-Team");
        assert!(!to_host("other.test", &plain, ""));
        assert!(!is_stopped("https://other.test/", &plain, ""));

        // The request's own goes where the person says, and takes the place of the folder's.
        let mut own = draft("https://other.test/");
        own.headers = vec![Row::new("authorization", "mine")];
        let (sent, _) = own
            .outgoing_in(given(&gives(base, "Authorization"), ""))
            .unwrap();
        assert_eq!(sent.headers["authorization"], "mine");
        own.headers = vec![off("Authorization", "")];
        assert!(
            own.outgoing_in(given(&gives(base, "Authorization"), ""))
                .is_ok()
        );
    }

    #[test]
    fn a_body_can_say_that_it_has_no_variables() {
        let mut draft = with_body(Body::Text, "{{ this }}");
        assert_eq!(refused(&draft), DraftProblem::Mistyped);
        if let Some(Body::Text(Content::Text { variables, .. })) = &mut draft.body {
            *variables = false;
        }
        assert_eq!(draft.outgoing().unwrap().body.read(), b"{{ this }}");
    }

    #[test]
    fn a_file_that_is_not_there_is_named_before_anything_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let there = dir.path().join("there.bin").display().to_string();
        let gone = dir.path().join("gone.bin").display().to_string();
        std::fs::write(&there, [0, 1, 2]).unwrap();
        let part = |file: &str| Part {
            name: "f".into(),
            value: None,
            file: Some(file.into()),
            content_type: None,
            enabled: true,
            description: None,
        };
        let of = |file: &str| {
            let file = || file.to_owned();
            [
                Body::File { file: file() },
                Body::Json(Content::File { file: file() }),
                Body::Multipart {
                    parts: vec![part(&there), part(&file())],
                },
            ]
            .map(|body| Draft {
                body: Some(body),
                ..draft("http://a")
            })
        };
        for (sent, said) in of(&there).iter().zip([None, Some("application/json")]) {
            let sent = sent.outgoing().unwrap();
            assert_eq!(sent.body.read(), [0, 1, 2]);
            let says = sent
                .headers
                .get("content-type")
                .map(|v| v.to_str().unwrap());
            assert_eq!(says, said);
        }
        for (name, problem) in [
            (gone.as_str(), BodyFileProblem::NotThere),
            ("there.bin", BodyFileProblem::NotWhole),
            ("", BodyFileProblem::NoName),
        ] {
            for draft in of(name) {
                let file = name.to_owned();
                let problem = problem.clone();
                assert_eq!(refused(&draft), DraftProblem::BodyFile { file, problem });
            }
        }
        // What is looked at first is what says nothing of the disk.
        let mut elsewhere = of(&gone);
        elsewhere[0].address = "http://{{host}}".into();
        let name = "host".to_owned();
        assert_eq!(refused(&elsewhere[0]), DraftProblem::Variable { name });
        for draft in of("{{file}}") {
            let name = "file".to_owned();
            assert_eq!(refused(&draft), DraftProblem::Variable { name });
        }
    }

    #[test]
    fn a_body_in_parts_says_what_separates_them_once() {
        let part = Part {
            name: "a".into(),
            value: Some("1".into()),
            file: None,
            content_type: None,
            enabled: true,
            description: None,
        };
        let mut draft = draft("http://a");
        draft.body = Some(Body::Multipart { parts: vec![part] });
        for headers in [
            vec![],
            vec![Row::new("content-type", "multipart/form-data")],
        ] {
            draft.headers = headers;
            let sent = draft.outgoing().unwrap();
            let types: Vec<_> = sent.headers.get_all("content-type").iter().collect();
            assert_eq!(types.len(), 1);
            let boundary = types[0]
                .to_str()
                .unwrap()
                .split_once("; boundary=")
                .unwrap();
            let body = String::from_utf8(sent.body.read()).unwrap();
            assert!(body.starts_with(&format!("--{}\r\n", boundary.1)), "{body}");
        }
        draft.headers = vec![Row::new("Content-Type", "application/json")];
        assert_eq!(refused(&draft), DraftProblem::TypeOfParts);
        draft.body = Some(Body::Multipart { parts: vec![] });
        let sent = draft.outgoing().unwrap();
        assert_eq!(sent.headers["content-type"], "application/json");
    }

    #[test]
    fn what_a_draft_holds_is_not_shown_to_debug() {
        let mut draft = draft("http://a/hunter2");
        draft.headers = vec![Row::new("Authorization", "hunter2")];
        assert!(!format!("{draft:?}").contains("hunter2"));
    }

    /// The page reads the same file, and shows these rows for these addresses
    /// (`apps/desktop/scripts/address.test.mjs`).
    #[test]
    fn what_is_sent_is_what_the_rows_of_the_address_say() {
        #[derive(serde::Deserialize)]
        struct Case {
            typed: String,
            query: Vec<(String, Option<String>)>,
            #[serde(default)]
            path: BTreeMap<String, String>,
            /// The address as the page writes it when every row is written again.
            written: String,
            /// The path and the query, as they go.
            sent: String,
        }
        let cases = include_str!("../../tests/fixtures/addresses.json");
        let cases: Vec<Case> = serde_json::from_str(cases).unwrap();
        assert!(cases.len() > 15);
        for case in cases {
            // As its file has them: apart.
            let row = |(name, value): &(String, Option<String>)| Row {
                value: value.clone(),
                ..Row::new(name, "")
            };
            let mut rows: Vec<Row> = case.query.iter().map(row).collect();
            rows.push(Row {
                enabled: false,
                ..Row::new("off", "1")
            });
            assert_eq!(address_with(&case.typed, &rows), case.written);
            for (address, exact) in [(&case.typed, true), (&case.written, false)] {
                let mut draft = draft(address);
                draft.path = case.path.clone();
                let sent = draft.outgoing().unwrap().target;
                if exact {
                    assert_eq!(sent, case.sent.as_str(), "{address}");
                }
                // Read as servers do, which take `name` for `name=`.
                let query = sent.query().unwrap_or_default();
                let read: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
                    .into_owned()
                    .collect();
                let rows: Vec<(String, String)> = case
                    .query
                    .iter()
                    .map(|(name, value)| (name.clone(), value.clone().unwrap_or_default()))
                    .collect();
                assert_eq!(read, rows, "{address}");
            }
        }
    }
}
