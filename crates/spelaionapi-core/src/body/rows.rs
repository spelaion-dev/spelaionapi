//! A body as the rows a page shows: its lines, and a line too long to be one in several.
//!
//! No body is ever whole on a page, so what is kept is where one row of many starts. The rest
//! are found again from there.

use memchr::memchr;

/// The longest row, in bytes: a line that has more goes on in the next one. An answer without a
/// single line end is one line, and a page cannot draw a line of megabytes.
pub(super) const ROW: usize = 1024;

/// The same for a text that somebody reads, which has no line ends inside a paragraph: about what
/// fits beside the panels of a small window.
pub(super) const PROSE: usize = 100;

/// A start is kept for one row of this many.
const APART: u64 = 256;

/// The most a character takes in UTF-8 after its first byte.
const CONTINUATIONS: usize = 3;

/// Where a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub start: u64,
    /// Its line end included.
    pub end: u64,
    /// The number of its line, from 1.
    pub line: u64,
    /// `false`: it goes on with the line of the row before it.
    pub starts_line: bool,
}

/// Cuts bytes into rows, however they come.
#[derive(Debug, Clone, Copy)]
pub(super) struct Cutter {
    row: Span,
    /// The longest row, in bytes.
    most: usize,
    /// Where the last word of the row starts, for a text that is cut between words.
    word: Option<u64>,
}

impl Cutter {
    fn at(start: u64, line: u64, starts_line: bool, most: usize) -> Self {
        let row = Span {
            start,
            end: start,
            line,
            starts_line,
        };
        let word = None;
        Self { row, most, word }
    }

    /// Whether a row that is full ends before the word that did not fit.
    fn keeps_words(&self) -> bool {
        self.most == PROSE
    }

    /// Reads what follows, and gives each row that ends in it with where the next one starts.
    /// `false` from `ended` stops it.
    pub fn read(&mut self, mut bytes: &[u8], mut ended: impl FnMut(Span, Self) -> bool) {
        while !bytes.is_empty() {
            let has = (self.row.end - self.row.start) as usize;
            let room = self.most.saturating_sub(has);
            let (taken, ends, ends_line) = if room > 0 {
                let look = &bytes[..room.min(bytes.len())];
                match memchr(b'\n', look) {
                    Some(at) => (at + 1, true, true),
                    None => (look.len(), false, false),
                }
            } else if bytes[0] == b'\n' {
                (1, true, true)
            } else if bytes[0] & 0b1100_0000 == 0b1000_0000 && has < self.most + CONTINUATIONS {
                // It is full, and a character is not cut in two.
                (1, false, false)
            } else {
                (0, true, false)
            };
            if self.keeps_words()
                && let Some(space) = bytes[..taken].iter().rposition(|byte| *byte == b' ')
            {
                self.word = Some(self.row.end + space as u64 + 1);
            }
            self.row.end += taken as u64;
            bytes = &bytes[taken..];
            if ends {
                let mut row = self.row;
                let read = row.end;
                if !ends_line && let Some(word) = self.word {
                    row.end = word;
                }
                let line = row.line + u64::from(ends_line);
                let next = Self::at(row.end, line, ends_line, self.most);
                *self = next;
                // The word that did not fit is the start of the next one, and has been read.
                self.row.end = read;
                if !ended(row, next) {
                    return;
                }
            }
        }
    }

    /// The row that the end of the body ended, if it has anything.
    pub fn last(self) -> Option<Span> {
        (self.row.end > self.row.start).then_some(self.row)
    }
}

/// How many rows a body has, and where to look for each.
#[derive(Debug, Clone)]
pub(super) struct Rows {
    pub count: u64,
    starts: Vec<Cutter>,
}

impl Rows {
    /// Where to start reading to reach `row`, and the number of the row that is there.
    pub fn towards(&self, row: u64) -> Option<(u64, Cutter, u64)> {
        let at = usize::try_from(row / APART).ok()?;
        let cutter = self.starts.get(at)?;
        Some((cutter.row.start, *cutter, at as u64 * APART))
    }

    /// The same for the row that has the byte at `offset`.
    pub fn holding(&self, offset: u64) -> Option<(u64, Cutter, u64)> {
        let after = self.starts.partition_point(|one| one.row.start <= offset);
        self.towards(after.checked_sub(1)? as u64 * APART)
    }
}

/// Counts the rows of a body as it arrives.
#[derive(Debug, Clone)]
pub(super) struct Counter {
    cutter: Cutter,
    rows: Rows,
}

impl Counter {
    /// Of rows that have `most` bytes: `ROW` or `PROSE`.
    pub fn new(most: usize) -> Self {
        let cutter = Cutter::at(0, 1, true, most);
        let rows = Rows {
            count: 0,
            starts: vec![cutter],
        };
        Self { cutter, rows }
    }

    pub fn read(&mut self, bytes: &[u8]) {
        let rows = &mut self.rows;
        self.cutter.read(bytes, |_, next| {
            rows.count += 1;
            if rows.count.is_multiple_of(APART) {
                rows.starts.push(next);
            }
            true
        });
    }

    /// How many there would be if it ended here.
    pub fn count(&self) -> u64 {
        self.rows.count + u64::from(self.cutter.last().is_some())
    }

    pub fn finish(mut self) -> Rows {
        self.rows.count = self.count();
        self.rows
    }
}
