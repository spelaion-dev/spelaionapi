//! What a request takes of its answer for the ones sent after it (`docs/capture.md`), with no
//! script: a value of a JSON or an XML body, a header, a cookie, the body or the status.
//!
//! The answer is somebody else's and the request may be a team's: neither can take more than its
//! share of time or of memory. It can take a while: outside a test, call it where blocking is
//! allowed.

mod captured_secrets;
mod capturing;

use std::fmt;

use regex::{Regex, RegexBuilder};

use crate::body::{Body, Format};
use crate::collections::{Capture, CaptureFrom, RequestProblem, is_token, variables_in};
use crate::paths::{BodyPath, Mistake, NotFound, PathProblem, Stop};
use crate::send::Head;

pub use captured_secrets::Captures;
pub(crate) use captured_secrets::{Captured, CapturedNow, Place, Whose, may_be_shown};
pub use capturing::{CaptureResult, Capturing, ShownValue};

/// The longest value that is taken, in bytes: a token, not a document.
pub const LONGEST_VALUE: usize = 64 * 1024;

/// The longest body that a regular expression is looked for in, in bytes.
pub const LONGEST_SEARCHED: usize = 1024 * 1024;

/// The longest regular expression, in characters.
const LONGEST_PATTERN: usize = 2000;

/// What one can take of memory once it is read, in bytes. `[\w-]{36}` takes 1.8 MB, as `\w` is
/// every letter there is. The library never goes back on what it read: the time that one takes
/// grows with this and with the text, and no more.
const LARGEST_PATTERN: usize = 2 * 1024 * 1024;

/// A value that was taken. `Debug` does not show it: it may be a session.
#[derive(Clone, PartialEq, Eq)]
pub struct Taken {
    value: String,
    /// How many there were: this is the first.
    pub found: usize,
}

impl Taken {
    pub fn value(&self) -> &str {
        &self.value
    }
}

impl fmt::Debug for Taken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Taken")
            .field("found", &self.found)
            .finish_non_exhaustive()
    }
}

/// Why there is no value. It says nothing of what the answer has.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotTaken {
    #[error("the answer has nothing there")]
    NotThere,
    #[error("the answer has `null` there")]
    Null,
    #[error("the regular expression finds nothing in what is there")]
    NoMatch,
    #[error("the body of the answer is not JSON")]
    NotJson,
    #[error("the body of the answer is not XML")]
    NotXml,
    #[error("the body has no prefix {name}")]
    NoPrefix { name: String },
    #[error("what is there is too long: at most, {} KiB", LONGEST_VALUE / 1024)]
    ValueTooLong,
    #[error("the body is too long to look for it there")]
    BodyTooLong,
    #[error("the body has too many things one inside another")]
    BodyTooDeep,
    #[error("the path asks for too much of the body")]
    TooMuch,
    #[error("the path could not be followed")]
    NotFollowed,
    #[error("it took too long, and it was stopped")]
    Stopped,
    #[error("the body could not be read")]
    NotRead,
}

/// What a capture says, ready to be looked for in an answer.
#[derive(Debug, Clone)]
pub struct ToTake {
    from: From,
    part: Option<Regex>,
}

#[derive(Debug, Clone)]
enum From {
    Path(BodyPath, Format),
    /// In lower case.
    Header(String),
    Cookie(String),
    Body,
    Status,
}

impl ToTake {
    /// If it cannot be looked for, which field of it is wrong, and why.
    pub fn read(capture: &Capture) -> Result<Self, (&'static str, RequestProblem)> {
        let at = |text: &str| match variables_in(text) {
            (0, _) => Ok(text.to_owned()),
            _ => Err(("at", RequestProblem::VariableInCapture)),
        };
        let path = |text: &str, format| {
            let path = BodyPath::read(&at(text)?, format);
            let path = path.map_err(|problem| ("at", wrong_path(&problem)))?;
            Ok(From::Path(path, format))
        };
        let name = |text: &str, problem| match at(text)? {
            name if is_token(&name) => Ok(name),
            _ => Err(("at", problem)),
        };
        let from = match &capture.from {
            CaptureFrom::Json { at } => path(at, Format::Json)?,
            CaptureFrom::Xml { at } => path(at, Format::Xml)?,
            CaptureFrom::Header { at } => {
                From::Header(name(at, RequestProblem::NotHeaderName)?.to_ascii_lowercase())
            }
            CaptureFrom::Cookie { at } => From::Cookie(name(at, RequestProblem::NotCookieName)?),
            CaptureFrom::Body => From::Body,
            CaptureFrom::Status => From::Status,
        };
        let part = capture.matches.as_deref().map(pattern).transpose();
        let part = part.map_err(|problem| ("matches", problem))?;
        Ok(Self { from, part })
    }

    pub fn take(&self, head: &Head, body: &Body, stop: &Stop) -> Result<Taken, NotTaken> {
        let first = |mut all: Vec<&str>| {
            let found = all.len();
            all.truncate(1);
            let value = all.pop().ok_or(NotTaken::NotThere)?.to_owned();
            Ok(Taken { value, found })
        };
        let whole = |value| Ok(Taken { value, found: 1 });
        let taken = match &self.from {
            From::Path(path, format) => follow(path, *format, body, stop),
            From::Header(name) => first(values(head, name).collect()),
            // A server that sets one twice leaves its client with the last.
            From::Cookie(name) => {
                let own = values(head, "set-cookie").filter_map(|text| {
                    let (said, value) = text.split(';').next()?.split_once('=')?;
                    (said.trim() == name).then(|| value.trim())
                });
                first(own.last().into_iter().collect())
            }
            From::Status => whole(head.status.to_string()),
            From::Body => whole(self.text(body)?),
        }?;
        let value = match &self.part {
            Some(pattern) => part_of(&taken.value, pattern).ok_or(NotTaken::NoMatch)?,
            None => taken.value,
        };
        if value.len() > LONGEST_VALUE {
            return Err(NotTaken::ValueTooLong);
        }
        Ok(Taken { value, ..taken })
    }

    /// The whole body, when it is not longer than what will be made of it.
    fn text(&self, body: &Body) -> Result<String, NotTaken> {
        let (most, too_long) = match self.part {
            Some(_) => (LONGEST_SEARCHED, NotTaken::BodyTooLong),
            None => (LONGEST_VALUE, NotTaken::ValueTooLong),
        };
        let length = usize::try_from(body.len()).unwrap_or(usize::MAX);
        if length > most {
            return Err(too_long);
        }
        let bytes = body.bytes(0, length).map_err(|_| NotTaken::NotRead)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn wrong_path(problem: &PathProblem) -> RequestProblem {
    match problem.mistake {
        Mistake::Function { .. } => RequestProblem::NoSuchFunction,
        Mistake::Variable => RequestProblem::VariableInCapture,
        Mistake::Empty | Mistake::TooLong | Mistake::Written | Mistake::TooDeep => {
            RequestProblem::NotPath
        }
    }
}

fn pattern(text: &str) -> Result<Regex, RequestProblem> {
    if variables_in(text).0 > 0 {
        return Err(RequestProblem::VariableInCapture);
    }
    if text.chars().count() > LONGEST_PATTERN {
        return Err(RequestProblem::NotPattern);
    }
    let mut pattern = RegexBuilder::new(text);
    let pattern = pattern.size_limit(LARGEST_PATTERN).build();
    pattern.map_err(|_| RequestProblem::NotPattern)
}

fn values<'a>(head: &'a Head, name: &str) -> impl Iterator<Item = &'a str> {
    let own = head.headers.iter().filter(move |(own, _)| own == name);
    own.map(|(_, value)| value.as_str())
}

fn follow(path: &BodyPath, format: Format, body: &Body, stop: &Stop) -> Result<Taken, NotTaken> {
    let matches = body.matches(path, stop).map_err(|why| match why {
        NotFound::Stopped => NotTaken::Stopped,
        NotFound::Malformed => match format {
            Format::Json => NotTaken::NotJson,
            Format::Xml => NotTaken::NotXml,
        },
        NotFound::TooLong => NotTaken::BodyTooLong,
        NotFound::TooDeep => NotTaken::BodyTooDeep,
        NotFound::TooMany => NotTaken::TooMuch,
        NotFound::Prefix { name, .. } => NotTaken::NoPrefix { name },
        // What the library or the system says of it may have a part of the body.
        NotFound::NotRun { .. } => NotTaken::NotFollowed,
        NotFound::NotRead { .. } => NotTaken::NotRead,
    })?;
    if matches.is_null(0) {
        return Err(NotTaken::Null);
    }
    let value = matches.text(0).ok_or(NotTaken::NotThere)?;
    let found = matches.len();
    Ok(Taken { value, found })
}

/// What the first group that took part finds; with no group, all that the expression finds.
fn part_of(text: &str, pattern: &Regex) -> Option<String> {
    let found = pattern.captures(text)?;
    let mut groups = found.iter().skip(1);
    let part = match groups.len() {
        0 => found.get(0),
        _ => groups.find_map(|group| group),
    };
    part.map(|part| part.as_str().to_owned())
}

#[cfg(test)]
mod tests;
