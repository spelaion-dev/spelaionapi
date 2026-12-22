//! The sends of the page's tabs. The core sends, and keeps each answer; here each send has the
//! number the page knows it by. The page is told every state whole. What it reads of an answer is
//! in `answers`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::collections::{BodyFileProblem, PathProblem, Request, Row};
use spelaionapi_core::send::{
    Answer, Arrival, Client, ConnectPhase, Draft, DraftProblem, Limit, Limits, OutgoingProblem,
    Phase, SendError, SendProblem, SendState, Sending, Terms, TlsProblem, Unreached,
};
use spelaionapi_desktop_macros::command;
use tauri::State;
use tauri::ipc::Channel;

use crate::answers::{AnswerItem, TimingsItem, blocking};
use crate::error::{CmdResult, CommandError};
use crate::requests::{BodyItem, Requests};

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

    /// The answer of a send that has one, whole.
    pub fn answer(&self, send: u32) -> CmdResult<Arc<Answer>> {
        match self.open().sends.get(&send).map(Sending::state) {
            Some(SendState::Done(answer)) => Ok(answer),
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
    pub body: BodyItem,
    /// The folder it is in or will be in, whose values it takes.
    pub folder: Option<String>,
    /// The saved request it is, whose file has the rest: its authentication and its options.
    pub saved: Option<String>,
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
    /// With what the file of `saved` says of what a tab does not show.
    pub fn with(self, saved: Option<Request>) -> Draft {
        let headers = self.headers.into_iter().map(|row| Row {
            enabled: row.enabled,
            ..Row::new(row.name, row.value)
        });
        let (auth, options) =
            saved.map_or_else(Default::default, |saved| (saved.auth, saved.options));
        Draft {
            method: self.method,
            address: self.address,
            path: self.path.into_iter().collect(),
            headers: headers.collect(),
            body: self.body.into(),
            auth,
            options,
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
    Mistyped,
    NoBaseUrl,
    TwoCredentials,
    AuthNotYet,
    /// A file of the body, as the request names it.
    BodyFile {
        file: String,
        problem: BodyFileProblemItem,
    },
    TypeOfParts,
    /// A folder's credential, that `file` gives for another server.
    CredentialElsewhere {
        name: String,
        file: String,
    },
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
            DraftProblem::Mistyped => Self::Mistyped,
            DraftProblem::NoBaseUrl => Self::NoBaseUrl,
            DraftProblem::TwoCredentials => Self::TwoCredentials,
            DraftProblem::AuthNotYet => Self::AuthNotYet,
            DraftProblem::BodyFile { file, problem } => Self::BodyFile {
                file,
                problem: problem.into(),
            },
            DraftProblem::TypeOfParts => Self::TypeOfParts,
            DraftProblem::CredentialElsewhere { name, file } => Self::CredentialElsewhere {
                name,
                file: file.display().to_string(),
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
            SendProblem::FileCut { file } => Self::FileCut {
                file: file.display().to_string(),
            },
            SendProblem::FileUnread { file, detail } => Self::FileUnread {
                file: file.display().to_string(),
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
        /// Of the part that failed too.
        timings: TimingsItem,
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
                timings: failure.timings.into(),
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
    requests: State<'_, Requests>,
) -> CmdResult<u32> {
    let place = draft
        .folder
        .clone()
        .map(|folder| (folder, draft.saved.clone()));
    let in_folder = match place {
        Some((folder, id)) => Some(Requests::to_send(&requests, folder, id).await?),
        None => None,
    };
    // The files of its body are opened.
    let (outgoing, limits) = blocking(move || {
        match in_folder {
            Some((saved, given)) => draft.with(saved).outgoing_in(given),
            None => draft
                .with(None)
                .outgoing()
                .map(|sent| (sent, Limits::default())),
        }
        .map_err(|problem| CommandError::NotSent {
            problem: problem.into(),
        })
    })
    .await?;
    let terms = Terms {
        limits,
        ..Terms::default()
    };
    let sending = sends.client.send(outgoing, terms);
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
