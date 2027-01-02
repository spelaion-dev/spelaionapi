//! An answer's body. It lives here and is read in windows of rows: no page ever has all of it,
//! whatever it weighs. Past a size it is in a temporary file, which goes away with it.
//!
//! Reading can wait for the disk: outside a test, call it where blocking is allowed.

mod decode;
mod drawing;
mod events;
mod format;
mod look;
mod rows;
mod save;
mod search;

use std::fmt;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) use decode::{AWS_CHUNKED, Coding, MOST_WINDOW, StoreError, store, store_events};
pub(crate) use drawing::clean;
pub use drawing::{Drawing, Media};
pub(crate) use events::Kind;
pub use events::{EventRow, Events, Size, Sizes};
pub use format::{Format, NotFormatted, WrongJson, WrongPlace, lay_out_written, wrong_json};
pub(crate) use format::{Joining, is_json_word};
use look::START;
pub(crate) use look::extension;
pub use look::{Look, NotShown, Picture};
pub(crate) use look::{MOST_BYTES, picture_in};
use rows::{Counter, Cutter, Rows, Span};
pub(crate) use save::write_new;
pub use search::{Found, MAX_SEARCH, SearchProblem, SearchText, Start};

/// What a body may weigh before it goes to a file.
const IN_MEMORY: usize = 2 * 1024 * 1024;

/// How much is read at a time to find a row.
const BLOCK: usize = 64 * 1024;

/// How many bytes are in each row of `hexadecimal`.
pub const BYTES_IN_ROW: u64 = 16;

/// The most rows of one window.
const WINDOW: usize = 1000;

/// A whole body. Its clones are the same one: when the last is dropped, its file is deleted.
#[derive(Clone)]
pub struct Body {
    stored: Arc<Stored>,
}

struct Stored {
    place: Place,
    /// Its first bytes, which say what it is.
    start: Vec<u8>,
    length: u64,
    rows: Rows,
}

enum Place {
    Memory(Vec<u8>),
    /// With no name anyone else can open, and deleted by the system when it is closed, even if
    /// the app does not end well.
    File(Arc<File>),
}

/// A row of a body: a line, or a piece of one that is too long.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its line's number, from 1. `None`: it goes on with the line of the row before it.
    pub line: Option<u64>,
    /// Without its line end. What is not UTF-8 is `U+FFFD`.
    pub text: String,
}

/// `48 6f 6c 61 …  Hola`, in columns.
fn hexadecimal(row: &[u8]) -> String {
    let mut text = String::new();
    for at in 0..BYTES_IN_ROW as usize {
        if at == BYTES_IN_ROW as usize / 2 {
            text.push(' ');
        }
        match row.get(at) {
            Some(byte) => text.push_str(&format!("{byte:02x} ")),
            None => text.push_str("   "),
        }
    }
    text.push(' ');
    let said = |byte: &u8| match byte {
        b' '..=b'~' => char::from(*byte),
        _ => '.',
    };
    text.extend(row.iter().map(said));
    text
}

/// A body may hold anything: `Debug` shows its size.
impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Body")
            .field("length", &self.len())
            .field("rows", &self.rows())
            .finish_non_exhaustive()
    }
}

impl Body {
    /// One that is made here, and is no answer's.
    pub fn of(bytes: &[u8]) -> io::Result<Self> {
        let mut writer = Writer::new();
        writer.write(bytes)?;
        Ok(writer.finish())
    }

    /// In bytes, decoded.
    pub fn len(&self) -> u64 {
        self.stored.length
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn rows(&self) -> u64 {
        self.stored.rows.count
    }

    /// Up to `count` rows from the row `first`, counted from 0. Fewer at the end.
    pub fn window(&self, first: u64, count: usize) -> io::Result<Vec<Row>> {
        let spans = self.spans(first, count.min(WINDOW))?;
        let (Some(start), Some(end)) = (spans.first(), spans.last()) else {
            return Ok(Vec::new());
        };
        let (start, end) = (start.start, end.end);
        // As much as `WINDOW` rows at the most.
        let bytes = self.bytes(start, (end - start) as usize)?;
        let row = |span: &Span| {
            let row = &bytes[(span.start - start) as usize..(span.end - start) as usize];
            Row {
                line: span.starts_line.then_some(span.line),
                text: String::from_utf8_lossy(without_line_end(row)).into_owned(),
            }
        };
        Ok(spans.iter().map(row).collect())
    }

    /// Its bytes from the row `first` of `BYTES_IN_ROW` of them, up to `count` rows: where each one
    /// starts, and the bytes in hexadecimal beside what they say in ASCII.
    pub fn hexadecimal(&self, first: u64, count: usize) -> io::Result<Vec<(u64, String)>> {
        let from = first.saturating_mul(BYTES_IN_ROW);
        let bytes = self.bytes(from, count.min(WINDOW) * BYTES_IN_ROW as usize)?;
        let rows = bytes.chunks(BYTES_IN_ROW as usize).zip(0..);
        Ok(rows
            .map(|(row, at)| (from + at * BYTES_IN_ROW, hexadecimal(row)))
            .collect())
    }

    /// Up to `count` bytes from `from`. Fewer at the end.
    pub fn bytes(&self, from: u64, count: usize) -> io::Result<Vec<u8>> {
        let left = self.len().saturating_sub(from);
        let count = usize::try_from(left).map_or(count, |left| left.min(count));
        let mut bytes = vec![0; count];
        match &self.stored.place {
            Place::Memory(all) => {
                // It fits: `count` is what is left at the most.
                let from = from as usize;
                if count > 0 {
                    bytes.copy_from_slice(&all[from..from + count]);
                }
            }
            Place::File(file) => {
                let mut read = 0;
                while read < count {
                    match read_at(file, &mut bytes[read..], from + read as u64)? {
                        0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                        more => read += more,
                    }
                }
            }
        }
        Ok(bytes)
    }

    /// Where in the body is what `column` of `row` shows, counted as UTF-16 does. Past the end of
    /// the row, it is its last character. `None`: there is no such row.
    pub(crate) fn offset_at(&self, row: u64, column: usize) -> io::Result<Option<u64>> {
        let Some(span) = self.spans(row, 1)?.first().copied() else {
            return Ok(None);
        };
        let bytes = self.bytes(span.start, (span.end - span.start) as usize)?;
        let shown = without_line_end(&bytes);
        let (mut units, mut at) = (0, 0);
        for piece in shown.utf8_chunks() {
            let invalid = piece.invalid();
            let whole = piece.valid().chars();
            let broken = (!invalid.is_empty()).then_some((1, invalid.len()));
            for (wide, long) in whole
                .map(|it| (it.len_utf16(), it.len_utf8()))
                .chain(broken)
            {
                if units + wide > column || at + long == shown.len() {
                    return Ok(Some(span.start + at as u64));
                }
                units += wide;
                at += long;
            }
        }
        Ok(Some(span.start))
    }

    fn spans(&self, first: u64, count: usize) -> io::Result<Vec<Span>> {
        let mut spans = Vec::with_capacity(count);
        let Some((at, cutter, mut row)) = self.stored.rows.towards(first) else {
            return Ok(spans);
        };
        if count == 0 {
            return Ok(spans);
        }
        self.walk(at, cutter, |span| {
            if row >= first {
                spans.push(span);
            }
            row += 1;
            spans.len() < count
        })?;
        Ok(spans)
    }

    /// The row that has the byte at `offset`, and its number.
    fn row_of(&self, offset: u64) -> io::Result<Option<(u64, Span)>> {
        let Some((at, cutter, mut row)) = self.stored.rows.holding(offset) else {
            return Ok(None);
        };
        let mut found = None;
        self.walk(at, cutter, |span| {
            if span.end > offset {
                found = Some((row, span));
            }
            row += 1;
            found.is_none()
        })?;
        Ok(found)
    }

    /// Gives every row from the one that starts at `at`, until `each` says `false`.
    fn walk(
        &self,
        mut at: u64,
        mut cutter: Cutter,
        mut each: impl FnMut(Span) -> bool,
    ) -> io::Result<()> {
        let mut goes_on = true;
        while goes_on && at < self.len() {
            let block = self.bytes(at, BLOCK)?;
            at += block.len() as u64;
            cutter.read(&block, |span, _| {
                goes_on = each(span);
                goes_on
            });
        }
        if goes_on && let Some(last) = cutter.last() {
            each(last);
        }
        Ok(())
    }
}

fn without_line_end(row: &[u8]) -> &[u8] {
    let row = row.strip_suffix(b"\n").unwrap_or(row);
    row.strip_suffix(b"\r").unwrap_or(row)
}

#[cfg(unix)]
fn read_at(file: &File, buffer: &mut [u8], at: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buffer, at)
}

/// It also moves where the file is at, which nobody looks at: a body is read and written always
/// from somewhere, and may be read while it is still written.
#[cfg(windows)]
fn read_at(file: &File, buffer: &mut [u8], at: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buffer, at)
}

#[cfg(unix)]
fn write_at(file: &File, bytes: &[u8], at: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::write_at(file, bytes, at)
}

#[cfg(windows)]
fn write_at(file: &File, bytes: &[u8], at: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_write(file, bytes, at)
}

fn write_all_at(file: &File, mut bytes: &[u8], mut at: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        match write_at(file, bytes, at) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(written) => {
                bytes = &bytes[written..];
                at += written as u64;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// How many names are tried for a file before its folder is taken for one that cannot be written.
const NAMES: usize = 5;

/// What `make` makes, which takes another name each time. It already does so by itself for a name
/// that is a file's, but Windows says of one that is a folder's that access is denied.
pub(crate) fn with_a_free_name<T>(mut make: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 1..NAMES {
        match make() {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {}
            made => return made,
        }
    }
    make()
}

/// A body as it arrives.
struct Writer {
    folder: PathBuf,
    in_memory: usize,
    place: Place,
    start: Vec<u8>,
    length: u64,
    counter: Counter,
}

impl Writer {
    fn new() -> Self {
        Self::with(&std::env::temp_dir(), IN_MEMORY)
    }

    fn with(folder: &Path, in_memory: usize) -> Self {
        Self {
            folder: folder.to_owned(),
            in_memory,
            place: Place::Memory(Vec::new()),
            start: Vec::new(),
            length: 0,
            counter: Counter::new(rows::ROW),
        }
    }

    /// One for a text that somebody reads: its long lines go on in the next row between two
    /// words.
    fn of_prose() -> Self {
        Self {
            counter: Counter::new(rows::PROSE),
            ..Self::new()
        }
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        if let Place::Memory(all) = &mut self.place
            && all.len() + bytes.len() > self.in_memory
        {
            let file = with_a_free_name(|| tempfile::tempfile_in(&self.folder))?;
            write_all_at(&file, all, 0)?;
            self.place = Place::File(Arc::new(file));
        }
        match &mut self.place {
            Place::Memory(all) => all.extend_from_slice(bytes),
            Place::File(file) => write_all_at(file, bytes, self.length)?,
        }
        let missing = START - self.start.len();
        self.start
            .extend_from_slice(&bytes[..missing.min(bytes.len())]);
        self.length += bytes.len() as u64;
        self.counter.read(bytes);
        Ok(())
    }

    fn size(&self) -> Size {
        Size {
            length: self.length,
            rows: self.counter.count(),
        }
    }

    /// What has been written until now, as a body that does not change with what is written after.
    /// It copies what is in memory, which is never much.
    fn so_far(&self) -> Body {
        let place = match &self.place {
            Place::Memory(all) => Place::Memory(all.clone()),
            Place::File(file) => Place::File(file.clone()),
        };
        let stored = Stored {
            place,
            start: self.start.clone(),
            length: self.length,
            rows: self.counter.clone().finish(),
        };
        Body {
            stored: Arc::new(stored),
        }
    }

    fn finish(self) -> Body {
        let mut place = self.place;
        if let Place::Memory(all) = &mut place {
            all.shrink_to_fit();
        }
        let stored = Stored {
            place,
            start: self.start,
            length: self.length,
            rows: self.counter.finish(),
        };
        Body {
            stored: Arc::new(stored),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rows::ROW;
    use super::*;

    /// The body in memory and in a file, arriving in pieces of several sizes: every way there is
    /// to have the same one.
    pub(super) fn every_way(content: &[u8]) -> Vec<Body> {
        let mut bodies = Vec::new();
        for in_memory in [usize::MAX, 0] {
            for piece in [1, 7, 1000, usize::MAX] {
                let mut writer = Writer::with(&std::env::temp_dir(), in_memory);
                for piece in content.chunks(piece) {
                    writer.write(piece).unwrap();
                }
                bodies.push(writer.finish());
            }
        }
        bodies
    }

    #[test]
    fn a_name_that_is_taken_leaves_no_body_out() {
        // What Windows says of it, which is the reason for all this.
        #[cfg(windows)]
        {
            let folder = tempfile::tempdir().unwrap();
            let made = File::create_new(folder.path()).map(drop);
            assert_eq!(made.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        }
        let after = |denied: usize, then: Result<(), io::ErrorKind>| {
            let mut tried = 0;
            let made = with_a_free_name(|| {
                tried += 1;
                if tried <= denied {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                then.map_err(io::Error::from)
            });
            (made.map_err(|error| error.kind()), tried)
        };
        assert_eq!(after(0, Ok(())), (Ok(()), 1));
        assert_eq!(after(NAMES - 1, Ok(())), (Ok(()), NAMES));
        // A folder that nobody can write in is said to be so, and anything else at once.
        let denied = io::ErrorKind::PermissionDenied;
        assert_eq!(after(usize::MAX, Ok(())), (Err(denied), NAMES));
        let full = io::ErrorKind::StorageFull;
        assert_eq!(after(1, Err(full)), (Err(full), 2));
    }

    fn text(rows: &[Row]) -> Vec<(Option<u64>, &str)> {
        rows.iter().map(|row| (row.line, &*row.text)).collect()
    }

    #[test]
    fn bytes_are_seen_beside_what_they_say() {
        let content: Vec<u8> = (0..=255).chain(*b"Hola \xff\n").collect();
        for body in every_way(&content) {
            let rows = body.hexadecimal(0, 100).unwrap();
            assert_eq!(rows.len(), 17);
            assert_eq!(
                rows[4],
                (
                    64,
                    "40 41 42 43 44 45 46 47  48 49 4a 4b 4c 4d 4e 4f  @ABCDEFGHIJKLMNO".into()
                )
            );
            let end = format!("48 6f 6c 61 20 ff 0a{}Hola ..", " ".repeat(30));
            assert_eq!(rows[16], (256, end));
            assert_eq!(body.hexadecimal(16, 1).unwrap(), rows[16..]);
            assert_eq!(body.hexadecimal(17, 1).unwrap(), []);
            assert_eq!(body.hexadecimal(u64::MAX, 1).unwrap(), []);
        }
    }

    #[test]
    fn lines_are_rows() {
        for (content, expected) in [
            ("", vec![]),
            ("a", vec![(Some(1), "a")]),
            ("a\n", vec![(Some(1), "a")]),
            (
                "a\r\n\nñ\n b",
                vec![
                    (Some(1), "a"),
                    (Some(2), ""),
                    (Some(3), "ñ"),
                    (Some(4), " b"),
                ],
            ),
            ("\n\n", vec![(Some(1), ""), (Some(2), "")]),
        ] {
            for body in every_way(content.as_bytes()) {
                assert_eq!(text(&body.window(0, 10).unwrap()), expected, "{content:?}");
                assert_eq!(body.rows(), expected.len() as u64, "{content:?}");
                assert_eq!(body.len(), content.len() as u64);
            }
        }
    }

    #[test]
    fn a_long_line_goes_on_in_several_rows_and_no_character_is_cut() {
        // Two bytes each, and one that puts them out of step with the limit.
        let line = format!("a{}", "ñ".repeat(ROW + 1));
        for body in every_way(format!("{line}\nend").as_bytes()) {
            let rows = body.window(0, 10).unwrap();
            assert_eq!(rows.len(), 4);
            assert_eq!(
                rows.iter().map(|row| row.line).collect::<Vec<_>>(),
                [Some(1), None, None, Some(2)]
            );
            let whole: String = rows[..3].iter().map(|row| &*row.text).collect();
            assert_eq!(whole, line);
            assert_eq!(rows[3].text, "end");
        }
        // One that ends exactly at the limit is one row.
        for body in every_way(format!("{}\nend", "a".repeat(ROW)).as_bytes()) {
            assert_eq!(body.rows(), 2);
        }
    }

    #[test]
    fn what_is_not_text_is_shown_and_does_not_grow_a_row() {
        // Only continuations: no byte of them starts a character.
        let body = every_way(&[0x80; 5000]).remove(0);
        assert_eq!(body.rows(), 5);
        assert!(body.window(0, 5).unwrap()[0].text.starts_with('\u{fffd}'));
    }

    #[test]
    fn any_window_is_the_same_as_that_part_of_the_whole() {
        let content: String = (0..600)
            .map(|line| format!("{line}{}\n", "x".repeat(line * 7 % 2500)))
            .collect();
        for body in every_way(content.as_bytes()) {
            let mut all = Vec::new();
            while (all.len() as u64) < body.rows() {
                let rows = body.window(all.len() as u64, WINDOW).unwrap();
                assert!(!rows.is_empty());
                all.extend(rows);
            }
            assert_eq!(all.iter().filter(|row| row.line.is_some()).count(), 600);
            for first in [0, 1, 255, 256, 257, 511, 700, all.len() - 3] {
                let end = (first + 10).min(all.len());
                assert_eq!(body.window(first as u64, 10).unwrap(), all[first..end]);
            }
            let past = [body.rows(), body.rows() + 1, u64::MAX];
            assert!(
                past.iter()
                    .all(|row| body.window(*row, 5).unwrap().is_empty())
            );
            assert!(body.window(0, 0).unwrap().is_empty());
        }
    }

    #[test]
    fn a_big_one_is_in_a_file_that_goes_away_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let inside = || std::fs::read_dir(folder.path()).unwrap().count();
        let mut writer = Writer::with(folder.path(), 10);
        writer.write(b"0123456789").unwrap();
        assert!(matches!(writer.place, Place::Memory(_)));
        assert_eq!(inside(), 0);
        writer.write(b"\nabc").unwrap();
        assert!(matches!(writer.place, Place::File(_)));
        let body = writer.finish();
        assert_eq!(body.bytes(8, 100).unwrap(), b"89\nabc");
        let same = body.clone();
        drop(body);
        assert_eq!(same.window(1, 1).unwrap()[0].text, "abc");
        // Unix takes its name away at once; Windows, when it is closed.
        drop(same);
        assert_eq!(inside(), 0);

        // And so does one that never got to be whole.
        let mut half = Writer::with(folder.path(), 0);
        half.write(b"half").unwrap();
        drop(half);
        assert_eq!(inside(), 0);
    }

    #[test]
    fn a_text_to_be_read_goes_on_in_the_next_row_between_words() {
        let words = "Déjà vu is a word or two, and so on. ".repeat(40);
        let long = "x".repeat(350);
        let content = format!("Title\n\n{words}\n- {long} end\n{words}");
        let mut whole = None;
        for piece in [1, 7, 1000, usize::MAX] {
            let mut writer = Writer::of_prose();
            for piece in content.as_bytes().chunks(piece) {
                writer.write(piece).unwrap();
            }
            let body = writer.finish();
            let rows = body.window(0, 1000).unwrap();
            assert_eq!(body.rows(), rows.len() as u64);
            let first: Vec<_> = rows[..3].iter().map(|row| (row.line, &*row.text)).collect();
            assert_eq!(first[..2], [(Some(1), "Title"), (Some(2), "")]);
            assert_eq!(first[2].0, Some(3));
            let mut again = String::new();
            for (at, row) in rows.iter().enumerate() {
                assert!(row.text.len() <= rows::PROSE + 3, "{row:?}");
                if at > 0 && row.line.is_some() {
                    again.push('\n');
                }
                again += &row.text;
                // Only a word that is longer than a row is cut.
                let goes_on = rows.get(at + 1).is_some_and(|next| next.line.is_none());
                assert!(!goes_on || row.text.ends_with(' ') || row.text.ends_with('x'));
            }
            assert_eq!(again, content);
            for first in 0..rows.len() {
                let end = rows.len().min(first + 4);
                assert_eq!(body.window(first as u64, 4).unwrap(), rows[first..end]);
            }
            assert_eq!(*whole.get_or_insert_with(|| rows.clone()), rows);
        }
    }

    #[test]
    fn what_has_come_is_read_while_the_rest_comes() {
        let content: String = (0..500).map(|line| format!("line {line}\n")).collect();
        for in_memory in [usize::MAX, 100, 0] {
            let mut writer = Writer::with(&std::env::temp_dir(), in_memory);
            let mut before: Vec<(usize, Body)> = Vec::new();
            for (at, piece) in content.as_bytes().chunks(333).enumerate() {
                writer.write(piece).unwrap();
                let end = (at * 333) + piece.len();
                before.push((end, writer.so_far()));
                // Each one is still what it was, with the rest already written after it.
                for (end, body) in &before {
                    assert_eq!(body.len(), *end as u64);
                    let whole = body.bytes(0, usize::MAX).unwrap();
                    assert!(whole == content.as_bytes()[..*end], "{in_memory} {end}");
                    let last = body.window(body.rows() - 1, 5).unwrap();
                    assert!(content[..*end].trim_end().ends_with(&last[0].text));
                    assert_eq!(last.len(), 1);
                }
            }
            assert_eq!(writer.finish().rows(), 500);
        }
    }

    #[test]
    fn one_that_cannot_be_kept_says_so() {
        let mut writer = Writer::with(Path::new("no/such/folder"), 0);
        assert!(writer.write(b"a").is_err());
    }
}
