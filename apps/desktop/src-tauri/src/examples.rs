//! The answers that are kept as examples of a saved request. The core hides what may be secret, and
//! writes only what it proposed (`spelaionapi_core::examples`); here a proposal has a number, as a
//! send does, so that the page shows it as any other answer and then says which one it said yes to.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::collections::ExampleEntry;
use spelaionapi_core::examples::{
    Choice, HiddenPlace, HiddenText, NotProposed, Proposed, ProposedHeader, WhyHidden, propose,
};
use spelaionapi_core::send::SendState;
use spelaionapi_desktop_macros::command;
use tauri::State;

use crate::answers::{SizeItem, blocking};
use crate::error::{CmdResult, CommandError};
use crate::problems::FileProblemItem;
use crate::requests::{Requests, on_files};
use crate::sends::{SendStateItem, Sends};

/// Why no example can be made of an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NotProposedItem {
    NoAnswer,
    Stream,
    NotText,
    MayHaveSecret,
    TooLarge,
    StillSecret,
    NotRead { detail: String },
}

impl From<NotProposed> for CommandError {
    fn from(problem: NotProposed) -> Self {
        let problem = match problem {
            NotProposed::NoAnswer => NotProposedItem::NoAnswer,
            NotProposed::Stream => NotProposedItem::Stream,
            NotProposed::NotText => NotProposedItem::NotText,
            NotProposed::MayHaveSecret => NotProposedItem::MayHaveSecret,
            NotProposed::TooLarge => NotProposedItem::TooLarge,
            NotProposed::StillSecret => NotProposedItem::StillSecret,
            NotProposed::NotRead { detail } => NotProposedItem::NotRead { detail },
        };
        Self::NotProposed { problem }
    }
}

/// An example of a request, as its file is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExampleItem {
    /// The name of its file, which the others are asked for by.
    pub own: String,
    pub name: String,
    /// `null` when its file does not load.
    pub status: Option<u16>,
    pub problem: Option<FileProblemItem>,
}

impl From<&ExampleEntry> for ExampleItem {
    fn from(entry: &ExampleEntry) -> Self {
        Self {
            own: entry.own.clone(),
            name: entry.name().to_owned(),
            status: entry.content.as_ref().ok().map(|example| example.status),
            problem: entry.content.as_ref().err().map(FileProblemItem::from),
        }
    }
}

/// The examples of a request, in alphabetical order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExamplesItem {
    pub examples: Vec<ExampleItem>,
    /// What is of no example.
    pub problems: Vec<FileProblemItem>,
}

/// An example that was opened, with the number that it is read by.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SeenExampleItem {
    pub own: String,
    pub name: String,
    pub description: Option<String>,
    pub send: u32,
    pub state: SendStateItem,
}

/// What the person changed of what is proposed. It has no `Debug`: what is hidden may be secret.
#[derive(Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExampleChoiceItem {
    /// The headers that go, by their place. `null`: the ones that go by default.
    pub headers: Option<Vec<u32>>,
    /// The hidden places that are shown again, by their numbers.
    pub shown: Vec<u32>,
    /// The texts that are hidden too.
    pub also: Vec<String>,
}

impl From<ExampleChoiceItem> for Choice {
    fn from(choice: ExampleChoiceItem) -> Self {
        let place = |number: u32| usize::try_from(number).unwrap_or(usize::MAX);
        Self {
            headers: choice
                .headers
                .map(|headers| headers.into_iter().map(place).collect()),
            shown: choice.shown.into_iter().map(place).collect(),
            also: choice.also,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProposedHeaderItem {
    pub name: String,
    /// Without what may be secret.
    pub value: String,
    pub goes: bool,
    /// Whether it can be chosen.
    pub can_go: bool,
}

impl From<&ProposedHeader> for ProposedHeaderItem {
    fn from(header: &ProposedHeader) -> Self {
        Self {
            name: header.name.clone(),
            value: header.value.clone(),
            goes: header.goes,
            can_go: header.can_go,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WhyHiddenItem {
    MayBeSecret,
    /// The request was sent with it: it is never shown.
    OfTheSend,
}

impl From<WhyHidden> for WhyHiddenItem {
    fn from(why: WhyHidden) -> Self {
        match why {
            WhyHidden::MayBeSecret => Self::MayBeSecret,
            WhyHidden::OfTheSend => Self::OfTheSend,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HiddenPlaceItem {
    /// What it is shown by. What is secret inside it has its own place, once it is shown.
    pub number: u32,
    /// Empty: nothing says what it is.
    pub name: String,
    /// Of the body, from 1.
    #[specta(type = Number)]
    pub line: u64,
    pub why: WhyHiddenItem,
    pub is_shown: bool,
}

impl From<&HiddenPlace> for HiddenPlaceItem {
    fn from(place: &HiddenPlace) -> Self {
        Self {
            // The core never shows one that has none.
            number: u32::try_from(place.number).unwrap_or(u32::MAX),
            name: place.name.clone(),
            line: place.line,
            why: place.why.into(),
            is_shown: place.is_shown,
        }
    }
}

/// A text that the person hid, and in how many places it was. It has no `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HiddenTextItem {
    pub text: String,
    /// None: it goes on as it was, if it is there at all.
    pub places: u32,
}

impl From<&HiddenText> for HiddenTextItem {
    fn from(hidden: &HiddenText) -> Self {
        Self {
            text: hidden.text.clone(),
            places: u32::try_from(hidden.places).unwrap_or(u32::MAX),
        }
    }
}

/// What would be written, for the person to say yes to. It has no `Debug`: what was hidden may be
/// secret.
#[derive(Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProposedItem {
    /// The number that its body is read by, and that it is saved by. It is kept until
    /// `forget_send`.
    pub send: u32,
    /// What it could be called: its status, and nothing of what the server says of it.
    pub name: String,
    /// How long its body is. `null`: it has none.
    pub body: Option<SizeItem>,
    pub headers: Vec<ProposedHeaderItem>,
    pub hidden: Vec<HiddenPlaceItem>,
    pub also: Vec<HiddenTextItem>,
    /// What its file takes.
    #[specta(type = Number)]
    pub bytes: u64,
    /// The guarded environment that it was sent in.
    pub guarded: Option<String>,
}

fn item_of(send: u32, proposed: &Proposed, state: &SendState) -> ProposedItem {
    let body = match state {
        SendState::Done(answer) if !answer.body.is_empty() => Some(SizeItem {
            length: answer.body.len(),
            rows: answer.body.rows(),
        }),
        SendState::Done(_)
        | SendState::Preparing
        | SendState::Connecting { .. }
        | SendState::Asking(_)
        | SendState::Waiting
        | SendState::Downloading { .. }
        | SendState::Failed(_)
        | SendState::Cancelled => None,
    };
    ProposedItem {
        send,
        name: proposed.name(),
        body,
        headers: proposed.headers.iter().map(Into::into).collect(),
        hidden: proposed.hidden.iter().map(Into::into).collect(),
        also: proposed.also.iter().map(Into::into).collect(),
        bytes: proposed.bytes,
        guarded: proposed.guarded.clone(),
    }
}

#[command]
pub async fn list_examples(
    request: String,
    requests: State<'_, Requests>,
) -> CmdResult<ExamplesItem> {
    on_files(&requests, move |files, _| {
        let found = files.examples(&request)?;
        Ok(ExamplesItem {
            examples: found.examples.iter().map(Into::into).collect(),
            problems: found.problems.iter().map(Into::into).collect(),
        })
    })
    .await
}

/// What an example says, to be read as an answer until `forget_send`; `null` when it is not there.
/// Nothing is sent.
#[command]
pub async fn see_example(
    request: String,
    own: String,
    requests: State<'_, Requests>,
    sends: State<'_, Sends>,
) -> CmdResult<Option<SeenExampleItem>> {
    let asked = own.clone();
    let seen = on_files(&requests, move |files, _| {
        Ok(files.see_example(&request, &asked)?)
    })
    .await?;
    Ok(seen.map(|seen| SeenExampleItem {
        own,
        name: seen.name,
        description: seen.description,
        state: (&seen.state).into(),
        send: sends.recall(seen.state),
    }))
}

/// What the answer of `send`, one that the tab just got, would be as an example. Nothing is
/// written.
#[command]
pub async fn propose_example(
    send: u32,
    choice: ExampleChoiceItem,
    sends: State<'_, Sends>,
) -> CmdResult<ProposedItem> {
    let (trace, state) = sends.to_propose(send)?;
    let choice = choice.into();
    let (proposed, state) = blocking(move || {
        let proposed = propose(&trace, &state, &choice)?;
        let state = proposed.state().map_err(NotProposed::from)?;
        Ok((Arc::new(proposed), state))
    })
    .await?;
    let send = sends.proposed(proposed.clone(), state.clone());
    Ok(item_of(send, &proposed, &state))
}

/// Writes the proposal `proposed` as an example of the request, as the person saw it, and answers
/// with the name of its file.
#[command]
pub async fn save_example(
    request: String,
    proposed: u32,
    name: String,
    requests: State<'_, Requests>,
    sends: State<'_, Sends>,
) -> CmdResult<String> {
    let proposed = sends.proposal(proposed)?;
    on_files(&requests, move |files, _| {
        Ok(files.save_example(&request, &name, &proposed)?)
    })
    .await
}

#[command]
pub async fn delete_example(
    request: String,
    own: String,
    requests: State<'_, Requests>,
) -> CmdResult<()> {
    on_files(&requests, move |files, _| {
        Ok(files.delete_example(&request, &own)?)
    })
    .await
}
