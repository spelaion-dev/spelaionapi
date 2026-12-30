//! What is kept of a send, without its secrets: the ones that it was sent with, wherever they come
//! back, and what may be one in what the server says. Only what is made here goes to the store.
//! Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use spelaion_files::FileOf;

use crate::body::Body as AnswerBody;
use crate::collections::{
    Auth, Body, Content, Part, Row, around_variables, encoded_in_path, has_made_up, has_mistyped,
    replaced, variable_names,
};
use crate::environments::{Unsent, Values};
use crate::folders::id_in_team;
use crate::known_secrets::{HIDDEN, KnownSecrets, MOST_PLACES};
use crate::secrets::{Hiding, is_secret_name};
use crate::send::{
    DraftProblem, Head, Hop, NotFollowed, SendError, SendState, SentSecrets, Timings, Way, Whole,
    secrets_of,
};

/// What is kept of a body, in bytes.
pub(super) const MOST_BODY: usize = 256 * 1024;
/// Read past that and dropped: what has only the shape of a secret may not have it when the end
/// cuts it.
const PAST_IT: usize = 32 * 1024;
/// The most that a request may take, as it is written.
const MOST_REQUEST: usize = 1024 * 1024;

/// A request, without what may be secret.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptRequest {
    pub method: String,
    /// As it was typed, with its query.
    pub address: String,
    pub path: BTreeMap<String, String>,
    pub headers: Vec<Row>,
    /// `None`: its folder's.
    pub auth: Option<Auth>,
    pub body: Option<Body>,
    /// Whether it said that redirects are followed. `None`: what its folder says.
    #[serde(default)]
    pub follow_redirects: Option<bool>,
    /// What it had and is not here, by its name.
    pub missing: Vec<String>,
    /// Whether it had a body that is not here: it was too big, or gave its place to newer ones.
    pub without_body: bool,
}

impl KeptRequest {
    /// Every text that a person wrote.
    fn each_text(&mut self, change: &mut dyn FnMut(&mut String)) {
        fn row(row: &mut Row, change: &mut dyn FnMut(&mut String)) {
            let Row {
                name,
                value,
                description,
                enabled: _,
            } = row;
            change(name);
            value.iter_mut().for_each(&mut *change);
            description.iter_mut().for_each(change);
        }
        fn content(content: &mut Content, change: &mut dyn FnMut(&mut String)) {
            match content {
                Content::Text { text, variables: _ } => change(text),
                Content::File { file } => change(file),
            }
        }
        let Self {
            method,
            address,
            path,
            headers,
            auth,
            body,
            follow_redirects: _,
            missing: _,
            without_body: _,
        } = self;
        change(method);
        change(address);
        *path = std::mem::take(path)
            .into_iter()
            .map(|(mut name, mut value)| {
                change(&mut name);
                change(&mut value);
                (name, value)
            })
            .collect();
        for header in headers {
            row(header, change);
        }
        match auth {
            None | Some(Auth::None) => {}
            Some(Auth::Basic { username, password }) => {
                change(username);
                change(password);
            }
            Some(Auth::Bearer { token }) => change(token),
            Some(Auth::ApiKey {
                name,
                value,
                place: _,
            }) => {
                change(name);
                change(value);
            }
        }
        match body {
            None => {}
            Some(Body::Json(text) | Body::Xml(text) | Body::Text(text)) => content(text, change),
            Some(Body::Form { fields }) => {
                for field in fields {
                    row(field, change);
                }
            }
            Some(Body::Multipart { parts }) => {
                for part in parts {
                    let Part {
                        name,
                        value,
                        file,
                        content_type,
                        description,
                        enabled: _,
                    } = part;
                    change(name);
                    for text in [value, file, content_type, description] {
                        text.iter_mut().for_each(&mut *change);
                    }
                }
            }
            Some(Body::File { file }) => change(file),
        }
    }
}

/// A send that is on its way, as the history will have it, with what must not be there.
pub struct Trace {
    pub(super) at: i64,
    pub(super) request_id: Option<String>,
    pub(super) folder: Option<String>,
    /// Its name.
    pub(super) environment: Option<String>,
    /// Whether its server was not verified. Known once it is sent.
    pub(super) unverified: bool,
    /// The address after its folder's `base_url`, for the list.
    pub(super) address: String,
    pub(super) request: KeptRequest,
    known: KnownSecrets,
    /// The ones that only the send knows, once they are sent.
    secrets: SentSecrets,
}

/// It has the secrets that were sent.
impl fmt::Debug for Trace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Trace").finish_non_exhaustive()
    }
}

impl Trace {
    pub(crate) fn of(unsent: &Unsent, values: &Values) -> Result<Self, DraftProblem> {
        let Unsent {
            draft,
            given,
            environment,
            request,
            proxy: _,
            trusted: _,
        } = unsent;
        let whole = draft.whole(given.clone(), |value| values.has_secret_in(value))?;
        let mut known = values.known();

        let mut hiding = Hiding::new("");
        let mut address = whole.address();
        address = hiding.address(&address);
        let mut kept = KeptRequest {
            method: draft.method.clone(),
            address: hiding.address(&draft.address),
            path: draft.path.clone(),
            headers: draft.headers.clone(),
            auth: draft.auth.clone(),
            body: draft.body.clone(),
            follow_redirects: draft.options.follow_redirects,
            missing: Vec::new(),
            without_body: false,
        };
        add_what_is_sent(&mut known, &kept, &whole, values);
        kept.path = std::mem::take(&mut kept.path)
            .into_iter()
            .map(|(name, value)| (hiding.name(&name, &name), hiding.value(&name, &value)))
            .collect();
        hiding.rows(&mut kept.headers);
        if let Some(auth) = &mut kept.auth {
            hiding.auth(auth);
        }
        if let Some(body) = &mut kept.body {
            hiding.body(body);
        }
        for written in hiding.taken() {
            known.add_written("", written);
        }
        let replace = |value: &str| Ok(replaced(value, |name| values.get(name))?);
        for (name, secret) in secrets_of(&whole.given.auth, replace)? {
            known.add(&name, &secret);
        }
        for (name, value) in &draft.path {
            if is_secret_name(name)
                && whole.address().contains(&format!("{{{name}}}"))
                && !known.is_all_of(&encoded_in_path(&replace(value)?))
            {
                known.hide_path();
            }
        }

        let mut missing = hiding.hidden;
        let mut out_of = |text: &str| {
            let mut out = |text: &str| {
                let (told, names) = known.out_of_written(text);
                missing.extend(names.into_iter().filter(|name| !name.is_empty()));
                told
            };
            // The name of a variable can be the secret that it has, and is none.
            let is_variable = |name: &&str| values.get(name).is_some();
            let has_others = has_mistyped(text) || has_made_up(text);
            if !has_others && variable_names(text).iter().all(is_variable) {
                around_variables(text, out)
            } else {
                out(text)
            }
        };
        kept.each_text(&mut |text| *text = out_of(text));
        let address = out_of(&address);
        let mut once = Vec::new();
        for name in missing {
            let name = known.out_of_written(&name).0;
            if !once.contains(&name) {
                once.push(name);
            }
        }
        kept.missing = once;
        let size = serde_json::to_string(&kept).map_or(usize::MAX, |text| text.len());
        if size > MOST_REQUEST {
            kept.body = None;
            kept.without_body = true;
        }
        let beside = given.as_ref().and_then(|given| given.beside());
        Ok(Self {
            at: now(),
            request_id: request.saved().map(|request| request.id.clone()),
            folder: beside.map(|beside| match (beside.of, beside.apis.parent()) {
                (FileOf::Team, Some(team)) => id_in_team(team, &beside.folder),
                (FileOf::Team | FileOf::Person, _) => beside.folder.clone(),
            }),
            environment: environment.as_ref().map(|own| {
                let name = own.says.name.clone();
                name.unwrap_or_else(|| own.id.clone())
            }),
            unverified: false,
            address,
            request: kept,
            known,
            secrets: SentSecrets::default(),
        })
    }

    pub(crate) fn known(&self) -> &KnownSecrets {
        &self.known
    }

    /// The person may have taken a while to say yes to it.
    pub(crate) fn sent_now(self, unverified: bool, secrets: SentSecrets) -> Self {
        Self {
            secrets,
            at: now(),
            unverified,
            ..self
        }
    }

    /// `secret`, called `name`, is looked for in what comes back too.
    pub(crate) fn also_hides(&mut self, name: &str, secret: &str) {
        self.known.add(name, secret);
    }

    /// How it ended, without its secrets. `None` when it has not.
    pub(super) fn end(&self, state: &SendState, responses: bool) -> Option<(End, KeptBody)> {
        let mut known = self.known.clone();
        self.secrets.add_to(&mut known);
        // The code of a redirect that was not followed: its body usually has the address too.
        if let SendState::Done(answer) = state
            && (300..400).contains(&answer.head.status)
        {
            for (_, address) in answer
                .head
                .headers
                .iter()
                .filter(|(name, _)| is_location(name))
            {
                let after = address
                    .split_once(['?', '#'])
                    .map_or("", |(_, after)| after);
                for (_, value) in
                    url::form_urlencoded::parse(after.replace(['?', '#'], "&").as_bytes())
                {
                    known.add_written("", &value);
                }
            }
        }
        // In no more places of all that came than of one text.
        let left = Cell::new(MOST_PLACES);
        let out_of = |text: &str, is_cut: bool| {
            let mut now = left.get();
            let told = known.out_of_one(text, is_cut, &mut now);
            left.set(now);
            told
        };
        let out = |text: &str| out_of(text, false);
        // One that is too short to be looked for may be anywhere in what came back.
        let can_tell = known.can_be_found();
        // An address is what a server said.
        let hops_of = |hops: &[Hop]| -> Vec<Hop> {
            if !(responses && can_tell) {
                return Vec::new();
            }
            let without = |hop: &Hop| Hop {
                address: out(&without_query(&hop.address)),
                method: out(&hop.method),
                ..hop.clone()
            };
            hops.iter().map(without).collect()
        };
        let way_of = |way: &Option<Way>| {
            let mut way = way.clone();
            if let Some(way) = &mut way {
                way.each_text(&mut |text| *text = out(text));
            }
            way
        };
        Some(match state {
            SendState::Preparing
            | SendState::Connecting { .. }
            | SendState::Asking(_)
            | SendState::Waiting
            | SendState::Downloading { .. } => return None,
            SendState::Cancelled => (End::Cancelled, KeptBody::none(BodyKept::Whole)),
            SendState::Failed(failure) => {
                let mut error = failure.error.clone();
                error.problem.each_text(&mut |text| {
                    *text = if can_tell { out(text) } else { String::new() };
                });
                let end = End::Failed {
                    error,
                    timings: failure.timings,
                    hops: hops_of(&failure.hops),
                    way: way_of(&failure.way),
                };
                (end, KeptBody::none(BodyKept::Whole))
            }
            SendState::Done(answer) => {
                let body = if !responses {
                    KeptBody::none(BodyKept::TurnedOff)
                } else if !can_tell {
                    KeptBody::none(BodyKept::MayHaveSecret)
                } else {
                    body_without(out_of, &answer.body)
                };
                let mut head = (*answer.head).clone();
                if !(responses && can_tell) {
                    head.reason = String::new();
                    head.headers = Vec::new();
                }
                head.reason = out(&head.reason);
                let mut hiding = Hiding::new(HIDDEN);
                for (name, value) in &mut head.headers {
                    if is_location(name) {
                        *value = without_query(value);
                    }
                    let value_now = hiding.value(name, &out(value));
                    *value = out(&value_now);
                    *name = out(&hiding.name(name, name));
                }
                let end = End::Done {
                    head,
                    received: answer.received,
                    timings: answer.timings,
                    hops: hops_of(&answer.hops),
                    not_followed: answer.not_followed,
                    way: way_of(&answer.way),
                };
                (end, body)
            }
        })
    }
}

/// In the place of what the variable number `at` is worth. No address, header nor body reads it in
/// another way, nor takes it for the name of a secret.
fn word(at: usize) -> String {
    format!("zz{at}variablezz")
}

static WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("zz([0-9]+)variablezz").expect("a regular expression"));

/// Adds to what is `known` what may be secret in `written` as the server is sent it: with what its
/// folders give, which is not in the request, and with what its variables are worth. A place such
/// as `X-Api-Key` says that one is a secret, whatever it is called. The ones that are secrets are
/// known already.
fn add_what_is_sent(
    known: &mut KnownSecrets,
    written: &KeptRequest,
    whole: &Whole,
    values: &Values,
) {
    let written = KeptRequest {
        address: whole.address(),
        headers: whole.given.headers.clone(),
        auth: Some(whole.given.auth.clone()),
        ..written.clone()
    };
    let with = |worth: &dyn Fn(&str) -> Option<String>| {
        let mut sent = written.clone();
        sent.each_text(&mut |text| {
            if let Ok(now) = replaced(text, worth) {
                *text = now;
            }
        });
        sent
    };
    let left = |name: &str| format!("{{{{{name}}}}}");

    let sent = with(&|name| Some(values.text(name).unwrap_or_else(|| left(name))));
    let mut hiding = Hiding::new("");
    hiding.address(&sent.address);
    // After the server they go encoded: a `&` that one has ends nothing there.
    let encoded = |name: &str| {
        let text = values.text(name).map(|text| encoded_in_path(&text));
        Some(text.unwrap_or_else(|| left(name)))
    };
    if let Ok(address) = replaced(&whole.address(), encoded) {
        hiding.address(&address);
    }
    look_after_the_address(&mut hiding, sent);
    for written in hiding.taken() {
        known.add_written("", written);
    }

    // What one is worth can hide where it is: with a `/` in it, `postgres://ana:{{password}}@a.test`
    // reads as an address with no user. So they are looked for with a word in its place too, as
    // what is seen before a send is.
    let texts: Vec<(&str, &str)> = values.texts().collect();
    if texts.is_empty() {
        return;
    }
    let sent = with(&|name| {
        let at = texts.iter().position(|(own, _)| *own == name);
        Some(at.map_or_else(|| left(name), word))
    });
    let worth = |text: &str| {
        let one = |found: &Captures<'_>| {
            let text = found[1].parse().ok().and_then(|at: usize| texts.get(at));
            text.map_or_else(|| found[0].to_owned(), |(_, text)| (*text).to_owned())
        };
        WORDS.replace_all(text, one).into_owned()
    };
    let mut hiding = Hiding::new("");
    hiding.address(&sent.address);
    look_after_the_address(&mut hiding, sent);
    for written in hiding.taken() {
        known.add_written_with(written, worth);
    }
}

/// Looks with `hiding` in all that `sent` has after its address.
fn look_after_the_address(hiding: &mut Hiding, mut sent: KeptRequest) {
    for (name, value) in &sent.path {
        hiding.value(name, value);
    }
    hiding.rows(&mut sent.headers);
    if let Some(auth) = &mut sent.auth {
        hiding.auth(auth);
    }
    if let Some(body) = &mut sent.body {
        hiding.body(body);
    }
}

/// What is kept of `body`, without what is `known`.
fn body_without(out_of: impl Fn(&str, bool) -> String, body: &AnswerBody) -> KeptBody {
    let Ok(mut bytes) = body.bytes(0, MOST_BODY + PAST_IT) else {
        return KeptBody::none(BodyKept::NotText);
    };
    let is_cut = body.len() > bytes.len() as u64;
    // The end can be in the middle of a character.
    if let Err(error) = std::str::from_utf8(&bytes)
        && is_cut
        && error.error_len().is_none()
    {
        bytes.truncate(error.valid_up_to());
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return KeptBody::none(BodyKept::NotText);
    };
    // Other encodings have them, and nothing would be found there.
    if text.contains('\0') {
        return KeptBody::none(BodyKept::NotText);
    }
    let mut told = Hiding::new(HIDDEN).whole_body(&out_of(&text, is_cut));
    let mut most = MOST_BODY;
    if is_cut {
        most = most.min(told.len().saturating_sub(PAST_IT));
    }
    let is_all = !is_cut && told.len() <= most;
    while !told.is_char_boundary(most.min(told.len())) {
        most -= 1;
    }
    told.truncate(most);
    KeptBody {
        text: Some(told),
        kept: if is_all {
            BodyKept::Whole
        } else {
            BodyKept::Start
        },
    }
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    })
}

fn is_location(name: &str) -> bool {
    name.eq_ignore_ascii_case("location")
}

/// An address that a server said, without what is in its query or after its `#`: a code that
/// gives a session has any name there.
fn without_query(address: &str) -> String {
    let end = address.find(['?', '#']).unwrap_or(address.len());
    let (path, after) = address.split_at(end);
    let path = Hiding::new(HIDDEN).address(path);
    match after.get(..1) {
        Some(sign) if after.len() > 1 => format!("{path}{sign}{HIDDEN}"),
        Some(_) | None => path,
    }
}

/// How a send ended.
#[derive(Serialize, Deserialize)]
pub(super) enum End {
    Done {
        head: Head,
        received: u64,
        timings: Timings,
        #[serde(default)]
        hops: Vec<Hop>,
        #[serde(default)]
        not_followed: Option<NotFollowed>,
        /// `None` also in what was kept before it was told.
        #[serde(default)]
        way: Option<Way>,
    },
    Failed {
        error: SendError,
        timings: Timings,
        #[serde(default)]
        hops: Vec<Hop>,
        #[serde(default)]
        way: Option<Way>,
    },
    Cancelled,
}

pub(super) struct KeptBody {
    pub text: Option<String>,
    pub kept: BodyKept,
}

impl KeptBody {
    fn none(kept: BodyKept) -> Self {
        Self { text: None, kept }
    }
}

/// How much is kept of an answer's body, or why there is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyKept {
    Whole,
    /// It is a long one.
    Start,
    /// A picture, or another file: a secret could not be found in it.
    NotText,
    /// The person said so. Nor are its headers.
    TurnedOff,
    /// It was sent with a secret that is too short to be found there. Nor are its headers.
    MayHaveSecret,
    /// It gave its place to newer ones.
    MadeRoom,
}
