//! What of an answer goes in an example, which is a file of a repository: git does not forget. Of
//! its headers, only the ones that the person chose; and its body without what may be secret, by the
//! rules of the history, nor the secrets of its send. Kept apart so that a change here needs a
//! person (`.github/CODEOWNERS`).

use std::collections::BTreeSet;
use std::io;
use std::ops::Range;

use super::as_an_answer;
use super::redacted_inside::{Inner, secrets_in};
use crate::agents::is_in_pieces;
use crate::body::{Body, Format, Look};
use crate::collections::{Example, ExampleBody, ExampleContent, MOST_EXAMPLE, Row, with_lf};
use crate::history::Trace;
use crate::known_secrets::{KnownSecrets, places_of};
use crate::secrets::{Hiding, is_secret_name, name_to_tell};
use crate::send::{Answer, SendState, usual_reason};

/// What goes in the place of what is hidden.
pub(crate) const MARK: &str = "•••";

/// The one that goes unless the person says no.
const BY_DEFAULT: &str = "content-type";

/// Why an answer cannot be an example.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotProposed {
    #[error("there is no answer")]
    NoAnswer,
    #[error("a stream of events cannot be an example")]
    Stream,
    #[error("its body is not text in UTF-8: a secret could not be looked for in it")]
    NotText,
    #[error("it was sent with a secret that is too short to be looked for in the answer")]
    MayHaveSecret,
    #[error("an example takes at most 256 KiB")]
    TooLarge,
    /// A fault of this program, refused rather than written.
    #[error("a secret of the send would still be in it")]
    StillSecret,
    #[error("it could not be read: {detail}")]
    NotRead { detail: String },
}

impl From<io::Error> for NotProposed {
    fn from(error: io::Error) -> Self {
        Self::NotRead {
            detail: error.to_string(),
        }
    }
}

/// What the person changed of what is proposed. It has no `Debug`: what is hidden may be secret.
#[derive(Clone, Default)]
pub struct Choice {
    /// The headers that go, by their number. `None`: the ones that go by default.
    pub headers: Option<BTreeSet<usize>>,
    /// The places that are shown again, by their number. What is secret inside one goes on hidden
    /// until its own number is here too.
    pub shown: BTreeSet<usize>,
    /// The texts that are hidden too, wherever they are.
    pub also: Vec<String>,
}

/// A header of the answer. Its number is its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedHeader {
    pub name: String,
    /// Without what may be secret.
    pub value: String,
    pub goes: bool,
    /// Whether the person can choose it: one that may be secret never goes.
    pub can_go: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhyHidden {
    /// For what it is called or for its shape. The person can show it, when it is none.
    MayBeSecret,
    /// The request was sent with it. It is never shown.
    OfTheSend,
}

/// A place of the body that is hidden, or was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiddenPlace {
    /// What it is shown by. The ones inside a place are told once that one is shown, and have
    /// theirs from the start.
    pub number: usize,
    /// What it is called there, or what all that is secret in it is. Empty: nothing says it.
    pub name: String,
    /// In the text that would be written, from 1.
    pub line: u64,
    pub why: WhyHidden,
    pub is_shown: bool,
}

/// A text that the person hid, and in how many places it was: in none, it is not there as they
/// wrote it, or the server writes it in a way that nobody knows. It has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct HiddenText {
    pub text: String,
    /// Of what would be written: its body, and the headers that go.
    pub places: usize,
}

/// What would be written, whole: the person sees it, and says yes to it.
pub struct Proposed {
    example: Example,
    pub headers: Vec<ProposedHeader>,
    pub hidden: Vec<HiddenPlace>,
    /// Each text of `Choice::also`, but for the ones that are empty.
    pub also: Vec<HiddenText>,
    /// What its file takes.
    pub bytes: u64,
    /// The environment that it was sent in, when that one is guarded: what came back may have the
    /// data of real people.
    pub guarded: Option<String>,
}

impl Proposed {
    pub(crate) fn example(&self) -> &Example {
        &self.example
    }

    /// What it could be called. What the server says beside its status can be anything.
    pub fn name(&self) -> String {
        let status = self.example.status;
        format!("{status} {}", usual_reason(status))
            .trim_end()
            .to_owned()
    }

    /// To be read as an answer, before it is written.
    pub fn state(&self) -> io::Result<SendState> {
        let body = match &self.example.body {
            Some(
                ExampleBody::Json(ExampleContent::Text { text })
                | ExampleBody::Xml(ExampleContent::Text { text })
                | ExampleBody::Text(ExampleContent::Text { text }),
            ) => text.as_bytes(),
            // It is never proposed in a file.
            Some(
                ExampleBody::Json(ExampleContent::File { .. })
                | ExampleBody::Xml(ExampleContent::File { .. })
                | ExampleBody::Text(ExampleContent::File { .. })
                | ExampleBody::File { .. },
            )
            | None => &[],
        };
        as_an_answer(&self.example, body)
    }
}

/// The example that the answer in `state`, of the send of `trace`, would be with that `choice`.
/// The same one gives the same numbers.
pub fn propose(trace: &Trace, state: &SendState, choice: &Choice) -> Result<Proposed, NotProposed> {
    let SendState::Done(answer) = state else {
        return Err(NotProposed::NoAnswer);
    };
    if answer.events.is_some() {
        return Err(NotProposed::Stream);
    }
    // A body is written with its lines as on Linux, and it is looked for in that.
    let known = trace.known_after(state).in_lines();
    if !known.can_be_found() {
        return Err(NotProposed::MayHaveSecret);
    }
    let secrets = Secrets {
        known,
        cookies: cookies_of(answer),
    };
    let headers = headers_of(answer, &secrets, choice);
    let rows = headers.iter().filter(|header| header.goes);
    let mut example = Example::new(answer.head.status);
    example.headers = rows
        .map(|header| Row::new(header.name.clone(), header.value.clone()))
        .collect();
    // Whatever the person chose.
    let without = |text: &str| {
        if secrets.known.places_in(text).is_empty() {
            Ok(())
        } else {
            Err(NotProposed::StillSecret)
        }
    };
    for row in &example.headers {
        without(&row.name)?;
        without(row.value.as_deref().unwrap_or_default())?;
    }
    let mut hidden = Vec::new();
    let mut also: Vec<HiddenText> = asked(&choice.also)
        .map(|text| HiddenText {
            text: text.clone(),
            places: 0,
        })
        .collect();
    for (number, (_, value)) in answer.head.headers.iter().enumerate() {
        if headers[number].goes {
            for one in &mut also {
                one.places += places_of(value, &one.text).len();
            }
        }
    }
    if let Some((kind, text)) = text_of(answer, &secrets)? {
        for one in &mut also {
            one.places += places_of(&text, &one.text).len();
        }
        let (text, places) = kind.without_secrets(&text, &secrets, choice);
        without(&text)?;
        hidden = places;
        let content = ExampleContent::Text { text };
        example.body = Some(match kind {
            Kind::Json => ExampleBody::Json(content),
            Kind::Xml => ExampleBody::Xml(content),
            Kind::Text => ExampleBody::Text(content),
        });
    }
    let bytes = example
        .bytes()
        .map_err(|detail| NotProposed::NotRead { detail })?;
    if bytes > MOST_EXAMPLE {
        return Err(NotProposed::TooLarge);
    }
    Ok(Proposed {
        example,
        headers,
        hidden,
        also,
        bytes,
        guarded: trace.guarded(),
    })
}

/// What an answer is looked at for. It has no `Debug`.
struct Secrets {
    /// Of its send.
    known: KnownSecrets,
    /// The ones that it gives: its body may say them too.
    cookies: KnownSecrets,
}

fn cookies_of(answer: &Answer) -> KnownSecrets {
    let mut cookies = KnownSecrets::default();
    let headers = answer.head.headers.iter();
    for (_, cookie) in headers.filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie")) {
        let pair = cookie.split(';').next().unwrap_or_default();
        let (name, value) = pair.split_once('=').unwrap_or(("", pair));
        // A body has it as it was before it was written for a cookie, or only a part of it.
        cookies.add_written(name.trim(), value);
    }
    cookies
}

fn headers_of(answer: &Answer, secrets: &Secrets, choice: &Choice) -> Vec<ProposedHeader> {
    let all = answer.head.headers.iter().enumerate();
    all.map(|(number, (name, value))| {
        let mut hiding = Hiding::new(MARK);
        let told_name = hiding.name(name, name);
        let is_known = |text: &str| {
            !secrets.known.places_in(text).is_empty() || !secrets.cookies.places_in(text).is_empty()
        };
        // A code that gives a session has any name in the address that somebody is sent to.
        let is_address = name.eq_ignore_ascii_case("location") && value.contains(['?', '#']);
        let is_secret_in_name = told_name != *name || is_known(name);
        let may_be_secret = is_secret_in_name
            || is_secret_name(name)
            || is_address
            || hiding.value(name, value) != *value
            || is_known(value);
        let goes = match &choice.headers {
            Some(chosen) => chosen.contains(&number),
            None => name.eq_ignore_ascii_case(BY_DEFAULT),
        };
        ProposedHeader {
            name: if is_secret_in_name {
                MARK.to_owned()
            } else {
                as_people_write_it(name)
            },
            value: if may_be_secret {
                MARK.to_owned()
            } else {
                without_texts(value, &choice.also)
            },
            goes: goes && !may_be_secret,
            can_go: !may_be_secret,
        }
    })
    .collect()
}

/// `content-type` is `Content-Type`: an answer's come in lower case.
fn as_people_write_it(name: &str) -> String {
    let mut starts = true;
    let letters = name.chars().map(|letter| {
        let now = if starts {
            letter.to_ascii_uppercase()
        } else {
            letter
        };
        starts = letter == '-';
        now
    });
    letters.collect()
}

/// The texts that the person hid, with none that is empty.
fn asked(also: &[String]) -> impl Iterator<Item = &String> {
    also.iter().filter(|text| !text.is_empty())
}

fn without_texts(value: &str, also: &[String]) -> String {
    let found = asked(also).flat_map(|text| places_of(value, text));
    let cuts = found.map(|found| Cut {
        at: found.at,
        is_whole: false,
    });
    written_without(value, &together(cuts.collect())).0
}

/// How the body of an example is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Json,
    Xml,
    Text,
}

/// The body of `answer` as it would be written with all that it has, and what it is. `None`: it has
/// none.
fn text_of(answer: &Answer, secrets: &Secrets) -> Result<Option<(Kind, String)>, NotProposed> {
    if answer.body.is_empty() {
        return Ok(None);
    }
    if answer.body.len() > MOST_EXAMPLE {
        return Err(NotProposed::TooLarge);
    }
    let look = answer.look();
    // It fits: it was asked before.
    let is_in_pieces = is_in_pieces(answer, answer.body.len() as usize);
    if answer.head.is_still_encoded() || is_in_pieces || matches!(look, Look::Picture(_)) {
        return Err(NotProposed::NotText);
    }
    let came = whole_text(&answer.body)?;
    let format = match look {
        Look::Formatted(format) => format,
        Look::Text | Look::Csv | Look::Picture(_) => return Ok(Some((Kind::Text, came))),
    };
    let laid_out = Body::of(came.as_bytes())?.laid_out(format);
    let Ok(laid_out) = laid_out else {
        // It is not what the server says.
        return Ok(Some((Kind::Text, came)));
    };
    let kind = match format {
        Format::Json => Kind::Json,
        Format::Xml => Kind::Xml,
    };
    if laid_out.len() > MOST_EXAMPLE {
        return Err(NotProposed::TooLarge);
    }
    let laid_out = whole_text(&laid_out)? + "\n";
    // A secret with spaces that the layout changed would not be found there.
    let found_in = |text: &str| secrets.known.places_in(text).len();
    if found_in(&laid_out) < found_in(&came) {
        return Ok(Some((kind, came)));
    }
    Ok(Some((kind, laid_out)))
}

fn whole_text(body: &Body) -> Result<String, NotProposed> {
    // It fits: it was asked before.
    let bytes = body.bytes(0, body.len() as usize)?;
    let text = String::from_utf8(bytes).map_err(|_| NotProposed::NotText)?;
    // Other encodings have them, and nothing would be found there.
    if text.contains('\0') {
        return Err(NotProposed::NotText);
    }
    Ok(with_lf(&text))
}

/// What is taken out of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Cut {
    at: Range<usize>,
    /// It is a whole value of a JSON, with its quotes when it has them: the mark needs its own.
    is_whole: bool,
}

/// What may be hidden, and why.
#[derive(Clone)]
struct Place {
    number: usize,
    cut: Cut,
    names: Vec<String>,
    why: WhyHidden,
    /// What goes on hidden once this one is shown.
    inside: Vec<Place>,
}

impl Kind {
    /// `text` without what may be secret in it and what the person hid, and every place where
    /// something may be.
    fn without_secrets(
        self,
        text: &str,
        secrets: &Secrets,
        choice: &Choice,
    ) -> (String, Vec<HiddenPlace>) {
        let places = self.places_in(text, secrets);
        let (mut cuts, mut told) = (Vec::new(), Vec::new());
        decide(&places, choice, &mut cuts, &mut told);
        for asked in asked(&choice.also) {
            for found in places_of(text, asked) {
                cuts.extend(self.cuts_of(text, found.at));
            }
        }
        let cuts = together(cuts);
        let (now, lines) = written_without(text, &cuts);
        let line_of = |at: usize| {
            // What is hidden before it may have had some lines.
            let lost = lines.iter().take_while(|(end, _)| *end <= at);
            let lost: u64 = lost.map(|(_, lines)| lines).sum();
            lines_in(&text[..at]) + 1 - lost
        };
        let told = told.into_iter().map(|(place, is_shown)| HiddenPlace {
            number: place.number,
            name: place.name(secrets),
            line: line_of(place.cut.at.start),
            why: place.why,
            is_shown,
        });
        (now, told.collect())
    }

    /// Each place of `text` where something may be secret, once and in order.
    fn places_in(self, text: &str, secrets: &Secrets) -> Vec<Place> {
        let may_be = secrets_in(text, secrets.cookies.places_in(text));
        let mut all: Vec<Place> = may_be
            .iter()
            .flat_map(|inner| self.places_with(text, inner))
            .collect();
        for found in secrets.known.places_in(text) {
            let cuts = self.cuts_of(text, found.at).into_iter();
            all.extend(cuts.map(|cut| Place {
                number: 0,
                cut,
                names: vec![found.name.clone()],
                why: WhyHidden::OfTheSend,
                inside: Vec::new(),
            }));
        }
        all.sort_by_key(|place| (place.cut.at.start, std::cmp::Reverse(place.cut.at.end)));
        let mut apart: Vec<Place> = Vec::new();
        for place in all {
            match apart.last_mut() {
                Some(last) if place.cut.at.start < last.cut.at.end => last.join(place),
                Some(_) | None => apart.push(place),
            }
        }
        number(&mut apart, &mut 0);
        apart
    }

    /// `inner`, and what is inside it, as they are taken out of `text`.
    fn places_with(self, text: &str, inner: &Inner) -> Vec<Place> {
        let inside = inner.inside.iter();
        let inside: Vec<Place> = inside.flat_map(|one| self.places_with(text, one)).collect();
        let cuts = self.cuts_of(text, inner.at.clone()).into_iter();
        let places = cuts.map(|cut| {
            let is_in =
                |one: &&Place| one.cut.at.start >= cut.at.start && one.cut.at.end <= cut.at.end;
            Place {
                number: 0,
                names: inner.names.clone(),
                why: WhyHidden::MayBeSecret,
                inside: inside.iter().filter(is_in).cloned().collect(),
                cut,
            }
        });
        places.collect()
    }

    /// What is taken out of `text` so that nothing of `at` is left. A JSON goes on being one: what
    /// is hidden there is a whole value, or a part of a string.
    fn cuts_of(self, text: &str, at: Range<usize>) -> Vec<Cut> {
        match self {
            Self::Json => cuts_in_json(text, &at),
            Self::Xml | Self::Text => {
                let slice = &text[at.clone()];
                let is_quoted = |quote: char| {
                    slice.len() > 1 && slice.starts_with(quote) && slice.ends_with(quote)
                };
                // The quotes of a text that is almost a JSON stay.
                let inner = if is_quoted('"') || is_quoted('\'') {
                    at.start + 1..at.end - 1
                } else {
                    at
                };
                let is_whole = false;
                vec![Cut {
                    at: inner,
                    is_whole,
                }]
            }
        }
    }
}

impl Place {
    /// With `other`, which starts inside it.
    fn join(&mut self, other: Self) {
        self.cut.join(&other.cut);
        if self.names.iter().all(String::is_empty) {
            self.names = other.names;
        }
        self.inside.extend(other.inside);
        // With one that is never shown inside, no part of it is.
        if other.why == WhyHidden::OfTheSend {
            self.why = WhyHidden::OfTheSend;
        }
    }

    /// What it is told by.
    fn name(&self, secrets: &Secrets) -> String {
        /// A text can have thousands.
        const MOST: usize = 3;
        let names = self.names.iter().filter(|name| !name.is_empty());
        let mut told: Vec<String> = names
            .clone()
            .take(MOST)
            .map(|name| secrets.known.out_of(&name_to_tell(name)))
            .collect();
        if names.count() > MOST {
            told.push("…".to_owned());
        }
        told.join(", ")
    }
}

/// Each one before the ones inside it: the same text gives the same numbers, whatever is shown.
fn number(places: &mut [Place], next: &mut usize) {
    for place in places {
        place.number = *next;
        *next += 1;
        number(&mut place.inside, next);
    }
}

/// What is taken out with `choice`, and what the person is told of: each place, and whether it is
/// shown. One that is shown goes on without what is secret inside it.
fn decide<'a>(
    places: &'a [Place],
    choice: &Choice,
    cuts: &mut Vec<Cut>,
    told: &mut Vec<(&'a Place, bool)>,
) {
    for place in places {
        let is_shown = match place.why {
            WhyHidden::MayBeSecret => choice.shown.contains(&place.number),
            WhyHidden::OfTheSend => false,
        };
        told.push((place, is_shown));
        if is_shown {
            decide(&place.inside, choice, cuts, told);
        } else {
            cuts.push(place.cut.clone());
        }
    }
}

impl Cut {
    /// With `other`, which starts inside it.
    fn join(&mut self, other: &Self) {
        self.is_whole |= other.is_whole;
        self.at.end = self.at.end.max(other.at.end);
    }
}

/// `cuts` in order, each place once.
fn together(mut cuts: Vec<Cut>) -> Vec<Cut> {
    cuts.sort_by_key(|cut| (cut.at.start, std::cmp::Reverse(cut.at.end)));
    let mut apart: Vec<Cut> = Vec::new();
    for cut in cuts {
        match apart.last_mut() {
            Some(last) if cut.at.start < last.at.end => last.join(&cut),
            Some(_) | None => apart.push(cut),
        }
    }
    apart
}

/// `text` with the mark in each of `cuts`, which are in order; and for each one, where it ends and
/// how many lines went with it.
fn written_without(text: &str, cuts: &[Cut]) -> (String, Vec<(usize, u64)>) {
    let mut now = String::with_capacity(text.len());
    let mut lines = Vec::new();
    let mut from = 0;
    for Cut { at, is_whole } in cuts {
        now.push_str(&text[from..at.start]);
        if *is_whole {
            now.push('"');
            now.push_str(MARK);
            now.push('"');
        } else {
            now.push_str(MARK);
        }
        lines.push((at.end, lines_in(&text[at.clone()])));
        from = at.end;
    }
    now.push_str(&text[from..]);
    (now, lines)
}

fn lines_in(text: &str) -> u64 {
    text.bytes().filter(|byte| *byte == b'\n').count() as u64
}

/// The values and the parts of strings of `text`, a JSON that is well written, that have something
/// of `wanted`. What is between them says nothing.
fn cuts_in_json(text: &str, wanted: &Range<usize>) -> Vec<Cut> {
    let bytes = text.as_bytes();
    let mut cuts = Vec::new();
    let mut at = 0;
    while at < bytes.len() && at < wanted.end {
        let start = at;
        match bytes[at] {
            b'"' => {
                let end = end_of_string(bytes, start);
                at = end;
                if end <= wanted.start {
                    continue;
                }
                if wanted.start <= start && end <= wanted.end {
                    cuts.push(Cut {
                        at: start..end,
                        is_whole: true,
                    });
                    continue;
                }
                let part = part_of_string(text, start + 1..end - 1, wanted);
                if !part.is_empty() {
                    cuts.push(Cut {
                        at: part,
                        is_whole: false,
                    });
                }
            }
            byte if byte.is_ascii_whitespace() || b"{}[],:".contains(&byte) => at += 1,
            _ => {
                let ends = |byte: &u8| byte.is_ascii_whitespace() || b"{}[],:\"".contains(byte);
                let rest = &bytes[start..];
                let end = start + rest.iter().position(ends).unwrap_or(rest.len());
                at = end;
                // A part of a number says the rest of it.
                if end > wanted.start {
                    cuts.push(Cut {
                        at: start..end,
                        is_whole: true,
                    });
                }
            }
        }
    }
    cuts
}

/// Past the string that starts at `start`.
fn end_of_string(bytes: &[u8], start: usize) -> usize {
    let mut at = start + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// What of `inside`, which is in a string of a JSON, has something of `wanted`: whole letters, and
/// one that is written with a `\` is one.
fn part_of_string(text: &str, inside: Range<usize>, wanted: &Range<usize>) -> Range<usize> {
    let bytes = text.as_bytes();
    let (mut from, mut to) = (None, inside.start);
    let mut at = inside.start;
    while at < inside.end && at < wanted.end {
        let len = match bytes[at] {
            b'\\' if bytes.get(at + 1) == Some(&b'u') => 6,
            b'\\' => 2,
            _ => text[at..].chars().next().map_or(1, char::len_utf8),
        };
        let end = (at + len).min(inside.end);
        if end > wanted.start {
            from = from.or(Some(at));
            to = end;
        }
        at = end;
    }
    from.map_or(inside.start..inside.start, |from| from..to)
}
