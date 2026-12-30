//! The sends of the page's tabs. The core sends, and keeps each answer; here each send has the
//! number the page knows it by. The page is told every state whole. What it reads of an answer is
//! in `answers`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaion_files::Secret;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::body::{Body, Events};
use spelaionapi_core::collections::{Auth, BodyFileProblem, Options, PathProblem, Row};
use spelaionapi_core::environments::{
    NotSent, Question, SecretOf, SecretsAsked, Step, TypedSecret, Unsent, Why,
};
use spelaionapi_core::graphql::GraphQlProblem;
use spelaionapi_core::history::Trace;
use spelaionapi_core::paths::Stop;
use spelaionapi_core::personal_folder;
use spelaionapi_core::send::{
    Answer, Arrival, AwsField, Client, ConnectPhase, Draft, DraftProblem, Limit, NotFollowed,
    OutgoingProblem, Phase, RouteAnswer, RouteError, RouteProblem, RouteQuestion, RouteStep, Said,
    SendError, SendProblem, SendState, Sending, TlsProblem, Unreached,
};
use spelaionapi_core::table::{Arranged, Table};
use spelaionapi_desktop_macros::command;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

use crate::answers::{
    AnswerItem, BodyViewItem, HopItem, StreamItem, Text, TimingsItem, blocking, milliseconds,
    text_of,
};
use crate::environments::{EnvironmentItem, unsent};
use crate::error::{CmdResult, CommandError};
use crate::folders::Reviews;
use crate::history::keep;
use crate::proxy::{ProxyProblemItem, WayItem};
use crate::requests::{AuthItem, BodyItem, Requests, ShownItem, TimesItem};

/// The client, and the sends that a tab still has.
#[derive(Default)]
pub struct Sends {
    client: Client,
    open: Mutex<Open>,
}

#[derive(Default)]
struct Open {
    last: u32,
    sends: HashMap<u32, One>,
    /// Of the answers of `sends`.
    filters: HashMap<u32, Made<Body>>,
    tables: HashMap<u32, Made<SeenTable>>,
}

/// A table of an answer, and which of its rows are seen.
#[derive(Clone)]
pub struct SeenTable {
    pub table: Arc<Table>,
    pub arranged: Arc<Arranged>,
}

/// What is made of an answer and takes a while: what a path finds in it, or a table. Letting it
/// go stops it.
struct Made<T> {
    /// Of the last one that was asked for.
    number: u32,
    stop: Stop,
    /// The last one that ended well, with its number.
    last: Option<(u32, T)>,
}

impl<T> Drop for Made<T> {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

impl<T> Made<T> {
    /// Another one is made for `send`, instead of the one that was being made: `stop` stops it.
    fn start(all: &mut HashMap<u32, Self>, send: u32, number: u32, stop: Stop) {
        let last = all.get_mut(&send).and_then(|made| made.last.take());
        let made = Self { number, stop, last };
        all.insert(send, made);
    }

    /// Keeps the one with this number, unless nobody waits for it any more.
    fn end(&mut self, number: u32, one: T) -> CmdResult<()> {
        if self.number != number {
            return Err(CommandError::NoAnswer);
        }
        self.last = Some((number, one));
        Ok(())
    }

    fn numbered(&self, number: u32) -> CmdResult<&T> {
        let last = self.last.as_ref().filter(|(made, _)| *made == number);
        last.map(|(_, one)| one).ok_or(CommandError::NoAnswer)
    }
}

impl Open {
    /// The number of what is going to be made of the answer of `send`.
    fn next_of(&mut self, send: u32) -> CmdResult<u32> {
        // Its tab may be closed by now.
        if !self.sends.contains_key(&send) {
            return Err(CommandError::NoAnswer);
        }
        self.last += 1;
        Ok(self.last)
    }
}

/// Where one of the sends is.
enum One {
    /// It has its number, and what it sends has not come yet.
    New,
    /// Being prepared: letting it go stops it from being sent.
    Working,
    Secrets(Box<SecretsAsked>, Channel<SendStateItem>),
    Question(Box<Question>, Channel<SendStateItem>),
    Sent(Sending),
    /// One of the history, as it ended.
    Past(SendState),
}

impl One {
    fn state(&self) -> Option<SendState> {
        match self {
            Self::Sent(sending) => Some(sending.state()),
            Self::Past(state) => Some(state.clone()),
            Self::New | Self::Working | Self::Secrets(..) | Self::Question(..) => None,
        }
    }
}

/// What there is to read of a send.
pub enum ToRead {
    Answer(Arc<Answer>),
    /// What has come of a stream that has not ended.
    Stream(Events),
}

/// The app opens: the cookies that nobody used for too long go, though nobody looks at them.
pub fn start(app: &AppHandle) {
    let client = app.state::<Sends>().client().clone();
    tauri::async_runtime::spawn_blocking(move || client.forget_old_cookies());
}

impl Sends {
    /// The ones of the app, that keeps the cookies that the person chooses in their folder.
    pub fn of_the_person() -> Self {
        let client = personal_folder()
            .map(|personal| Client::keeping_cookies(&personal, SecretSources::system().keychain));
        Self {
            client: client.unwrap_or_default(),
            open: Mutex::default(),
        }
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    fn open(&self) -> MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The answer of a send that has one, whole.
    pub fn answer(&self, send: u32) -> CmdResult<Arc<Answer>> {
        match self.to_read(send)? {
            ToRead::Answer(answer) => Ok(answer),
            ToRead::Stream(_) => Err(CommandError::NoAnswer),
        }
    }

    pub fn to_read(&self, send: u32) -> CmdResult<ToRead> {
        let state = self.open().sends.get(&send).and_then(One::state);
        match state {
            Some(SendState::Done(answer)) => Ok(ToRead::Answer(answer)),
            Some(SendState::Downloading {
                events: Some(events),
                ..
            }) => Ok(ToRead::Stream(events)),
            Some(
                SendState::Preparing
                | SendState::Connecting { .. }
                | SendState::Asking(_)
                | SendState::Waiting
                | SendState::Downloading { events: None, .. }
                | SendState::Failed(_)
                | SendState::Cancelled,
            )
            | None => Err(CommandError::NoAnswer),
        }
    }

    /// One of the texts of the answer of `send`, also while it comes: what gives it can take a
    /// while.
    pub fn text(
        &self,
        send: u32,
        view: BodyViewItem,
    ) -> CmdResult<impl FnOnce() -> CmdResult<Text> + Send + 'static> {
        let read = self.to_read(send)?;
        let filtered = match view {
            BodyViewItem::Filtered { filter } => {
                let open = self.open();
                let made = open.filters.get(&send).ok_or(CommandError::NoAnswer)?;
                Some(made.numbered(filter)?.clone())
            }
            BodyViewItem::Raw
            | BodyViewItem::Bytes
            | BodyViewItem::Formatted
            | BodyViewItem::Events
            | BodyViewItem::Joined => None,
        };
        Ok(move || text_of(&read, view, filtered))
    }

    /// The same, of one that is a body and not a list of events.
    pub fn body(
        &self,
        send: u32,
        view: BodyViewItem,
    ) -> CmdResult<impl FnOnce() -> CmdResult<Body> + Send + 'static> {
        let text = self.text(send, view)?;
        Ok(move || match text()? {
            Text::Body(body) => Ok(body),
            Text::Events(_) => Err(CommandError::NoAnswer),
        })
    }

    /// Another path is looked for in the answer of `send`: `stop` stops it, and the one before is
    /// stopped. Says its number.
    pub fn filtering(&self, send: u32, stop: Stop) -> CmdResult<u32> {
        let mut open = self.open();
        let number = open.next_of(send)?;
        Made::start(&mut open.filters, send, number, stop);
        Ok(number)
    }

    /// Keeps what the path `number` found, unless nobody waits for it any more.
    pub fn filtered(&self, send: u32, number: u32, body: Body) -> CmdResult<()> {
        let mut open = self.open();
        let made = open.filters.get_mut(&send);
        made.ok_or(CommandError::NoAnswer)?.end(number, body)
    }

    pub fn stop_filter(&self, send: u32) {
        let stopped = self.open().filters.remove(&send);
        drop(stopped);
    }

    /// The same as `filtering`, for a table of the answer of `send`.
    pub fn tabling(&self, send: u32, stop: Stop) -> CmdResult<u32> {
        let mut open = self.open();
        let number = open.next_of(send)?;
        Made::start(&mut open.tables, send, number, stop);
        Ok(number)
    }

    pub fn tabled(&self, send: u32, number: u32, table: SeenTable) -> CmdResult<()> {
        let mut open = self.open();
        let made = open.tables.get_mut(&send);
        made.ok_or(CommandError::NoAnswer)?.end(number, table)
    }

    pub fn table(&self, send: u32, number: u32) -> CmdResult<SeenTable> {
        let open = self.open();
        let made = open.tables.get(&send).ok_or(CommandError::NoAnswer)?;
        made.numbered(number).cloned()
    }

    /// The last table that was made of it, whichever of its rows are seen.
    pub fn any_table(&self, send: u32) -> CmdResult<Arc<Table>> {
        let open = self.open();
        let made = open.tables.get(&send).and_then(|made| made.last.as_ref());
        let (_, seen) = made.ok_or(CommandError::NoAnswer)?;
        Ok(seen.table.clone())
    }

    pub fn stop_table(&self, send: u32) {
        let stopped = self.open().tables.remove(&send);
        drop(stopped);
    }
}

/// What a tab has, as it is typed. It may hold a secret: it has no `Debug`.
#[derive(Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DraftItem {
    pub method: String,
    /// With its query.
    pub address: String,
    /// The value of each `{name}` in the address's path.
    pub path: HashMap<String, String>,
    pub headers: Vec<HeaderRowItem>,
    /// `null`: its folder's.
    pub auth: Option<AuthItem>,
    pub body: BodyItem,
    /// `null`: what its folder says.
    pub follow_redirects: Option<bool>,
    pub times: TimesItem,
    /// The folder it is in or will be in, whose values it takes.
    pub folder: Option<String>,
    /// The saved request it is, as the tab was given it.
    pub saved: Option<ShownItem>,
    /// The environment that it is sent in; `null` for none.
    pub environment: Option<String>,
}

#[derive(Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HeaderRowItem {
    pub name: String,
    pub value: String,
    /// `false`: it is not sent.
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum TextKindItem {
    Json,
    Xml,
    Text,
}

impl DraftItem {
    /// Refuses what has something typed that is no time: a send with no time to end is not what
    /// was asked for, nor is one with no limit.
    fn check_times(&self) -> CmdResult<()> {
        if [self.times.connect, self.times.whole].contains(&Some(0)) {
            return Err(CommandError::NotSent {
                problem: DraftProblemItem::NoTime,
            });
        }
        Ok(())
    }
}

impl From<DraftItem> for Draft {
    fn from(draft: DraftItem) -> Self {
        let headers = draft.headers.into_iter().map(|row| Row {
            enabled: row.enabled,
            ..Row::new(row.name, row.value)
        });
        Self {
            method: draft.method,
            address: draft.address,
            path: draft.path.into_iter().collect(),
            headers: headers.collect(),
            body: draft.body.into(),
            auth: draft.auth.map(Auth::from),
            options: Options {
                connect_timeout: draft.times.connect,
                timeout: draft.times.whole,
                follow_redirects: draft.follow_redirects,
            },
        }
    }
}

macro_rules! mirror {
    ($name:ident = $theirs:ident { $($variant:ident),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
        #[serde(rename_all = "camelCase")]
        pub enum $name { $($variant),+ }

        impl From<$theirs> for $name {
            fn from(value: $theirs) -> Self {
                match value { $($theirs::$variant => Self::$variant),+ }
            }
        }
    };
}

mirror!(
    ConnectPhaseItem = ConnectPhase {
        Route,
        Dns,
        Tcp,
        Tls
    }
);
mirror!(
    PhaseItem = Phase {
        Route,
        Dns,
        Tcp,
        Tls,
        Upload,
        Wait,
        Download
    }
);
mirror!(ArrivalItem = Arrival { No, Maybe, Yes });
mirror!(
    NotFollowedItem = NotFollowed {
        NotAddress,
        TooMany,
        BodyElsewhere,
        BodyUnfinished,
        SecretElsewhere,
        Asks,
        NotInHosts
    }
);
mirror!(LimitItem = Limit { Connect, Whole });
mirror!(
    UnreachedItem = Unreached {
        Refused,
        NoAnswer,
        NoRoute,
        Other
    }
);
mirror!(
    TlsProblemItem = TlsProblem {
        Untrusted,
        Expired,
        NotValidYet,
        OtherName,
        Revoked,
        BadCertificate,
        ClientCertificate,
        ClientCertificateRefused,
        NotTls,
        NothingInCommon,
        Other
    }
);

/// Why a draft is not sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DraftProblemItem {
    NotMethod,
    NotAddress,
    CredentialsInAddress,
    NotHeaderName {
        name: String,
    },
    NotHeaderValue {
        name: String,
    },
    HeaderOfTheBody {
        name: String,
    },
    Braces,
    NoPathValue {
        name: String,
    },
    DotsInPath {
        name: String,
    },
    Variable {
        name: String,
    },
    VariableInName {
        name: String,
    },
    NotMadeUp {
        name: String,
    },
    MadeUpHere {
        name: String,
    },
    TooMuchMadeUp,
    Mistyped,
    NoBaseUrl,
    ServerInPath,
    TwoCredentials,
    ColonInUser,
    NoKeyName,
    KeyInHeader {
        name: String,
    },
    /// A field that AWS cannot be told.
    NotForAws {
        field: AwsFieldItem,
    },
    /// A file of the body, as the request names it.
    BodyFile {
        file: String,
        problem: BodyFileProblemItem,
    },
    TypeOfParts,
    /// What a GraphQL server is asked is not whole, or cannot be written.
    GraphQl {
        problem: GraphQlProblemItem,
    },
    /// What is typed for how long it may take is no time.
    NoTime,
    /// Something of a team has to be reviewed first.
    NotTrusted,
    /// A folder's credential, that `file` gives for another server.
    CredentialElsewhere {
        name: String,
        file: String,
    },
}

/// Why what a GraphQL server is asked is not sent. A file is as the request names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum GraphQlProblemItem {
    VariablesNotObject,
    NoOperation,
    NoSuchOperation { name: String },
    NotText { file: String },
    TooLarge { file: String },
    TooLongForAddress,
    CopiedFromFile { file: String },
}

impl From<GraphQlProblem> for GraphQlProblemItem {
    fn from(problem: GraphQlProblem) -> Self {
        match problem {
            GraphQlProblem::VariablesNotObject => Self::VariablesNotObject,
            GraphQlProblem::NoOperation => Self::NoOperation,
            GraphQlProblem::NoSuchOperation { name } => Self::NoSuchOperation { name },
            GraphQlProblem::NotText { file } => Self::NotText { file },
            GraphQlProblem::TooLarge { file } => Self::TooLarge { file },
            GraphQlProblem::TooLongForAddress => Self::TooLongForAddress,
            GraphQlProblem::CopiedFromFile { file } => Self::CopiedFromFile { file },
        }
    }
}

/// Why the file of a body is not sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BodyFileProblemItem {
    NoName,
    NotThere,
    NotAFile,
    Outside,
    NotWhole,
    Unreadable { detail: String },
}

impl From<BodyFileProblem> for BodyFileProblemItem {
    fn from(problem: BodyFileProblem) -> Self {
        match problem {
            BodyFileProblem::NoName => Self::NoName,
            BodyFileProblem::NotThere => Self::NotThere,
            BodyFileProblem::NotAFile => Self::NotAFile,
            BodyFileProblem::Outside => Self::Outside,
            BodyFileProblem::NotWhole => Self::NotWhole,
            BodyFileProblem::Unreadable { detail } => Self::Unreadable { detail },
        }
    }
}

impl From<DraftProblem> for DraftProblemItem {
    fn from(problem: DraftProblem) -> Self {
        match problem {
            DraftProblem::Outgoing(problem) => match problem {
                OutgoingProblem::NotMethod => Self::NotMethod,
                OutgoingProblem::NotAddress => Self::NotAddress,
                OutgoingProblem::CredentialsInAddress => Self::CredentialsInAddress,
                OutgoingProblem::NotHeaderName { name } => Self::NotHeaderName { name },
                OutgoingProblem::NotHeaderValue { name } => Self::NotHeaderValue { name },
                OutgoingProblem::HeaderOfTheBody { name } => Self::HeaderOfTheBody { name },
            },
            DraftProblem::Path(problem) => match problem {
                PathProblem::Braces => Self::Braces,
                PathProblem::NoValue { name } => Self::NoPathValue { name },
                PathProblem::Dots { name } => Self::DotsInPath { name },
            },
            DraftProblem::Variable { name } => Self::Variable { name },
            DraftProblem::VariableInName { name } => Self::VariableInName { name },
            DraftProblem::NotMadeUp { name } => Self::NotMadeUp { name },
            DraftProblem::MadeUpHere { name } => Self::MadeUpHere { name },
            DraftProblem::TooMuchMadeUp => Self::TooMuchMadeUp,
            DraftProblem::Mistyped => Self::Mistyped,
            DraftProblem::NoBaseUrl => Self::NoBaseUrl,
            DraftProblem::ServerInPath => Self::ServerInPath,
            DraftProblem::TwoCredentials => Self::TwoCredentials,
            DraftProblem::ColonInUser => Self::ColonInUser,
            DraftProblem::NoKeyName => Self::NoKeyName,
            DraftProblem::KeyInHeader { name } => Self::KeyInHeader { name },
            DraftProblem::NotForAws { field } => Self::NotForAws {
                field: field.into(),
            },
            DraftProblem::BodyFile { file, problem } => Self::BodyFile {
                file,
                problem: problem.into(),
            },
            DraftProblem::TypeOfParts => Self::TypeOfParts,
            DraftProblem::GraphQl(problem) => Self::GraphQl {
                problem: problem.into(),
            },
            DraftProblem::NotTrusted | DraftProblem::FileNotTrusted(_) => Self::NotTrusted,
            DraftProblem::CredentialElsewhere { name, file } => Self::CredentialElsewhere {
                name,
                file: file.display().to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AwsFieldItem {
    AccessKey,
    SecretKey,
    SessionToken,
    Region,
    Service,
}

impl From<AwsField> for AwsFieldItem {
    fn from(field: AwsField) -> Self {
        match field {
            AwsField::AccessKey => Self::AccessKey,
            AwsField::SecretKey => Self::SecretKey,
            AwsField::SessionToken => Self::SessionToken,
            AwsField::Region => Self::Region,
            AwsField::Service => Self::Service,
        }
    }
}

/// Why a step of a network profile failed.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RouteProblemItem {
    /// Nothing accepts it: the line is there until somebody takes it out.
    KeyChanged {
        file: String,
        #[specta(type = Number)]
        line: usize,
    },
    KeyRevoked {
        file: String,
        #[specta(type = Number)]
        line: usize,
    },
    HybridKeyMissing {
        file: String,
        #[specta(type = Number)]
        line: usize,
    },
    NotConfirmed,
    NotLetIn {
        user: String,
        tried: String,
    },
    NoAnswer {
        #[specta(type = Number)]
        seconds: f64,
    },
    Other {
        detail: String,
    },
}

impl From<RouteProblem> for RouteProblemItem {
    fn from(problem: RouteProblem) -> Self {
        let name = |file: std::path::PathBuf| file.display().to_string();
        match problem {
            RouteProblem::KeyChanged { file, line } => Self::KeyChanged {
                file: name(file),
                line,
            },
            RouteProblem::KeyRevoked { file, line } => Self::KeyRevoked {
                file: name(file),
                line,
            },
            RouteProblem::HybridKeyMissing { file, line } => Self::HybridKeyMissing {
                file: name(file),
                line,
            },
            RouteProblem::NotConfirmed => Self::NotConfirmed,
            RouteProblem::NotLetIn { user, tried } => Self::NotLetIn { user, tried },
            RouteProblem::NoAnswer { after } => Self::NoAnswer {
                seconds: after.as_secs_f64(),
            },
            RouteProblem::Other { detail } => Self::Other { detail },
        }
    }
}

/// What is asked while the way to the server is opened, each `hop` from 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RouteQuestionItem {
    /// Whether an SSH server that nobody knows is the one that is meant.
    UnknownHost {
        #[specta(type = Number)]
        hop: usize,
        host: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
    },
    Passphrase {
        #[specta(type = Number)]
        hop: usize,
        file: String,
        /// The one before was not right.
        again: bool,
        can_be_kept: bool,
    },
    Password {
        #[specta(type = Number)]
        hop: usize,
        user: String,
        host: String,
        can_be_kept: bool,
    },
    ProxyPassword {
        user: String,
        host: String,
        can_be_kept: bool,
    },
    /// In the words of the server.
    Challenge {
        #[specta(type = Number)]
        hop: usize,
        host: String,
        instructions: ServerTextItem,
        prompt: ServerTextItem,
        /// Whether what is typed can be seen.
        echo: bool,
    },
}

impl From<RouteQuestion> for RouteQuestionItem {
    fn from(question: RouteQuestion) -> Self {
        match question {
            RouteQuestion::UnknownHost {
                hop,
                host,
                port,
                algorithm,
                fingerprint,
            } => Self::UnknownHost {
                hop,
                host,
                port,
                algorithm,
                fingerprint,
            },
            RouteQuestion::Passphrase {
                hop,
                file,
                again,
                can_be_kept,
            } => Self::Passphrase {
                hop,
                file: file.display().to_string(),
                again,
                can_be_kept,
            },
            RouteQuestion::Password {
                hop,
                user,
                host,
                can_be_kept,
            } => Self::Password {
                hop,
                user,
                host,
                can_be_kept,
            },
            RouteQuestion::ProxyPassword {
                user,
                host,
                can_be_kept,
            } => Self::ProxyPassword {
                user,
                host,
                can_be_kept,
            },
            RouteQuestion::Challenge {
                hop,
                host,
                instructions,
                prompt,
                echo,
            } => Self::Challenge {
                hop,
                host,
                instructions: instructions.into(),
                prompt: prompt.into(),
                echo,
            },
        }
    }
}

/// What a server wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ServerTextItem {
    Text {
        text: String,
    },
    /// It may have a password that is too short to be taken out of it.
    Hidden,
}

impl From<Said> for ServerTextItem {
    fn from(said: Said) -> Self {
        match said {
            Said::Text(text) => Self::Text { text },
            Said::Hidden => Self::Hidden,
        }
    }
}

/// What the person says to it. It has no `Debug`.
#[derive(Clone, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RouteAnswerItem {
    /// It is that server.
    Yes,
    /// Nothing is sent.
    No,
    Text {
        secret: String,
        /// Whether it goes to the keychain, once it is known to be right.
        keep: bool,
    },
}

impl From<RouteAnswerItem> for RouteAnswer {
    fn from(answer: RouteAnswerItem) -> Self {
        match answer {
            RouteAnswerItem::Yes => Self::Yes,
            RouteAnswerItem::No => Self::No,
            RouteAnswerItem::Text { secret, keep } => Self::Text {
                secret: Secret::new(secret),
                keep,
            },
        }
    }
}

/// What failed. `detail` is what the system or a library said.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SendProblemItem {
    NameNotFound {
        host: String,
        detail: String,
    },
    NotReached {
        host: String,
        port: u16,
        reason: UnreachedItem,
        detail: String,
    },
    /// On the way to the server, by a network profile.
    Route {
        /// The SSH server that it is about, from 1; `null` for the proxy.
        #[specta(type = Option<Number>)]
        hop: Option<usize>,
        host: String,
        problem: RouteProblemItem,
    },
    /// The last step of a network profile did not get to the server.
    NotReachedFromRoute {
        host: String,
        port: u16,
        detail: String,
    },
    /// Which proxy to go by is not known, or it does not take who asks.
    Proxy {
        problem: ProxyProblemItem,
    },
    /// The person's proxy did not get to the server.
    NotReachedFromProxy {
        proxy: String,
        host: String,
        port: u16,
        detail: String,
    },
    Tls {
        host: String,
        reason: TlsProblemItem,
        detail: String,
    },
    /// A file of the body got shorter while it was sent.
    FileCut {
        file: String,
    },
    FileUnread {
        file: String,
        detail: String,
    },
    /// A file of the body was written once the request was signed.
    BodyChanged,
    Lost {
        detail: String,
    },
    NotHttp {
        detail: String,
    },
    HeadersTooLarge,
    NotDecoded {
        encoding: String,
        detail: String,
    },
    /// To be decoded it takes more memory than it can.
    NeedsMemory {
        encoding: String,
    },
    NotKept {
        detail: String,
    },
    TooLong,
    TimedOut {
        limit: LimitItem,
        #[specta(type = Number)]
        seconds: f64,
    },
    /// It was asked for the key of the cookies that are kept.
    KeychainSilent {
        #[specta(type = Number)]
        seconds: f64,
    },
    Internal,
}

impl From<&SendProblem> for SendProblemItem {
    fn from(problem: &SendProblem) -> Self {
        match problem.clone() {
            SendProblem::NameNotFound { host, detail } => Self::NameNotFound { host, detail },
            SendProblem::NotReached {
                host,
                port,
                reason,
                detail,
            } => Self::NotReached {
                host,
                port,
                reason: reason.into(),
                detail,
            },
            SendProblem::Route(RouteError {
                step,
                host,
                problem,
            }) => Self::Route {
                hop: match step {
                    RouteStep::Proxy => None,
                    RouteStep::Hop(number) => Some(number),
                },
                host,
                problem: problem.into(),
            },
            SendProblem::NotReachedFromRoute { host, port, detail } => {
                Self::NotReachedFromRoute { host, port, detail }
            }
            SendProblem::Proxy(problem) => Self::Proxy {
                problem: problem.into(),
            },
            SendProblem::NotReachedFromProxy {
                proxy,
                host,
                port,
                detail,
            } => Self::NotReachedFromProxy {
                proxy,
                host,
                port,
                detail,
            },
            SendProblem::Tls {
                host,
                reason,
                detail,
            } => Self::Tls {
                host,
                reason: reason.into(),
                detail,
            },
            SendProblem::FileCut { file } => Self::FileCut {
                file: file.display().to_string(),
            },
            SendProblem::FileUnread { file, detail } => Self::FileUnread {
                file: file.display().to_string(),
                detail,
            },
            SendProblem::BodyChanged => Self::BodyChanged,
            SendProblem::Lost { detail } => Self::Lost { detail },
            SendProblem::NotHttp { detail } => Self::NotHttp { detail },
            SendProblem::HeadersTooLarge => Self::HeadersTooLarge,
            SendProblem::NotDecoded { encoding, detail } => Self::NotDecoded { encoding, detail },
            SendProblem::NeedsMemory { encoding } => Self::NeedsMemory { encoding },
            SendProblem::NotKept { detail } => Self::NotKept { detail },
            SendProblem::TooLong => Self::TooLong,
            SendProblem::TimedOut { limit, after } => Self::TimedOut {
                limit: limit.into(),
                seconds: after.as_secs_f64(),
            },
            SendProblem::KeychainSilent { after } => Self::KeychainSilent {
                seconds: after.as_secs_f64(),
            },
            SendProblem::Internal => Self::Internal,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SendErrorItem {
    pub phase: PhaseItem,
    pub problem: SendProblemItem,
    /// Whether the server received the request, as far as can be known.
    pub arrival: ArrivalItem,
}

impl From<&SendError> for SendErrorItem {
    fn from(error: &SendError) -> Self {
        Self {
            phase: error.phase.into(),
            problem: (&error.problem).into(),
            arrival: error.arrival.into(),
        }
    }
}

/// Where a send is: the core's own state, whole each time.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SendStateItem {
    Preparing,
    Connecting {
        phase: ConnectPhaseItem,
    },
    /// It waits for `answer_route`.
    Asking {
        /// Of the question: its answer has it.
        number: u32,
        question: RouteQuestionItem,
    },
    Waiting,
    Downloading {
        status: u16,
        reason: String,
        #[specta(type = Number)]
        received: u64,
        /// What has come of it, if it is a stream of events.
        stream: Option<StreamItem>,
    },
    Done {
        answer: AnswerItem,
    },
    Failed {
        error: SendErrorItem,
        /// Of the part that failed too.
        timings: TimingsItem,
        /// What was followed before.
        hops: Vec<HopItem>,
        /// Which way it went, if it got to be known.
        way: Option<WayItem>,
        /// With the hops, in milliseconds.
        #[specta(type = Number)]
        took: f64,
    },
    Cancelled,
}

impl From<&SendState> for SendStateItem {
    fn from(state: &SendState) -> Self {
        match state {
            SendState::Preparing => Self::Preparing,
            SendState::Connecting { phase } => Self::Connecting {
                phase: (*phase).into(),
            },
            SendState::Asking(asked) => Self::Asking {
                number: asked.number,
                question: asked.question.clone().into(),
            },
            SendState::Waiting => Self::Waiting,
            SendState::Downloading {
                head,
                received,
                events,
            } => Self::Downloading {
                status: head.status,
                reason: head.reason.clone(),
                received: *received,
                stream: events.as_ref().map(StreamItem::from),
            },
            SendState::Done(answer) => Self::Done {
                answer: (&**answer).into(),
            },
            SendState::Failed(failure) => Self::Failed {
                error: (&failure.error).into(),
                timings: failure.timings.into(),
                hops: failure.hops.iter().map(HopItem::from).collect(),
                way: failure.way.as_ref().map(WayItem::from),
                took: milliseconds(failure.timings.total_after(&failure.hops)),
            },
            SendState::Cancelled => Self::Cancelled,
        }
    }
}

/// What a secret is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SecretOfItem {
    Variable,
    /// The file of the client certificate, or the one of its key.
    ClientKey,
}

impl From<SecretOf> for SecretOfItem {
    fn from(of: SecretOf) -> Self {
        match of {
            SecretOf::Variable => Self::Variable,
            SecretOf::ClientKey => Self::ClientKey,
        }
    }
}

/// A secret that the person has to say before a send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AskedSecretItem {
    /// The variable's, or the file's as the environment names it.
    pub name: String,
    pub of: SecretOfItem,
    /// Whether it can go to the keychain, and not be asked for again.
    pub can_be_kept: bool,
}

/// Why a send is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WhyAskItem {
    EverySend,
    Changes,
    AnotherMethod,
    Mutation,
}

impl From<Why> for WhyAskItem {
    fn from(why: Why) -> Self {
        match why {
            Why::EverySend => Self::EverySend,
            Why::Changes => Self::Changes,
            Why::AnotherMethod => Self::AnotherMethod,
            Why::Mutation => Self::Mutation,
        }
    }
}

/// Where a request that was asked to be sent is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NextItem {
    /// It was sent: its states are on their way.
    Sent {
        /// Its server is not verified, and the page says so for as long as it shows it.
        unverified: bool,
    },
    /// It waits for `answer_secrets`.
    Secrets {
        environment: Option<EnvironmentItem>,
        asked: Vec<AskedSecretItem>,
    },
    /// It waits for `confirm_send`.
    Confirm {
        environment: EnvironmentItem,
        why: WhyAskItem,
        method: String,
        /// `https://api.test`
        to: String,
        /// That server is not verified.
        unverified: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AskedSendItem {
    /// The number that the page knows it by, from the first to the last.
    pub send: u32,
    pub next: NextItem,
}

/// What the person typed for a secret that was asked for. It has no `Debug`.
#[derive(Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TypedSecretItem {
    pub name: String,
    pub secret: String,
    /// Whether it goes to the keychain.
    pub keep: bool,
}

impl Sends {
    fn number(&self) -> u32 {
        self.with_number(One::New)
    }

    fn with_number(&self, one: One) -> u32 {
        let mut open = self.open();
        open.last += 1;
        let id = open.last;
        open.sends.insert(id, one);
        id
    }

    /// Has one of the history, so that its answer is read as any other. Nothing is sent.
    pub fn recall(&self, state: SendState) -> u32 {
        self.with_number(One::Past(state))
    }

    /// Stops the send `id`: one on its way says so by its states, and any other is let go, and
    /// is never sent. Whether it was let go.
    fn stop(&self, id: u32) -> bool {
        let mut open = self.open();
        if let Some(One::Sent(sending)) = open.sends.get_mut(&id) {
            sending.cancel();
            return false;
        }
        if let Some(One::Past(_)) = open.sends.get(&id) {
            return false;
        }
        open.sends.remove(&id);
        true
    }

    /// Does what comes next for the send `id`, which is `Working`: sends it, or keeps what it
    /// has to ask. One that was let go meanwhile is not sent. `ended` is told how it ended.
    fn go_on(
        &self,
        id: u32,
        step: CmdResult<Step>,
        on_state: Channel<SendStateItem>,
        ended: impl FnOnce(Trace, SendState) + Send + 'static,
    ) -> CmdResult<AskedSendItem> {
        let mut open = self.open();
        if !matches!(open.sends.get(&id), Some(One::Working)) {
            return Err(CommandError::NotAsked);
        }
        let step = match step {
            Ok(step) => step,
            Err(error) => {
                open.sends.remove(&id);
                return Err(error);
            }
        };
        let (next, one) = match step {
            Step::Ready(ready) => {
                let (sending, trace) = ready.send(&self.client);
                tell(&sending, on_state, |state| ended(trace, state));
                let unverified = sending.is_unverified();
                (NextItem::Sent { unverified }, One::Sent(sending))
            }
            Step::AskSecrets(secrets) => {
                let asked = secrets.asked().iter().map(|asked| AskedSecretItem {
                    name: asked.name.clone(),
                    of: asked.of.into(),
                    can_be_kept: asked.can_be_kept(),
                });
                let next = NextItem::Secrets {
                    environment: secrets.environment().map(EnvironmentItem::from),
                    asked: asked.collect(),
                };
                (next, One::Secrets(secrets, on_state))
            }
            Step::Ask(question) => {
                let next = NextItem::Confirm {
                    environment: question.environment().into(),
                    why: question.why().into(),
                    method: question.method().to_owned(),
                    to: question.to(),
                    unverified: question.is_unverified(),
                };
                (next, One::Question(question, on_state))
            }
        };
        open.sends.insert(id, one);
        Ok(AskedSendItem { send: id, next })
    }

    /// Takes what the send `id` waits for with `wanted`, once: a second answer finds nothing.
    fn take<T>(&self, id: u32, wanted: impl FnOnce(One) -> Result<T, One>) -> CmdResult<T> {
        let mut open = self.open();
        let one = open.sends.remove(&id).ok_or(CommandError::NotAsked)?;
        let (one, taken) = match wanted(one) {
            Ok(taken) => (One::Working, Ok(taken)),
            Err(one) => (one, Err(CommandError::NotAsked)),
        };
        open.sends.insert(id, one);
        taken
    }
}

/// Tells the page every state of a send, up to the last, and `ended` the last one: whoever closed
/// the tab sent it all the same.
fn tell(
    sending: &Sending,
    on_state: Channel<SendStateItem>,
    ended: impl FnOnce(SendState) + Send + 'static,
) {
    let mut states = sending.states();
    tauri::async_runtime::spawn(async move {
        loop {
            let state = states.borrow_and_update().clone();
            // A page that is gone hears nothing more.
            let _ = on_state.send(SendStateItem::from(&state));
            if state.is_final() {
                return ended(state);
            }
            if states.changed().await.is_err() {
                return;
            }
        }
    });
}

/// The number of a send that is about to be asked for. The page has it before anything is
/// prepared, which can take as long as a program that says a secret: it can let it go meanwhile.
#[command]
pub async fn new_send(sends: State<'_, Sends>) -> CmdResult<u32> {
    Ok(sends.number())
}

/// The next step of a send, or why there is none: with the review of what it uses, if it is that.
async fn next(
    reviews: &Reviews,
    work: impl FnOnce() -> Result<Step, NotSent> + Send + 'static,
) -> CmdResult<Step> {
    let reviews = reviews.clone();
    blocking(move || work().map_err(|error| reviews.refused(error))).await
}

/// What a tab is sent with, or why what is typed in it cannot be sent.
async fn to_send(draft: DraftItem, requests: &State<'_, Requests>) -> CmdResult<Unsent> {
    draft.check_times()?;
    unsent(draft, requests).await
}

/// Sends what a tab has, once, or answers with what has to be asked first. `send` is its number,
/// of `new_send`. Its states go by `on_state` as they change, up to the last. It is kept until
/// `forget_send`.
#[command]
pub async fn send_request(
    send: u32,
    draft: DraftItem,
    on_state: Channel<SendStateItem>,
    app: AppHandle,
    sends: State<'_, Sends>,
    requests: State<'_, Requests>,
    reviews: State<'_, Reviews>,
) -> CmdResult<AskedSendItem> {
    sends.take(send, |one| match one {
        One::New => Ok(()),
        other @ (One::Working
        | One::Secrets(..)
        | One::Question(..)
        | One::Sent(_)
        | One::Past(_)) => Err(other),
    })?;
    let step = match to_send(draft, &requests).await {
        // Its secrets are read, and the files of its body are opened.
        Ok(unsent) => next(&reviews, move || unsent.prepare(&SecretSources::system())).await,
        Err(error) => Err(error),
    };
    sends.go_on(send, step, on_state, keep(app, send))
}

/// Goes on with a send that asked for some secrets.
#[command]
pub async fn answer_secrets(
    send: u32,
    typed: Vec<TypedSecretItem>,
    app: AppHandle,
    sends: State<'_, Sends>,
    reviews: State<'_, Reviews>,
) -> CmdResult<AskedSendItem> {
    let (secrets, on_state) = sends.take(send, |one| match one {
        One::Secrets(secrets, on_state) => Ok((secrets, on_state)),
        other @ (One::New | One::Working | One::Question(..) | One::Sent(_) | One::Past(_)) => {
            Err(other)
        }
    })?;
    let typed = typed.into_iter().map(|one| TypedSecret {
        name: one.name,
        secret: Secret::new(one.secret),
        keep: one.keep,
    });
    let typed = typed.collect();
    let step = next(&reviews, move || {
        secrets.typed(typed, &SecretSources::system())
    })
    .await;
    sends.go_on(send, step, on_state, keep(app, send))
}

/// The person said yes to the send that asked, which is what is sent.
#[command]
pub async fn confirm_send(
    send: u32,
    app: AppHandle,
    sends: State<'_, Sends>,
    reviews: State<'_, Reviews>,
) -> CmdResult<AskedSendItem> {
    let (question, on_state) = sends.take(send, |one| match one {
        One::Question(question, on_state) => Ok((question, on_state)),
        other @ (One::New | One::Working | One::Secrets(..) | One::Sent(_) | One::Past(_)) => {
            Err(other)
        }
    })?;
    let step = next(&reviews, move || Ok(Step::Ready(Box::new(question.yes()?)))).await;
    sends.go_on(send, step, on_state, keep(app, send))
}

/// Answers what a send asks on its way, by the number of the question. `false`: it does not ask
/// that any more.
#[command]
pub async fn answer_route(
    send: u32,
    number: u32,
    answer: RouteAnswerItem,
    sends: State<'_, Sends>,
) -> CmdResult<bool> {
    let open = sends.open();
    Ok(match open.sends.get(&send) {
        Some(One::Sent(sending)) => sending.answer(number, answer.into()),
        Some(One::New | One::Working | One::Secrets(..) | One::Question(..) | One::Past(_))
        | None => false,
    })
}

/// Stops a send. `true`: it had not been sent, and it will not be. `false`: it had, and its last
/// state says that it was stopped, or that it had ended just before.
#[command]
pub async fn cancel_send(send: u32, sends: State<'_, Sends>) -> CmdResult<bool> {
    Ok(sends.stop(send))
}

/// Lets go of a send and of its answer: one that waits is not sent, one under way is cancelled,
/// and a body in a file is deleted.
#[command]
pub async fn forget_send(send: u32, sends: State<'_, Sends>) -> CmdResult<()> {
    sends.stop_filter(send);
    sends.stop_table(send);
    let forgotten = sends.open().sends.remove(&send);
    drop(forgotten);
    Ok(())
}

#[cfg(test)]
mod tests {
    use spelaionapi_core::proxy::PersonsProxy;

    use super::*;

    fn with(id: u32, one: One) -> Sends {
        let sends = Sends::default();
        sends.open().sends.insert(id, one);
        sends
    }

    #[test]
    fn a_draft_is_sent_with_the_times_of_its_tab() {
        let draft = |connect, whole| DraftItem {
            method: "GET".into(),
            address: "http://a".into(),
            path: HashMap::new(),
            headers: Vec::new(),
            auth: None,
            body: BodyItem::None,
            follow_redirects: None,
            times: TimesItem { connect, whole },
            folder: None,
            saved: None,
            environment: None,
        };
        for (connect, whole) in [(Some(2), None), (None, Some(3)), (None, None)] {
            let draft = draft(connect, whole);
            assert_eq!(draft.check_times(), Ok(()));
            let options = Draft::from(draft).options;
            assert_eq!((options.connect_timeout, options.timeout), (connect, whole));
        }
        let refused = Err(CommandError::NotSent {
            problem: DraftProblemItem::NoTime,
        });
        assert_eq!(draft(Some(0), None).check_times(), refused);
        assert_eq!(draft(Some(1), Some(0)).check_times(), refused);

        // And a send asks for it before anything else.
        let app = tauri::test::mock_app();
        app.manage(Requests::default());
        let requests = app.state();
        let sent = to_send(draft(None, Some(0)), &requests);
        assert_eq!(tauri::async_runtime::block_on(sent).map(|_| ()), refused);
    }

    #[test]
    fn a_send_that_was_let_go_while_it_was_prepared_goes_no_further() {
        let states = || Channel::new(|_| Ok(()));
        let failed = || Err(CommandError::NoAnswer);
        let sends = Sends::default();
        let error = sends.go_on(1, failed(), states(), |_, _| ()).unwrap_err();
        assert_eq!(error, CommandError::NotAsked);
        assert!(sends.open().sends.is_empty());
        // And one that failed is let go.
        let sends = with(1, One::Working);
        let error = sends.go_on(1, failed(), states(), |_, _| ()).unwrap_err();
        assert_eq!(error, CommandError::NoAnswer);
        assert!(sends.open().sends.is_empty());
    }

    #[test]
    fn a_new_path_stops_the_one_before_and_its_number_is_its_own() {
        let sends = with(1, One::Past(SendState::Cancelled));
        let body = || Body::of(b"1").unwrap();
        let (first, second) = (Stop::default(), Stop::default());
        let one = sends.filtering(1, first.clone()).unwrap();
        sends.filtered(1, one, body()).unwrap();
        let two = sends.filtering(1, second.clone()).unwrap();
        assert!(first.is_stopped() && !second.is_stopped());
        assert_eq!(sends.filtered(1, one, body()), Err(CommandError::NoAnswer));
        // What the first one found is still there: it is what is in sight.
        let made = |sends: &Sends| {
            let open = sends.open();
            let filter = open.filters.get(&1)?;
            filter.last.as_ref().map(|(number, _)| *number)
        };
        assert_eq!(made(&sends), Some(one));
        sends.filtered(1, two, body()).unwrap();
        assert_eq!(made(&sends), Some(two));
        sends.stop_filter(1);
        assert!(second.is_stopped() && made(&sends).is_none());
        assert_eq!(sends.filtered(1, two, body()), Err(CommandError::NoAnswer));
        let gone = sends.filtering(2, Stop::default());
        assert_eq!(gone, Err(CommandError::NoAnswer));
    }

    #[test]
    fn a_table_is_read_until_another_is_made_of_it() {
        let sends = with(1, One::Past(SendState::Cancelled));
        let stop = Stop::default();
        let body = Body::of(b"a\n1\n2").unwrap();
        let table = SeenTable {
            table: Arc::new(body.csv_table(&stop).unwrap()),
            arranged: Arc::new(Arranged::AS_IT_CAME),
        };
        let one = sends.tabling(1, stop.clone()).unwrap();
        sends.tabled(1, one, table.clone()).unwrap();
        let two = sends.tabling(1, Stop::default()).unwrap();
        assert!(stop.is_stopped() && sends.table(1, one).is_ok());
        assert!(sends.table(1, two).is_err());
        sends.tabled(1, two, table).unwrap();
        assert!(sends.table(1, one).is_err() && sends.table(1, two).is_ok());
        sends.stop_table(1);
        assert!(sends.table(1, two).is_err());
    }

    #[test]
    fn an_answer_is_taken_once_and_only_by_what_asked_for_it() {
        let sends = with(1, One::Working);
        let nothing = sends.take::<()>(1, Err).unwrap_err();
        assert_eq!(nothing, CommandError::NotAsked);
        assert!(sends.open().sends.contains_key(&1), "it goes on as it was");
        assert!(sends.take(2, |_| Ok(())).is_err());
    }

    #[test]
    fn a_send_that_is_stopped_while_its_secrets_are_read_is_never_sent() {
        let unsent = Unsent {
            draft: Draft {
                method: "POST".into(),
                address: "http://127.0.0.1:1".into(),
                ..Draft::default()
            },
            given: None,
            environment: None,
            request: spelaionapi_core::environments::RequestOf::New,
            proxy: PersonsProxy::directly(),
            trusted: None,
        };
        for state in [One::New, One::Working] {
            let sends = with(1, state);
            assert!(sends.stop(1), "it was not on its way");
            let step = Ok(unsent.clone().prepare(&SecretSources::system()).unwrap());
            let error = sends
                .go_on(1, step, Channel::new(|_| Ok(())), |_, _| ())
                .unwrap_err();
            assert_eq!(error, CommandError::NotAsked);
            assert!(sends.open().sends.is_empty());
        }
        let sends = Sends::default();
        assert_ne!(sends.number(), sends.number());
    }
}
