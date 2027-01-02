//! What would be sent, before it is: its address, its headers with who gives each one, and its
//! body, with the variables replaced. It is made as a send makes it, by the same code. Seeing it
//! sends nothing, reads no secret of an environment and runs no program: a word is in the place of
//! each secret from the start, and then the name of its variable in the place of the word. Where the
//! cookies are kept (ADR-018), the app opens them with their key, and only their names are shown.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;

use spelaion_files::secret_reading::SecretSources;

use super::preparing::{NotSent, Unsent, check_hosts};
use super::secret_values::{Values, values_without_secrets};
use super::send_guard::{self, Why};
use crate::collections::{Auth, Body, GraphQl, GraphQlDocument, Row, variable_names};
use crate::graphql::IN_A_FILE;
use crate::made_up::MadeUp;
use crate::secrets::{Hiding, is_secret_name};
use crate::send::{BodyShown, Client, Draft, For, HeaderFrom, Made, Uses, Whole, up_to_path};

/// In the place of what may be a secret and is written in the request.
const HIDDEN: &str = "zzhiddenzz";

/// In the place of what is made up when it is sent, as `{{$guid}}`: a variable that is worth its
/// own name, so that what may be a secret is looked for around it as around any other.
const MADE_UP: &str = "zzmadeupzz";

/// In the place of what is only known when it is sent, as a signature.
const WHEN_SENT: &str = "zzwhensentzz";

/// What a request would be sent as. It has no secret, nor what may be one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub method: String,
    /// The whole of it.
    pub address: Vec<Piece>,
    /// As HTTP/1.1 has them, in their order. By HTTP/2 the names go in lower case.
    pub headers: Vec<HeaderShown>,
    pub body: Vec<BodyPiece>,
    /// What its environment asks before it goes. `None`: nothing.
    pub asks: Option<AsksFirst>,
}

/// What a guarded environment asks before a send, as far as it is known without sending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AsksFirst {
    /// As the question says it.
    Always { why: Why, to: String },
    /// Only if the file of its GraphQL document, which is not opened here, has a mutation.
    IfMutation,
}

/// A piece of a text that is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// What this variable is worth: a secret, or what may be one.
    Variable(String),
    /// What may be a secret, written in the request or in its folders.
    Hidden,
    /// It is only known when it is sent.
    WhenSent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderShown {
    pub name: String,
    /// `Basic base64(user:password)` is sent encoded.
    pub value: Vec<Piece>,
    pub from: HeaderFrom,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyPiece {
    Of(Piece),
    /// What this file has.
    File {
        path: PathBuf,
        /// In bytes. `None`: it is in another machine, which was not asked.
        len: Option<u64>,
    },
}

/// In the place of what the variable number `at` is worth. No address, header nor body writes a
/// word such as this one in another way.
fn word(at: usize) -> String {
    format!("zz{at}variablezz")
}

/// The variables of a request, each with its word.
struct Words {
    names: Vec<String>,
    /// What separates the parts of the body: another one in each send.
    boundary: Option<String>,
    /// Whether the address would have what is in a file, which is not opened.
    has_document_in_file: bool,
}

impl Words {
    fn of(&self, name: &str) -> String {
        let at = self.names.iter().position(|own| own == name);
        at.map_or_else(|| HIDDEN.to_owned(), word)
    }

    /// The word of each variable and of what is made up, how it is while something looks for
    /// secrets around it, and what it is shown as. It is as variables are written in a request,
    /// `{{name}}`, which are left.
    fn marks(&self) -> impl Iterator<Item = (String, String, Piece)> {
        let one = |(at, name): (usize, &String)| (word(at), Piece::Variable(name.clone()));
        let names = self.names.iter().enumerate().map(one);
        let all = names.chain([(MADE_UP.to_owned(), Piece::WhenSent)]);
        all.map(|(word, shown)| (word.clone(), format!("{{{{{word}}}}}"), shown))
    }

    fn marked(&self, text: &str) -> String {
        let mark =
            |text: String, (word, mark, _): (String, String, Piece)| text.replace(&word, &mark);
        self.marks().fold(text.to_owned(), mark)
    }

    fn unmarked(&self, text: &str) -> String {
        let unmark =
            |text: String, (word, mark, _): (String, String, Piece)| text.replace(&mark, &word);
        self.marks().fold(text.to_owned(), unmark)
    }

    /// `text`, once `hide` took out of it what may be secret. It sees the variables as marks.
    fn pieces(&self, text: &str, hide: impl FnOnce(&str) -> String) -> Vec<Piece> {
        let mut text = text.to_owned();
        let mut marks = vec![
            (HIDDEN.to_owned(), Piece::Hidden),
            (WHEN_SENT.to_owned(), Piece::WhenSent),
        ];
        if let Some(boundary) = &self.boundary {
            marks.push((boundary.clone(), Piece::WhenSent));
        }
        if self.has_document_in_file {
            marks.push((IN_A_FILE.to_owned(), Piece::WhenSent));
        }
        for (word, mark, shown) in self.marks() {
            if text.contains(&word) {
                text = text.replace(&word, &mark);
                marks.push((mark, shown));
            }
        }
        let text = hide(&text);
        // Where each mark is next: a long text can have thousands of one, and none of another.
        let next = |mark: &str, from: usize| text[from..].find(mark).map(|at| from + at);
        let mut places: Vec<Option<usize>> = marks.iter().map(|(mark, _)| next(mark, 0)).collect();
        let mut pieces = Vec::new();
        let mut from = 0;
        while let Some((at, which)) = (places.iter().enumerate())
            .filter_map(|(which, at)| Some(((*at)?, which)))
            .min()
        {
            let (mark, piece) = &marks[which];
            if at > from {
                pieces.push(Piece::Text(text[from..at].to_owned()));
            }
            pieces.push(piece.clone());
            from = at + mark.len();
            for ((mark, _), place) in marks.iter().zip(&mut places) {
                if place.is_some_and(|at| at < from) {
                    *place = next(mark, from);
                }
            }
        }
        if from < text.len() {
            pieces.push(Piece::Text(text[from..].to_owned()));
        }
        pieces
    }
}

impl Unsent {
    /// What it would be sent as, or why it would not be. The files of its body are neither opened
    /// nor copied, and another machine is asked for nothing. `client` says which cookies would go
    /// with it.
    pub fn preview(mut self, client: &Client, sources: &SecretSources) -> Result<Preview, NotSent> {
        let way = self.vetted(sources, For::Seeing)?;
        if let Some(environment) = &self.environment {
            way.check(environment, sources)?;
        }
        // As a send does, once what is trusted was looked at: what stops it can be in what is made
        // up. This one is not sent, and what the next one will have is not known.
        let made_up = self.made_up(&mut MadeUp::now())?;
        let mut uses = made_up.draft.uses(made_up.given.clone())?;
        if self.environment.is_some()
            && let Some(problem) = uses.wrong.take()
        {
            return Err(problem.into());
        }
        let mut words = Words {
            names: uses.names.clone(),
            boundary: None,
            has_document_in_file: matches!(
                &self.draft.body,
                Some(Body::Graphql(GraphQl {
                    document: GraphQlDocument::File { .. },
                    ..
                }))
            ),
        };
        let values = || match &self.environment {
            None => Ok(Values::default()),
            Some(environment) => {
                values_without_secrets(environment, &uses, sources, |name| words.of(name))
                    .map_err(NotSent::of_a_value)
            }
        };

        // As it is sent, but for its secrets: what stops a send is found out here.
        let known = values()?;
        if self.environment.is_some() {
            send_guard::check_places(&made_up.draft, &uses, &known)?;
        }
        let sent = (made_up.draft).outgoing_with(made_up.given.clone(), &known, For::Seeing)?;
        if let Some(environment) = &self.environment {
            check_hosts(environment, &known, &sent.outgoing, sources)?;
        }
        let asks = self.environment.as_ref().and_then(|environment| {
            // The same that a send looks at.
            let asks = send_guard::asks_of(environment);
            match send_guard::why_to_ask(asks, &sent.outgoing) {
                Some(why) => Some(AsksFirst::Always {
                    why,
                    to: sent.outgoing.to(),
                }),
                None => (asks.before_changes && words.has_document_in_file)
                    .then_some(AsksFirst::IfMutation),
            }
        });
        let environment = self.environment.as_ref().map(|own| own.key());
        // The ones that were kept would go too. Of what is read for them, nothing is told.
        client.open_cookies(&environment);
        let cookies = client.cookies_for(&environment, &sent.outgoing);

        // And with nothing that may be a secret either, nor what was made up.
        let shown = self.made_up(&mut MadeUp::as_variable(MADE_UP))?;
        let whole = shown.draft.whole(shown.given.clone(), |_| false)?;
        let told = told(&made_up.draft, &whole, &uses, values()?, &words).and(MADE_UP, MADE_UP);
        let (draft, whole) = without_secrets(&shown.draft, whole, &told, &words);
        let auth = whole.given.auth.clone();
        let made = draft.made(whole, &told, For::Seeing)?;

        words.boundary = boundary_of(&draft, &made);
        let is_made_up = made_up.draft.body != self.draft.body;
        let length =
            length_of(&sent, &known, is_made_up).map(|length| match words.has_document_in_file {
                // It is written in a JSON, where a line or a quote takes more.
                true => Piece::WhenSent,
                false => length,
            });
        let headers = headers(&made, &words, &auth, &told, cookies, length);
        let address = made.outgoing.address();
        let address = words.pieces(&address, |text| Hiding::new(HIDDEN).address(text));
        Ok(Preview {
            method: made.outgoing.method().to_owned(),
            address,
            headers,
            body: body(&draft, &made, &words),
            asks,
        })
    }
}

/// The values of a send as they can be told: with a word for what may be secret too, by the
/// variable's name, by its shape or by what it is used for.
fn told(draft: &Draft, whole: &Whole, uses: &Uses, values: Values, words: &Words) -> Values {
    let mut hidden: BTreeSet<String> = values.may_be_secret().cloned().collect();
    hidden.extend(used_as_secrets(draft, whole));
    // The name of a file has to be the one that is opened.
    for name in &uses.in_files {
        hidden.remove(name);
    }
    // Who a request goes to is told by every question and every problem of a send.
    let mut in_server = BTreeSet::new();
    let is_told = |name: &str, in_server: &BTreeSet<String>| {
        !hidden.contains(name) || in_server.contains(name)
    };
    while let Some(name) = draft.unknown_in_server(uses, |name| {
        values.text(name).filter(|_| is_told(name, &in_server))
    }) {
        if !in_server.insert(name) {
            break;
        }
    }
    values.with(&hidden, |name, text| {
        let word = words.of(name);
        if !in_server.contains(name) {
            return word;
        }
        let server = up_to_path(text);
        let read = text.replace(['\t', '\n', '\r'], "");
        let after = &read[server.len()..];
        match after.chars().next() {
            Some(sign) if !after.trim_matches('/').is_empty() => format!("{server}{sign}{word}"),
            Some(_) | None => server + after,
        }
    })
}

/// The variables that are in the value of something whose name says that it is a secret.
fn used_as_secrets(draft: &Draft, whole: &Whole) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut add = |name: &str, value: Option<&String>| {
        if is_secret_name(name)
            && let Some(value) = value
        {
            found.extend(variable_names(value).into_iter().map(str::to_owned));
        }
    };
    for (name, value) in &draft.path {
        add(name, Some(value));
    }
    let rows = |rows: &[Row], add: &mut dyn FnMut(&str, Option<&String>)| {
        for row in rows {
            add(&row.name, row.value.as_ref());
        }
    };
    rows(&whole.given.headers, &mut add);
    match &draft.body {
        Some(Body::Form { fields }) => rows(fields, &mut add),
        Some(Body::Multipart { parts }) => {
            for part in parts {
                add(&part.name, part.value.as_ref());
            }
        }
        Some(
            Body::Json(_) | Body::Xml(_) | Body::Text(_) | Body::File { .. } | Body::Graphql(_),
        )
        | None => {}
    }
    match &whole.given.auth {
        Auth::None => {}
        Auth::Basic { username, password } => {
            // Some services have their key as the user.
            add(
                "password",
                Some(password)
                    .filter(|own| !own.is_empty())
                    .or(Some(username)),
            );
        }
        Auth::Bearer { token: secret } | Auth::ApiKey { value: secret, .. } => {
            add("token", Some(secret));
        }
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            region: _,
            service: _,
        } => {
            for secret in [access_key, secret_key].into_iter().chain(session_token) {
                add("token", Some(secret));
            }
        }
    }
    found
}

/// What goes together with [`HIDDEN`] in the place of what may be a secret and is written there.
/// Where a credential may go was looked at already, with what it was.
fn without_secrets(
    draft: &Draft,
    mut whole: Whole,
    told: &Values,
    words: &Words,
) -> (Draft, Whole) {
    let mut hiding = Hiding::new(HIDDEN);
    let mut draft = draft.clone();
    for (name, value) in &mut draft.path {
        *value = hiding.value(name, value);
    }
    if let Some(body) = &mut draft.body {
        // With what its variables are worth: what is said by a name that is in one of them is told
        // only before it is written in a JSON or in an address, where it is a text.
        change_query(body, |text| words.marked(&replaced(text, told)));
        hiding.body(body);
        change_query(body, |text| words.unmarked(text));
        if let Body::Graphql(says) = body {
            says.variables = false;
        }
    }
    hiding.rows(&mut whole.given.headers);
    hiding.auth(&mut whole.given.auth);
    whole.given.credentials.clear();
    // One with a user was refused already. `{{users}}ana@b.test` is not one if it is a path.
    let worth = |text: &str| {
        let worth = crate::collections::replaced(text, |name| told.get(name));
        worth.unwrap_or_default()
    };
    let address = hiding.address_worth(&whole.address(), worth);
    (draft, whole.at(address))
}

/// `text` with what each of its variables is worth.
fn replaced(text: &str, told: &Values) -> String {
    let worth = crate::collections::replaced(text, |name| told.get(name));
    // What stops a send was found out already.
    worth.unwrap_or_else(|_| text.to_owned())
}

/// What is written of a query where its variables are replaced, as `change` leaves it.
fn change_query(body: &mut Body, change: impl Fn(&str) -> String) {
    let Body::Graphql(GraphQl {
        document,
        query_variables,
        operation: _,
        variables: true,
    }) = body
    else {
        return;
    };
    match document {
        GraphQlDocument::Query { query } => *query = change(query),
        GraphQlDocument::File { .. } => {}
    }
    if let Some(text) = query_variables {
        *text = change(text);
    }
}

fn boundary_of(draft: &Draft, made: &Made) -> Option<String> {
    let is_in_parts = matches!(draft.body, Some(Body::Multipart { .. }));
    let mut all = made.outgoing.sent_headers();
    let (_, value) = all.find(|(name, _)| is_in_parts && name == "content-type")?;
    let (_, boundary) = value.rsplit_once("boundary=")?;
    Some(boundary.to_owned())
}

/// What the `Content-Length` of a body says. A secret that was not read has no length, nor has what
/// is not made up yet.
fn length_of(sent: &Made, known: &Values, is_made_up: bool) -> Option<Piece> {
    let secrets: Vec<String> = known.secrets();
    let words: Vec<String> = secrets.iter().filter_map(|name| known.get(name)).collect();
    let body = sent.outgoing.body();
    let has_secret = |piece: &BodyShown| match piece {
        BodyShown::Text(text) => words.iter().any(|word| text.contains(word)),
        BodyShown::File { .. } => false,
    };
    let is_not_known = is_made_up || body.shown().iter().any(has_secret);
    match body.len() {
        _ if !body.has_known_len() => Some(Piece::WhenSent),
        // The request says it itself, if it has to.
        0 => None,
        _ if is_not_known => Some(Piece::WhenSent),
        len => Some(Piece::Text(len.to_string())),
    }
}

/// All that go, in the order in which they are written.
fn headers(
    made: &Made,
    words: &Words,
    auth: &Auth,
    told: &Values,
    cookies: Vec<String>,
    length: Option<Piece>,
) -> Vec<HeaderShown> {
    // Several can have one name: each is of who gave it, in their order.
    let mut from: HashMap<String, VecDeque<HeaderFrom>> = HashMap::new();
    for (name, by) in &made.from {
        let own = from.entry(name.to_ascii_lowercase()).or_default();
        own.push_back(by.clone());
    }
    let mut from = |name: &str| {
        let own = from.get_mut(name).and_then(VecDeque::pop_front);
        own.unwrap_or(HeaderFrom::App)
    };
    let shown = |name: &str, value: Vec<Piece>, from: HeaderFrom| HeaderShown {
        name: as_written(name),
        value,
        from,
    };
    // Of several `Host`, the last one is said.
    let host_from = std::iter::repeat_with(|| from("host"))
        .take_while(|by| *by != HeaderFrom::App)
        .last();
    let host = words.pieces(made.outgoing.host(), |text| text.to_owned());
    let mut all = vec![shown("host", host, host_from.unwrap_or(HeaderFrom::App))];
    for (name, value) in made.outgoing.sent_headers() {
        let from = from(&name);
        let value = match (&from, auth) {
            (HeaderFrom::Auth(_), Auth::Basic { username, password }) => {
                let replace =
                    |text: &str| crate::collections::replaced(text, |name| told.get(name));
                let user = replace(username).unwrap_or_default();
                let password = replace(password).unwrap_or_default();
                let value = format!("Basic base64({user}:{password})");
                words.pieces(&value, |text| text.to_owned())
            }
            _ => words.pieces(&value, |text| Hiding::new(HIDDEN).value(&name, text)),
        };
        all.push(shown(&name, value, from));
    }
    for (name, value) in made.outgoing.signed_headers(WHEN_SENT) {
        // The keys that made it have nothing left that may be a secret.
        let value = words.pieces(&value, |text| text.to_owned());
        all.push(shown(&name, value, from(&name)));
    }
    if !cookies.is_empty() {
        let mut value = Vec::new();
        for (at, name) in cookies.iter().enumerate() {
            let sign = if at == 0 { "" } else { "; " };
            value.push(Piece::Text(format!("{sign}{name}=")));
            value.push(Piece::Hidden);
        }
        all.push(shown("cookie", value, HeaderFrom::Cookies));
    }
    if let Some(length) = length {
        all.push(shown("content-length", vec![length], HeaderFrom::App));
    }
    all
}

/// `content-type` as HTTP/1.1 has it: `Content-Type`.
fn as_written(name: &str) -> String {
    let one = |word: &str| {
        let (first, rest) = word.split_at(word.len().min(1));
        first.to_ascii_uppercase() + rest
    };
    name.split('-').map(one).collect::<Vec<_>>().join("-")
}

fn body(draft: &Draft, made: &Made, words: &Words) -> Vec<BodyPiece> {
    // The names of the parts of a body in parts are not next to their values: each was looked at
    // by its name. A query was looked at before it was written in a JSON, where it is one text.
    let was_looked_at = matches!(draft.body, Some(Body::Multipart { .. } | Body::Graphql(_)));
    let hide = |text: &str| match was_looked_at {
        true => text.to_owned(),
        false => Hiding::new(HIDDEN).text(text),
    };
    let one = |piece: BodyShown| match piece {
        BodyShown::Text(text) => (words.pieces(&text, hide).into_iter())
            .map(BodyPiece::Of)
            .collect(),
        BodyShown::File { path, len } => vec![BodyPiece::File { path, len }],
    };
    made.outgoing
        .body()
        .shown()
        .into_iter()
        .flat_map(one)
        .collect()
}
