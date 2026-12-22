//! A body as the rows a page shows: its lines, and a line too long to be one in several.
//!
//! No body is ever whole on a page, so what is kept is where one row of many starts. The rest
//! are found again from there.

use memchr::memchr;

/// The longest row, in bytes: a line that has more goes on in the next one. An answer without a
/// single line end is one line, and a page cannot draw a line of megabytes.
pub(super) const ROW: usize = 1024;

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
}

impl Cutter {
    fn at(start: u64, line: u64, starts_line: bool) -> Self {
        let row = Span {
            start,
            end: start,
            line,
            starts_line,
        };
        Self { row }
    }

    /// Reads what follows, and gives each row that ends in it with where the next one starts.
    /// `false` from `ended` stops it.
    pub fn read(&mut self, mut bytes: &[u8], mut ended: impl FnMut(Span, Self) -> bool) {
        while !bytes.is_empty() {
            let has = (self.row.end - self.row.start) as usize;
            let room = ROW.saturating_sub(has);
            let (taken, ends, ends_line) = if room > 0 {
                let look = &bytes[..room.min(bytes.len())];
                match memchr(b'\n', look) {
                    Some(at) => (at + 1, true, true),
                    None => (look.len(), false, false),
                }
            } else if bytes[0] == b'\n' {
                (1, true, true)
            } else if bytes[0] & 0b1100_0000 == 0b1000_0000 && has < ROW + CONTINUATIONS {
                // It is full, and a character is not cut in two.
                (1, false, false)
            } else {
                (0, true, false)
            };
            self.row.end += taken as u64;
            bytes = &bytes[taken..];
            if ends {
                let row = self.row;
                let line = row.line + u64::from(ends_line);
                *self = Self::at(row.end, line, ends_line);
                if !ended(row, *self) {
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
#[derive(Debug)]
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
#[derive(Debug)]
pub(super) struct Counter {
    cutter: Cutter,
    rows: Rows,
}

impl Counter {
    pub fn new() -> Self {
        let cutter = Cutter::at(0, 1, true);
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

    pub fn finish(mut self) -> Rows {
        if self.cutter.last().is_some() {
            self.rows.count += 1;
        }
        self.rows
    }
}
