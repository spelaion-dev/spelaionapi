//! A body laid out to be read: each thing on its line, indented by what it is in. Only the space
//! between things changes. Numbers, keys and texts are the ones that came, letter by letter and
//! in their order, and a body that is not well written is left as it is.
//!
//! What it makes is another body, kept as the first one is, so that it is read in windows too.

mod json;
mod written;
mod xml;

pub use written::{WrongJson, WrongPlace, lay_out_written, wrong_json};

use std::io;

use super::{BLOCK, Body, Writer};
pub(crate) use json::is_word as is_json_word;

/// The most that a body may weigh once it is laid out. Little space inside a lot of brackets
/// becomes a lot of it.
const MOST: u64 = 512 * 1024 * 1024;

/// Beyond this many levels, things are written with the indentation of the last one.
const DEEPEST: usize = 100;

const INDENT: &[u8] = b"  ";

/// How much is written at a time.
const PIECE: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    Xml,
}

/// Why a body is not laid out. It is still there as it came.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotFormatted {
    #[error("it is not text that can be laid out")]
    NotOne,
    #[error("it is not well written")]
    Malformed,
    #[error("it is too long to be laid out")]
    TooLong,
    #[error("it could not be laid out: {detail}")]
    NotKept { detail: String },
}

impl From<io::Error> for NotFormatted {
    fn from(error: io::Error) -> Self {
        let detail = error.to_string();
        Self::NotKept { detail }
    }
}

/// Reads a body a block at a time, and writes it laid out.
trait Layout {
    fn read(&mut self, block: &[u8], to: &mut Out) -> Result<(), NotFormatted>;
    /// `{{name}}`, whole, in a body that is being written: what it is worth is not known here.
    fn variable(&mut self, whole: &[u8], to: &mut Out) -> Result<(), NotFormatted> {
        self.read(whole, to)
    }
    /// The body ended.
    fn end(&mut self, to: &mut Out) -> Result<(), NotFormatted>;
}

/// Where a body is written laid out.
struct Out {
    writer: Writer,
    buffer: Vec<u8>,
    written: u64,
    most: u64,
    /// Whether what is written is let go: the body is only checked.
    only_checks: bool,
}

impl Out {
    fn new(writer: Writer, most: u64) -> Self {
        Self {
            writer,
            buffer: Vec::with_capacity(PIECE),
            written: 0,
            most,
            only_checks: false,
        }
    }

    fn put(&mut self, bytes: &[u8]) -> Result<(), NotFormatted> {
        if self.only_checks {
            return Ok(());
        }
        self.written += bytes.len() as u64;
        if self.written > self.most {
            return Err(NotFormatted::TooLong);
        }
        self.buffer.extend_from_slice(bytes);
        if self.buffer.len() >= PIECE {
            self.flush()?;
        }
        Ok(())
    }

    /// Starts a line, inside `depth` things.
    fn line(&mut self, depth: usize) -> Result<(), NotFormatted> {
        self.put(b"\n")?;
        for _ in 0..depth.min(DEEPEST) {
            self.put(INDENT)?;
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.write(&self.buffer)?;
        self.buffer.clear();
        Ok(())
    }

    fn finish(mut self) -> io::Result<Body> {
        self.flush()?;
        Ok(self.writer.finish())
    }
}

/// Several things one after another in a new body, each laid out by itself or as it is.
pub(crate) struct Joining {
    to: Out,
}

/// One of them, as it is being laid out.
pub(crate) struct Laying<'a> {
    layout: Box<dyn Layout>,
    to: &'a mut Out,
}

impl Joining {
    pub fn new() -> Self {
        let to = Out::new(Writer::new(), MOST);
        Self { to }
    }

    /// As it is.
    pub fn put(&mut self, bytes: &[u8]) -> Result<(), NotFormatted> {
        self.to.put(bytes)
    }

    pub fn layout(&mut self, format: Format) -> Laying<'_> {
        Laying {
            layout: layout_of(format),
            to: &mut self.to,
        }
    }

    pub fn finish(self) -> io::Result<Body> {
        self.to.finish()
    }
}

impl Laying<'_> {
    pub fn read(&mut self, bytes: &[u8]) -> Result<(), NotFormatted> {
        self.layout.read(bytes, self.to)
    }

    pub fn end(mut self) -> Result<(), NotFormatted> {
        self.layout.end(self.to)
    }
}

fn layout_of(format: Format) -> Box<dyn Layout> {
    match format {
        Format::Json => Box::new(json::Json::new()),
        Format::Xml => Box::new(xml::Xml::new()),
    }
}

impl Body {
    /// This body laid out. It takes a while with a long one.
    pub(crate) fn laid_out(&self, format: Format) -> Result<Self, NotFormatted> {
        self.laid_out_in(format, Out::new(Writer::new(), MOST))
    }

    fn laid_out_in(&self, format: Format, mut to: Out) -> Result<Self, NotFormatted> {
        let mut layout = layout_of(format);
        // A byte order mark says nothing in UTF-8, and is not a part of what follows it.
        let mut at = if self.stored.start.starts_with(b"\xef\xbb\xbf") {
            3
        } else {
            0
        };
        while at < self.len() {
            let block = self.bytes(at, BLOCK)?;
            at += block.len() as u64;
            layout.read(&block, &mut to)?;
        }
        layout.end(&mut to)?;
        Ok(to.finish()?)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::every_way;
    use super::*;

    /// `content` laid out, however it is kept.
    pub(super) fn laid_out(format: Format, content: &str) -> Result<String, NotFormatted> {
        let mut last = None;
        for body in every_way(content.as_bytes()) {
            let made = body.laid_out(format).map(|made| {
                String::from_utf8(made.bytes(0, made.len() as usize).unwrap()).unwrap()
            });
            if let Some(last) = &last {
                assert_eq!(&made, last);
            }
            last = Some(made);
        }
        last.unwrap()
    }

    /// Reads it a byte at a time: what a block's end can cut.
    pub(super) fn by_bytes(mut layout: impl Layout, content: &str) -> Result<String, NotFormatted> {
        let mut to = Out::new(Writer::new(), MOST);
        for byte in content.as_bytes().chunks(1) {
            layout.read(byte, &mut to)?;
        }
        layout.end(&mut to)?;
        let made = to.finish().unwrap();
        Ok(String::from_utf8(made.bytes(0, made.len() as usize).unwrap()).unwrap())
    }

    #[test]
    fn a_short_body_never_becomes_an_endless_one() {
        // Each `1` inside this many brackets takes a line of its own.
        let deep = 10_000;
        let content = format!(
            "{}{}1{}",
            "[".repeat(deep),
            "1,".repeat(1000),
            "]".repeat(deep)
        );
        let made = laid_out(Format::Json, &content).unwrap();
        let longest = made.lines().map(str::len).max().unwrap();
        assert_eq!(longest, DEEPEST * INDENT.len() + 2);

        let body = every_way(content.as_bytes()).remove(0);
        let to = Out::new(Writer::new(), 100_000);
        assert_eq!(
            body.laid_out_in(Format::Json, to).unwrap_err(),
            NotFormatted::TooLong
        );
        let nowhere = Writer::with(std::path::Path::new("no/such/folder"), 0);
        assert!(matches!(
            body.laid_out_in(Format::Json, Out::new(nowhere, MOST)),
            Err(NotFormatted::NotKept { .. })
        ));
    }
}
