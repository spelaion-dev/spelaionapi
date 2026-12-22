//! The sends of the page's tabs. The core sends, and keeps each answer; here each send has the
//! number the page knows it by. The page is told every state whole, and reads an answer's body a
//! window at a time: it is never sent to it.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::body::{Body, SearchProblem, SearchText, Start};
use spelaionapi_core::send::{
    Answer, Arrival, Client, ConnectPhase, Draft, DraftProblem, Limit, OutgoingProblem, Phase,
    SendError, SendProblem, SendState, Sending, Terms, TlsProblem, Unreached,
};
use spelaionapi_desktop_macros::command;
use tauri::State;
use tauri::ipc::Channel;

use crate::error::{CmdResult, CommandError};

/// The client, and the sends that a tab still has.
#[derive(Default)]
pub struct Sends {
    client: Client,
    open: Mutex<Open>,
}

#[derive(Default)]
struct Open {
    last: u32,
    sends: HashMap<u32, Sending>,
}

impl Sends {
    fn open(&self) -> MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn body(&self, send: u32) -> CmdResult<Body> {
        match self.open().sends.get(&send).map(Sending::state) {
            Some(SendState::Done(answer)) => Ok(answer.body.clone()),
            Some(
                SendState::Preparing
                | SendState::Connecting { .. }
                | SendState::Waiting
                | SendState::Downloading { .. }
                | SendState::Failed(_)
                | SendState::Cancelled,
            )
            | None => Err(CommandError::NoAnswer),
        }
    }
}

/// What a tab has, as it is typed.
#[derive(Debug, Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DraftItem {
    pub method: String,
    pub address: String,
    /// JSON. Empty: no body.
    pub body: String,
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

mirror!(ConnectPhaseItem = ConnectPhase { Dns, Tcp, Tls });
mirror!(
    PhaseItem = Phase {
        Dns,
        Tcp,
        Tls,
        Upload,
        Wait,
        Download
    }
);
mirror!(ArrivalItem = Arrival { No, Maybe, Yes });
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
    NotHeaderName { name: String },
    NotHeaderValue { name: String },
    HeaderOfTheBody { name: String },
    Variable { name: String },
    Mistyped,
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
            DraftProblem::Variable { name } => Self::Variable { name },
            DraftProblem::Mistyped => Self::Mistyped,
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
    Tls {
        host: String,
        reason: TlsProblemItem,
        detail: String,
    },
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
    NotKept {
        detail: String,
    },
    TimedOut {
        limit: LimitItem,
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
            SendProblem::Tls {
                host,
                reason,
                detail,
            } => Self::Tls {
                host,
                reason: reason.into(),
                detail,
            },
            SendProblem::Lost { detail } => Self::Lost { detail },
            SendProblem::NotHttp { detail } => Self::NotHttp { detail },
            SendProblem::HeadersTooLarge => Self::HeadersTooLarge,
            SendProblem::NotDecoded { encoding, detail } => Self::NotDecoded { encoding, detail },
            SendProblem::NotKept { detail } => Self::NotKept { detail },
            SendProblem::TimedOut { limit, after } => Self::TimedOut {
                limit: limit.into(),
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

/// A whole answer without its body, which is read by `read_body`.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AnswerItem {
    pub status: u16,
    pub reason: String,
    #[specta(type = Number)]
    pub milliseconds: f64,
    /// The body's bytes, decoded.
    #[specta(type = Number)]
    pub length: u64,
    /// The body's rows, as `read_body` counts them.
    #[specta(type = Number)]
    pub rows: u64,
}

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

impl From<&Answer> for AnswerItem {
    fn from(answer: &Answer) -> Self {
        Self {
            status: answer.head.status,
            reason: answer.head.reason.clone(),
            milliseconds: milliseconds(answer.timings.total()),
            length: answer.body.len(),
            rows: answer.body.rows(),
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
    Waiting,
    Downloading {
        status: u16,
        reason: String,
        #[specta(type = Number)]
        received: u64,
    },
    Done {
        answer: AnswerItem,
    },
    Failed {
        error: SendErrorItem,
        #[specta(type = Number)]
        milliseconds: f64,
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
            SendState::Waiting => Self::Waiting,
            SendState::Downloading { head, received } => Self::Downloading {
                status: head.status,
                reason: head.reason.clone(),
                received: *received,
            },
            SendState::Done(answer) => Self::Done {
                answer: (&**answer).into(),
            },
            SendState::Failed(failure) => Self::Failed {
                error: (&failure.error).into(),
                milliseconds: milliseconds(failure.timings.total()),
            },
            SendState::Cancelled => Self::Cancelled,
        }
    }
}

/// Sends what a tab has, once, and answers with the send's number. Its states go by `on_state`
/// as they change, up to the last. The answer is kept until `forget_send`.
#[command]
pub async fn send_request(
    draft: DraftItem,
    on_state: Channel<SendStateItem>,
    sends: State<'_, Sends>,
) -> CmdResult<u32> {
    let DraftItem {
        method,
        address,
        body: json,
    } = draft;
    let draft = Draft {
        method,
        address,
        json,
    };
    let outgoing = draft.outgoing().map_err(|problem| CommandError::NotSent {
        problem: problem.into(),
    })?;
    let sending = sends.client.send(outgoing, Terms::default());
    let mut states = sending.states();
    let id = {
        let mut open = sends.open();
        open.last += 1;
        let id = open.last;
        open.sends.insert(id, sending);
        id
    };
    tauri::async_runtime::spawn(async move {
        loop {
            let (state, last) = {
                let state = states.borrow_and_update();
                (SendStateItem::from(&*state), state.is_final())
            };
            // A page that is gone hears nothing more.
            if on_state.send(state).is_err() || last || states.changed().await.is_err() {
                return;
            }
        }
    });
    Ok(id)
}

/// Stops a send. Its last state says that it has, or that it had ended just before.
#[command]
pub async fn cancel_send(send: u32, sends: State<'_, Sends>) -> CmdResult<()> {
    if let Some(sending) = sends.open().sends.get_mut(&send) {
        sending.cancel();
    }
    Ok(())
}

/// Lets go of a send and of its answer: one under way is cancelled, and a body in a file is
/// deleted.
#[command]
pub async fn forget_send(send: u32, sends: State<'_, Sends>) -> CmdResult<()> {
    let forgotten = sends.open().sends.remove(&send);
    drop(forgotten);
    Ok(())
}

/// A row of a body: a line, or a piece of one that is too long.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BodyRowItem {
    /// Its line's number, from 1; `null` when it goes on with the line of the row before it.
    #[specta(type = Option<Number>)]
    pub line: Option<u64>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BodyWindowItem {
    /// The first row, from 0.
    #[specta(type = Number)]
    pub first: u64,
    pub count: u16,
}

/// The rows of a window of an answer's body.
#[command]
pub async fn read_body(
    send: u32,
    window: BodyWindowItem,
    sends: State<'_, Sends>,
) -> CmdResult<Vec<BodyRowItem>> {
    let body = sends.body(send)?;
    let rows = blocking(move || body.window(window.first, window.count.into())).await?;
    Ok(rows
        .into_iter()
        .map(|row| BodyRowItem {
            line: row.line,
            text: row.text,
        })
        .collect())
}

/// Where a search starts from: `after` and `before` have the offset of the match they leave.
#[derive(Debug, Clone, Copy, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SearchStartItem {
    Top,
    After {
        #[specta(type = Number)]
        offset: u64,
    },
    Before {
        #[specta(type = Number)]
        offset: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FoundItem {
    #[specta(type = Number)]
    pub offset: u64,
    #[specta(type = Number)]
    pub row: u64,
    /// In the row's text, as JavaScript counts.
    pub column: u32,
    pub length: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SearchProblemItem {
    Empty,
    TooLong,
}

impl From<SearchProblem> for SearchProblemItem {
    fn from(problem: SearchProblem) -> Self {
        match problem {
            SearchProblem::Empty => Self::Empty,
            SearchProblem::TooLong => Self::TooLong,
        }
    }
}

/// Looks for a text in an answer's body, whatever its case, going round its end; `null` when it
/// is not there.
#[command]
pub async fn find_in_body(
    send: u32,
    text: String,
    start: SearchStartItem,
    sends: State<'_, Sends>,
) -> CmdResult<Option<FoundItem>> {
    let text = SearchText::new(&text, false).map_err(|problem| CommandError::NotSearched {
        problem: problem.into(),
    })?;
    let start = match start {
        SearchStartItem::Top => Start::Top,
        SearchStartItem::After { offset } => Start::After(offset),
        SearchStartItem::Before { offset } => Start::Before(offset),
    };
    let body = sends.body(send)?;
    let found = blocking(move || body.find(&text, start)).await?;
    // A row is never longer than what these hold.
    let small = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
    Ok(found.map(|found| FoundItem {
        offset: found.offset,
        row: found.row,
        column: small(found.column),
        length: small(found.length),
    }))
}

/// Reads a body where it may wait for the disk.
async fn blocking<T: Send + 'static>(
    read: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> CmdResult<T> {
    let not_read = |detail| CommandError::NotRead { detail };
    tauri::async_runtime::spawn_blocking(read)
        .await
        .map_err(|error| not_read(error.to_string()))?
        .map_err(|error| not_read(error.to_string()))
}
