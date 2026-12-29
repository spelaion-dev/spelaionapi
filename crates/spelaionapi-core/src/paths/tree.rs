//! A body of JSON as the list of its values, with where each one is in the text. The text is not
//! copied: a number is cut from it with every digit that came.
//!
//! The values are in the order of the text, and each one says where what follows it starts. What
//! is inside a value is therefore one stretch of the list, however deep it goes, and nothing here
//! calls itself: a body can have any depth.

use std::borrow::Cow;

use super::{NotFound, Watch};
use crate::body::is_json_word;

/// How many values a body can have. Each one takes 24 bytes.
const MOST_VALUES: usize = 40_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Object,
    Array,
    Text,
    Number,
    True,
    False,
    Null,
}

/// The number of a value, in the order of the text.
pub(super) type Id = u32;

#[derive(Debug, Clone, Copy)]
struct Value {
    start: u32,
    end: u32,
    /// Where its name is, with its quotes. Empty: it has none.
    name: u32,
    name_end: u32,
    /// The first value that is not inside it.
    next: Id,
    kind: Kind,
}

pub(super) struct Tree<'a> {
    text: &'a [u8],
    values: Vec<Value>,
    /// More than one when the body has several, one after another.
    pub roots: Vec<Id>,
}

/// Reads the text a byte at a time, from where it is.
struct Reader<'a> {
    text: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    /// The next byte that is no space, without taking it.
    fn peek(&mut self) -> Option<u8> {
        while let Some(byte) = self.text.get(self.at) {
            if !matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
                return Some(*byte);
            }
            self.at += 1;
        }
        None
    }

    /// Goes past the text that starts here with its quote.
    fn quoted(&mut self) -> Result<(), NotFound> {
        self.at += 1;
        loop {
            match self.text.get(self.at) {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(());
                }
                Some(b'\\') => {
                    let digits = self.text.get(self.at + 2..self.at + 6);
                    self.at += match self.text.get(self.at + 1) {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => 2,
                        Some(b'u')
                            if digits.is_some_and(|it| it.iter().all(u8::is_ascii_hexdigit)) =>
                        {
                            6
                        }
                        _ => return Err(NotFound::Malformed),
                    };
                }
                Some(..0x20) | None => return Err(NotFound::Malformed),
                Some(_) => self.at += 1,
            }
        }
    }

    /// Goes past a number, `true`, `false` or `null`.
    fn word(&mut self) -> Result<Kind, NotFound> {
        let rest = &self.text[self.at..];
        let is_in =
            |byte: &u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'+' | b'E');
        let word = &rest[..rest.iter().take_while(|byte| is_in(byte)).count()];
        if !is_json_word(word) {
            return Err(NotFound::Malformed);
        }
        self.at += word.len();
        Ok(match word[0] {
            b't' => Kind::True,
            b'f' => Kind::False,
            b'n' => Kind::Null,
            _ => Kind::Number,
        })
    }
}

impl<'a> Tree<'a> {
    pub fn read(text: &'a [u8], watch: &Watch) -> Result<Self, NotFound> {
        // Every place in it is kept in 32 bits.
        if u32::try_from(text.len()).is_err() {
            return Err(NotFound::TooLong);
        }
        let mut tree = Self {
            text,
            values: Vec::new(),
            roots: Vec::new(),
        };
        let at = if text.starts_with(b"\xef\xbb\xbf") {
            3
        } else {
            0
        };
        let mut reader = Reader { text, at };
        let mut open: Vec<Id> = Vec::new();
        // Whether what is open can end here: it has nothing yet.
        let mut is_new = false;
        loop {
            watch.look()?;
            let Some(mut byte) = reader.peek() else {
                let is_whole = open.is_empty() && !tree.roots.is_empty();
                return is_whole.then_some(tree).ok_or(NotFound::Malformed);
            };
            let inside = open.last().map(|id| tree.values[*id as usize].kind);
            let ends = is_new && inside.is_some_and(|kind| byte == closing(kind));
            if !ends {
                let mut name = 0..0;
                if inside == Some(Kind::Object) {
                    if byte != b'"' {
                        return Err(NotFound::Malformed);
                    }
                    let from = reader.at;
                    reader.quoted()?;
                    name = from..reader.at;
                    if reader.peek() != Some(b':') {
                        return Err(NotFound::Malformed);
                    }
                    reader.at += 1;
                    byte = reader.peek().ok_or(NotFound::Malformed)?;
                }
                let start = reader.at;
                let kind = match byte {
                    b'{' | b'[' => {
                        reader.at += 1;
                        if byte == b'{' {
                            Kind::Object
                        } else {
                            Kind::Array
                        }
                    }
                    b'"' => {
                        reader.quoted()?;
                        Kind::Text
                    }
                    _ => reader.word()?,
                };
                if tree.values.len() == MOST_VALUES {
                    return Err(NotFound::TooLong);
                }
                // They all fit: the text does.
                let id = tree.values.len() as Id;
                tree.values.push(Value {
                    start: start as u32,
                    end: reader.at as u32,
                    name: name.start as u32,
                    name_end: name.end as u32,
                    next: id + 1,
                    kind,
                });
                if open.is_empty() {
                    tree.roots.push(id);
                }
                is_new = matches!(kind, Kind::Object | Kind::Array);
                if is_new {
                    open.push(id);
                    continue;
                }
            }
            // After a value: what ends here, and then a comma.
            is_new = false;
            while let Some(id) = open.last().copied() {
                let byte = reader.peek().ok_or(NotFound::Malformed)?;
                reader.at += 1;
                if byte == b',' {
                    break;
                }
                let next = tree.values.len() as Id;
                let value = &mut tree.values[id as usize];
                if byte != closing(value.kind) {
                    return Err(NotFound::Malformed);
                }
                value.end = reader.at as u32;
                value.next = next;
                open.pop();
            }
        }
    }

    pub fn kind(&self, id: Id) -> Kind {
        self.values[id as usize].kind
    }

    /// Where it is in the text.
    pub fn place(&self, id: Id) -> std::ops::Range<usize> {
        let value = &self.values[id as usize];
        value.start as usize..value.end as usize
    }

    /// As it came. Everything but a text is in ASCII, or has a text inside.
    pub fn raw(&self, id: Id) -> &'a [u8] {
        &self.text[self.place(id)]
    }

    /// The value and everything inside it, in the order of the text.
    pub fn whole(&self, id: Id) -> std::ops::Range<Id> {
        id..self.values[id as usize].next
    }

    /// What is right inside it.
    pub fn children(&self, id: Id) -> impl Iterator<Item = Id> {
        let end = self.values[id as usize].next;
        let mut at = id + 1;
        std::iter::from_fn(move || {
            let child = (at < end).then_some(at)?;
            at = self.values[child as usize].next;
            Some(child)
        })
    }

    /// What its name says, if it is inside an object.
    pub fn name(&self, id: Id) -> Cow<'a, str> {
        unquoted(self.quoted_name(id))
    }

    fn quoted_name(&self, id: Id) -> &'a [u8] {
        let value = &self.values[id as usize];
        &self.text[value.name as usize..value.name_end as usize]
    }

    /// Where it starts, with its name.
    pub fn start_with_name(&self, id: Id) -> usize {
        let value = &self.values[id as usize];
        if value.name == value.name_end {
            value.start as usize
        } else {
            value.name as usize
        }
    }

    fn is_named(&self, id: Id, name: &str) -> bool {
        let quoted = self.quoted_name(id);
        let inside = quoted.get(1..quoted.len().saturating_sub(1));
        let inside = inside.unwrap_or_default();
        if memchr::memchr(b'\\', inside).is_some() {
            return unquoted(quoted) == name;
        }
        inside == name.as_bytes()
    }

    /// The one called `name` in an object. Of several, the last one, as every reader of JSON
    /// takes it.
    pub fn named(&self, id: Id, name: &str) -> Option<Id> {
        if self.kind(id) != Kind::Object {
            return None;
        }
        self.children(id)
            .filter(|child| self.is_named(*child, name))
            .last()
    }

    /// What a text says, without its quotes.
    pub fn text(&self, id: Id) -> Cow<'a, str> {
        unquoted(self.raw(id))
    }
}

fn closing(kind: Kind) -> u8 {
    if kind == Kind::Object { b'}' } else { b']' }
}

/// What `quoted` says. Half of a character written as `\ud800`, which JSON allows and means
/// nothing, leaves it as it is written.
pub(super) fn unquoted(quoted: &[u8]) -> Cow<'_, str> {
    let inside = quoted
        .get(1..quoted.len().saturating_sub(1))
        .unwrap_or_default();
    if memchr::memchr(b'\\', inside).is_some()
        && let Ok(text) = serde_json::from_slice::<String>(quoted)
    {
        return Cow::Owned(text);
    }
    String::from_utf8_lossy(inside)
}
