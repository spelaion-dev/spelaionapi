//! Finding a part of a body by its path: JSONPath in JSON (RFC 9535) and XPath 1.0 in XML. It is
//! the one place that does, for whatever needs a part of an answer.
//!
//! A path comes from a person or from a team's file, and a body from any server: neither can take
//! more than its share of time or of memory, and whoever asks can stop it (`Stop`).
//!
//! It can take a while: outside a test, call it where blocking is allowed.

mod json;
mod recent;
mod tree;
mod xml;
mod xpath;

use std::cell::Cell;
use std::io;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::body::{Body, Format, Joining, NotFormatted};
use json::JsonPath;
pub(crate) use json::Number;
pub use recent::{KeptAs, RecentPath, keep_path, moved_paths, recent_paths};
pub(crate) use tree::{Id, Kind, Tree, unquoted};
use xml::{Piece, XmlPath};

/// The longest path, in characters.
pub const MAX_PATH: usize = 2000;

/// The longest body that a path is looked for in: it is read whole into memory meanwhile.
const MOST_BYTES: u64 = 256 * 1024 * 1024;

/// A path that is well written.
#[derive(Debug, Clone)]
pub struct BodyPath {
    kind: PathKind,
}

#[derive(Debug, Clone)]
enum PathKind {
    Json(JsonPath),
    Xml(XmlPath),
}

/// What is wrong with a path, and where.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{mistake}")]
pub struct PathProblem {
    /// How many bytes of it are right. `None`: it is not known.
    pub at: Option<usize>,
    pub mistake: Mistake,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Mistake {
    #[error("the path is empty")]
    Empty,
    #[error("a path has {MAX_PATH} characters at the most")]
    TooLong,
    #[error("the path is not well written")]
    Written,
    #[error("there is no function {name}")]
    Function { name: String },
    #[error("a path has no variables here")]
    Variable,
    #[error("the path has too many things one inside another")]
    TooDeep,
}

/// Why nothing is known of what a path finds. Finding nothing is not a problem.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotFound {
    #[error("it was stopped")]
    Stopped,
    #[error("the body is not well written")]
    Malformed,
    #[error("the body is too long to look for a path in it")]
    TooLong,
    #[error("the body has too many things one inside another")]
    TooDeep,
    #[error("the path asks for too much of the body")]
    TooMany,
    /// Of an XPath, whose `at` first bytes are right.
    #[error("the body has no prefix {name}")]
    Prefix { name: String, at: usize },
    #[error("the path could not be followed: {detail}")]
    NotRun { detail: String },
    #[error("the body could not be read: {detail}")]
    NotRead { detail: String },
}

impl From<io::Error> for NotFound {
    fn from(error: io::Error) -> Self {
        let detail = error.to_string();
        Self::NotRead { detail }
    }
}

impl From<NotFormatted> for NotFound {
    fn from(problem: NotFormatted) -> Self {
        match problem {
            NotFormatted::NotOne | NotFormatted::Malformed => Self::Malformed,
            NotFormatted::TooLong => Self::TooLong,
            NotFormatted::NotKept { detail } => Self::NotRead { detail },
        }
    }
}

/// Stops a search from somewhere else. Its clones are the same one.
#[derive(Debug, Clone, Default)]
pub struct Stop {
    is_stopped: Arc<AtomicBool>,
}

impl Stop {
    pub fn stop(&self) {
        self.is_stopped.store(true, Ordering::Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.is_stopped.load(Ordering::Relaxed)
    }
}

/// Asks now and then whether to stop: every time would cost more than what is being done.
pub(crate) struct Watch {
    stop: Stop,
    looks: Cell<u32>,
}

impl Watch {
    pub fn new(stop: &Stop) -> Self {
        Self {
            stop: stop.clone(),
            looks: Cell::new(0),
        }
    }

    pub fn look(&self) -> Result<(), NotFound> {
        let looks = self.looks.get().wrapping_add(1);
        self.looks.set(looks);
        if looks.is_multiple_of(4096) {
            self.now()
        } else {
            Ok(())
        }
    }

    fn now(&self) -> Result<(), NotFound> {
        if self.stop.is_stopped() {
            Err(NotFound::Stopped)
        } else {
            Ok(())
        }
    }
}

impl BodyPath {
    /// A JSONPath for JSON, an XPath for XML.
    pub fn read(text: &str, format: Format) -> Result<Self, PathProblem> {
        let is_wrong = |mistake| PathProblem { at: None, mistake };
        let after = text.trim_start();
        // The library takes no space around a path, which is easily pasted with it.
        let before = text.len() - after.len();
        let text = after.trim_end();
        if text.is_empty() {
            return Err(is_wrong(Mistake::Empty));
        }
        if text.chars().count() > MAX_PATH {
            return Err(is_wrong(Mistake::TooLong));
        }
        let kind = match format {
            Format::Json => JsonPath::read(text).map(PathKind::Json),
            Format::Xml => XmlPath::read(text).map(PathKind::Xml),
        };
        kind.map(|kind| Self { kind })
            .map_err(|problem| PathProblem {
                at: problem.at.map(|at| at + before),
                ..problem
            })
    }

    /// The values that it finds in a JSON, and whether it could only ever find one.
    pub(crate) fn find_in(
        &self,
        tree: &Tree<'_>,
        watch: &Watch,
    ) -> Result<(Vec<Id>, bool), NotFound> {
        match &self.kind {
            PathKind::Json(path) => Ok((path.find(tree, watch)?, path.finds_one())),
            // It is not read for a JSON.
            PathKind::Xml(_) => Err(NotFound::Malformed),
        }
    }
}

/// What a path found in a body, in its order.
pub struct Matches {
    text: Vec<u8>,
    found: Found,
}

enum Found {
    Json {
        places: Vec<Range<u32>>,
        /// The path can only ever find one.
        is_one: bool,
    },
    Xml(Vec<Piece>),
}

/// It may hold anything: `Debug` says how much.
impl std::fmt::Debug for Matches {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Matches").field(&self.len()).finish()
    }
}

impl Matches {
    pub fn len(&self) -> usize {
        match &self.found {
            Found::Json { places, .. } => places.len(),
            Found::Xml(pieces) => pieces.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// What the one at `index` says: a text of JSON without its quotes, what is inside an element
    /// without its tags, and anything else as it came.
    pub fn text(&self, index: usize) -> Option<String> {
        match &self.found {
            Found::Json { places, .. } => {
                let raw = &self.text[within(places.get(index)?)];
                Some(if raw.starts_with(b"\"") {
                    tree::unquoted(raw).into_owned()
                } else {
                    String::from_utf8_lossy(raw).into_owned()
                })
            }
            Found::Xml(pieces) => Some(match pieces.get(index)? {
                Piece::Markup(place) => {
                    let markup = String::from_utf8_lossy(&self.text[place.clone()]);
                    xml::text_of(&markup).into_owned()
                }
                Piece::Text(text) => text.clone(),
            }),
        }
    }

    /// Whether the one at `index` is the `null` of JSON, which `text` does not tell from a text.
    pub fn is_null(&self, index: usize) -> bool {
        match &self.found {
            Found::Json { places, .. } => {
                let raw = places.get(index).map(|place| &self.text[within(place)]);
                raw == Some(b"null")
            }
            Found::Xml(_) => false,
        }
    }

    /// All of it laid out to be read, as another body. What a path of JSON can find several of is a
    /// list, though it found one; in XML, one goes after another.
    pub fn laid_out(&self, stop: &Stop) -> Result<Body, NotFound> {
        let watch = Watch::new(stop);
        let mut to = Joining::new();
        match &self.found {
            Found::Json { places, is_one } => {
                if places.is_empty() {
                    return Ok(to.finish()?);
                }
                let mut value = to.layout(Format::Json);
                if !is_one {
                    value.read(b"[")?;
                }
                for (at, place) in places.iter().enumerate() {
                    watch.look()?;
                    if at > 0 {
                        value.read(b",")?;
                    }
                    value.read(&self.text[within(place)])?;
                }
                if !is_one {
                    value.read(b"]")?;
                }
                value.end()?;
            }
            Found::Xml(pieces) => {
                for (at, piece) in pieces.iter().enumerate() {
                    watch.look()?;
                    if at > 0 {
                        to.put(b"\n")?;
                    }
                    match piece {
                        Piece::Markup(place) => {
                            let mut markup = to.layout(Format::Xml);
                            markup.read(&self.text[place.clone()])?;
                            markup.end()?;
                        }
                        Piece::Text(text) => to.put(text.as_bytes())?,
                    }
                }
            }
        }
        Ok(to.finish()?)
    }
}

fn within(place: &Range<u32>) -> Range<usize> {
    place.start as usize..place.end as usize
}

/// A body of XML as text. What is not UTF-8 is `U+FFFD`, as it is shown.
fn xml_text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

impl Body {
    /// The whole of it, when it is not too long to be read at once.
    pub(crate) fn whole(&self) -> Result<Vec<u8>, NotFound> {
        if self.len() > MOST_BYTES {
            return Err(NotFound::TooLong);
        }
        // It fits: it is no more than `MOST_BYTES`.
        Ok(self.bytes(0, self.len() as usize)?)
    }

    /// What `path` finds in it.
    pub fn matches(&self, path: &BodyPath, stop: &Stop) -> Result<Matches, NotFound> {
        let watch = Watch::new(stop);
        watch.now()?;
        let text = self.whole()?;
        match &path.kind {
            PathKind::Json(path) => {
                let tree = Tree::read(&text, &watch)?;
                let place = |id| {
                    let place = tree.place(id);
                    // They fit: the tree keeps them in 32 bits.
                    place.start as u32..place.end as u32
                };
                let places: Vec<_> = path.find(&tree, &watch)?.into_iter().map(place).collect();
                let is_one = path.finds_one() && places.len() < 2;
                let found = Found::Json { places, is_one };
                Ok(Matches { text, found })
            }
            PathKind::Xml(path) => {
                let text = xml_text(text);
                let found = Found::Xml(path.find(&text, &watch)?);
                let text = text.into_bytes();
                Ok(Matches { text, found })
            }
        }
    }

    /// The way from the root to what is at `column` of `row`, counted as UTF-16 does: each step is
    /// a part of a path, and all of them together are the path. `None`: nothing is there.
    pub fn way_to(
        &self,
        format: Format,
        row: u64,
        column: usize,
    ) -> Result<Option<Vec<String>>, NotFound> {
        let Some(offset) = self.offset_at(row, column)? else {
            return Ok(None);
        };
        let text = self.whole()?;
        match format {
            Format::Json => {
                let tree = Tree::read(&text, &Watch::new(&Stop::default()))?;
                Ok(json::steps_to(&tree, offset as usize))
            }
            Format::Xml => {
                // What is not UTF-8 is longer once it is text.
                let offset = String::from_utf8_lossy(&text[..offset as usize]).len();
                xml::steps_to(&xml_text(text), offset)
            }
        }
    }
}

#[cfg(test)]
mod tests;
