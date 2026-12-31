//! What of an answer goes in an example, which is a file of a repository: git does not forget. Of
//! its headers, only the ones that the person chose; and its body without what may be secret, by the
//! rules of the history, nor the secrets of its send. Kept apart so that a change here needs a
//! person (`.github/CODEOWNERS`).

use std::collections::BTreeSet;
use std::io;
use std::ops::Range;

use super::as_an_answer;
use super::redacted_cookies::{self, cookies_of, names_in_json, names_in_xml};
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
        let (text, places) = Reading::of(kind, &text).without_secrets(&secrets, choice);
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
        // A header can be called as a word that a cookie says.
        let whole = 0..name.len();
        let is_known_in_name = !secrets.known.places_in(name).is_empty()
            || !redacted_cookies::places_in(&secrets.cookies, name, &[whole]).is_empty();
        let is_secret_in_name = told_name != *name || is_known_in_name;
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

/// A body as it is read. It can have thousands of places: none makes the whole be read again.
struct Reading<'a> {
    kind: Kind,
    text: &'a str,
    /// Each string of a JSON, with its quotes, and each other value, in order.
    pieces: Vec<Range<usize>>,
}

impl<'a> Reading<'a> {
    fn of(kind: Kind, text: &'a str) -> Self {
        let pieces = match kind {
            Kind::Json => pieces_of_json(text),
            Kind::Xml | Kind::Text => Vec::new(),
        };
        Self { kind, text, pieces }
    }

    /// The text without what may be secret in it and what the person hid, and every place where
    /// something may be.
    fn without_secrets(&self, secrets: &Secrets, choice: &Choice) -> (String, Vec<HiddenPlace>) {
        let text = self.text;
        let places = self.places_in(secrets);
        let (mut cuts, mut told) = (Vec::new(), Vec::new());
        decide(&places, choice, &mut cuts, &mut told);
        for asked in asked(&choice.also) {
            for found in places_of(text, asked) {
                cuts.extend(self.cuts_of(found.at));
            }
        }
        let cuts = together(cuts);
        let (now, lines) = written_without(text, &cuts);
        let ends: Vec<usize> = text.match_indices('\n').map(|(at, _)| at).collect();
        let line_of = |at: usize| {
            let before = ends.partition_point(|end| *end < at) as u64;
            // What is hidden before it may have had some lines.
            let hidden = lines.partition_point(|(end, _)| *end <= at);
            let lost = hidden.checked_sub(1).map_or(0, |last| lines[last].1);
            before + 1 - lost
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

    /// Each place of the text where something may be secret, once and in order.
    fn places_in(&self, secrets: &Secrets) -> Vec<Place> {
        let text = self.text;
        let names = match self.kind {
            Kind::Json => names_in_json(text),
            Kind::Xml => names_in_xml(text),
            Kind::Text => Vec::new(),
        };
        let cookies = redacted_cookies::places_in(&secrets.cookies, text, &names);
        let may_be = secrets_in(text, cookies);
        let mut all: Vec<Place> = may_be
            .iter()
            .flat_map(|inner| self.places_with(inner))
            .collect();
        for found in secrets.known.places_in(text) {
            let cuts = self.cuts_of(found.at).into_iter();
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

    /// `inner`, and what is inside it, as they are taken out of the text.
    fn places_with(&self, inner: &Inner) -> Vec<Place> {
        let inside = inner.inside.iter();
        let inside: Vec<Place> = inside.flat_map(|one| self.places_with(one)).collect();
        let cuts = self.cuts_of(inner.at.clone()).into_iter();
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

    /// What is taken out of the text so that nothing of `at` is left. A JSON goes on being one: what
    /// is hidden there is a whole value, or a part of a string.
    fn cuts_of(&self, at: Range<usize>) -> Vec<Cut> {
        match self.kind {
            Kind::Json => self.cuts_in_json(&at),
            Kind::Xml | Kind::Text => {
                let slice = &self.text[at.clone()];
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

    /// The values and the parts of strings of a JSON that have something of `wanted`.
    fn cuts_in_json(&self, wanted: &Range<usize>) -> Vec<Cut> {
        let first = self.pieces.partition_point(|one| one.end <= wanted.start);
        let pieces = self.pieces[first..].iter();
        let pieces = pieces.take_while(|one| one.start < wanted.end);
        let cuts = pieces.filter_map(|one| {
            let is_all = wanted.start <= one.start && one.end <= wanted.end;
            // A part of a number says the rest of it.
            if is_all || self.text.as_bytes()[one.start] != b'"' {
                return Some(Cut {
                    at: one.clone(),
                    is_whole: true,
                });
            }
            let part = part_of_string(self.text, one.start + 1..one.end - 1, wanted);
            (!part.is_empty()).then_some(Cut {
                at: part,
                is_whole: false,
            })
        });
        cuts.collect()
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
/// how many lines went with it and with the ones before it.
fn written_without(text: &str, cuts: &[Cut]) -> (String, Vec<(usize, u64)>) {
    let mut now = String::with_capacity(text.len());
    let mut lines = Vec::new();
    let (mut from, mut lost) = (0, 0);
    for Cut { at, is_whole } in cuts {
        now.push_str(&text[from..at.start]);
        if *is_whole {
            now.push('"');
            now.push_str(MARK);
            now.push('"');
        } else {
            now.push_str(MARK);
        }
        lost += lines_in(&text[at.clone()]);
        lines.push((at.end, lost));
        from = at.end;
    }
    now.push_str(&text[from..]);
    (now, lines)
}

fn lines_in(text: &str) -> u64 {
    text.bytes().filter(|byte| *byte == b'\n').count() as u64
}

/// Where `text`, a JSON that is well written, has each string, with its quotes, and each other
/// value. What is between them says nothing.
fn pieces_of_json(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut pieces = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        match bytes[at] {
            b'"' => at = end_of_string(bytes, start),
            byte if byte.is_ascii_whitespace() || b"{}[],:".contains(&byte) => {
                at += 1;
                continue;
            }
            _ => {
                let ends = |byte: &u8| byte.is_ascii_whitespace() || b"{}[],:\"".contains(byte);
                let rest = &bytes[start..];
                at = start + rest.iter().position(ends).unwrap_or(rest.len());
            }
        }
        pieces.push(start..at);
    }
    pieces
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

/// Where a letter of `inside`, which is in a string of a JSON, starts: the one that has `at`, or one
/// that is just before it.
fn start_of_letter(text: &str, inside: &Range<usize>, at: usize) -> usize {
    /// The longest one is `\u0041`.
    const LONGEST: usize = 6;
    let bytes = text.as_bytes();
    let at = at.clamp(inside.start, inside.end);
    let near = (at + 1).saturating_sub(LONGEST).max(inside.start);
    let Some(mark) = (near..at).find(|at| bytes[*at] == b'\\') else {
        return (near..=at)
            .rfind(|at| text.is_char_boundary(*at))
            .unwrap_or(inside.start);
    };
    // With many together, only the first one is known to start a letter.
    let together = bytes[inside.start..mark].iter().rev();
    mark - together.take_while(|byte| **byte == b'\\').count()
}

/// What of `inside`, which is in a string of a JSON, has something of `wanted`: whole letters, and
/// one that is written with a `\` is one.
fn part_of_string(text: &str, inside: Range<usize>, wanted: &Range<usize>) -> Range<usize> {
    let bytes = text.as_bytes();
    let (mut from, mut to) = (None, inside.start);
    let mut at = start_of_letter(text, &inside, wanted.start);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Wherever it starts to read, it takes the same letters as from the start of the string.
    #[test]
    fn a_part_of_a_string_has_whole_letters() {
        let text = r#""a\\\u00e9é\\\\u0041\"\n名\ud83d\ude00\\""#;
        let inside = 1..text.len() - 1;
        // Where each letter starts, read from the first one.
        let mut starts = vec![inside.start];
        while let Some(at) = starts.last().copied().filter(|at| *at < inside.end) {
            let rest = &text[at..];
            starts.push(
                at + match rest.as_bytes() {
                    [b'\\', b'u', ..] => 6,
                    [b'\\', ..] => 2,
                    _ => rest.chars().next().map_or(1, char::len_utf8),
                },
            );
        }
        for from in inside.clone() {
            for to in from + 1..=inside.end {
                let first = starts.iter().rfind(|at| **at <= from).copied();
                let last = starts.iter().find(|at| **at >= to).copied();
                let part = part_of_string(text, inside.clone(), &(from..to));
                assert_eq!(
                    (Some(part.start), Some(part.end)),
                    (first, last),
                    "{from}..{to}"
                );
            }
        }
    }
}
