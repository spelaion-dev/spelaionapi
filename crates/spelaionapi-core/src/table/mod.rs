//! A list of an answer as a table: the objects of a JSON list, whatever fields each one has, or
//! the records of a CSV. It stays here, as the body does, and is read in windows of rows and
//! columns.
//!
//! What a cell says is cut from the body when it is asked for: a table only keeps where each one
//! is. Reading and arranging one can take a while: outside a test, call them where blocking is
//! allowed.

mod csv;
mod json;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::cmp::Ordering;
use std::io::{self, Write};
use std::ops::Range;
use std::path::Path;

use crate::body::{Body, SearchProblem, SearchText, write_new};
use crate::paths::{BodyPath, NotFound, Number, Stop, Watch, unquoted};

/// How many columns a table can have, and how many cells.
const MOST_COLUMNS: usize = 5000;
const MOST_CELLS: usize = 20_000_000;

/// The most rows and columns of one window, and what is shown of a cell, in characters.
const WINDOW_ROWS: usize = 1000;
const WINDOW_COLUMNS: usize = 200;
const SHOWN: usize = 300;

/// How many rows say how wide the columns are.
const MEASURED: usize = 1000;

/// How long a text can be to be copied, in bytes.
const MOST_COPIED: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Number,
    Bool,
    Null,
    /// An object or a list, as its JSON.
    Inside,
}

/// Why a body, or what a path finds in it, is not shown as a table.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotTable {
    #[error("it is not a list of objects")]
    NotList,
    #[error("it has more than {MOST_COLUMNS} different fields")]
    TooWide,
    #[error("it has too many values for a table")]
    TooLarge,
    #[error(transparent)]
    NotFound(#[from] NotFound),
}

impl From<io::Error> for NotTable {
    fn from(error: io::Error) -> Self {
        Self::NotFound(error.into())
    }
}

/// Where a cell is in the text.
#[derive(Debug, Clone, Copy)]
struct Place {
    column: u32,
    start: u32,
    end: u32,
    kind: Kind,
}

/// The cells of the rows, one row after another. In a row they go by their column.
#[derive(Default)]
struct Cells {
    places: Vec<Place>,
    /// Where each row ends in `places`.
    ends: Vec<u32>,
}

impl Cells {
    fn put(&mut self, place: Place) -> Result<(), NotTable> {
        if self.places.len() == MOST_CELLS {
            return Err(NotTable::TooLarge);
        }
        self.places.push(place);
        Ok(())
    }

    fn end_row(&mut self) {
        // It fits: there are no more than `MOST_CELLS`.
        self.ends.push(self.places.len() as u32);
    }

    fn within(&self, row: usize) -> Range<usize> {
        let start = match row.checked_sub(1) {
            Some(before) => self.ends[before],
            None => 0,
        };
        start as usize..self.ends[row] as usize
    }

    fn row(&self, row: usize) -> &[Place] {
        &self.places[self.within(row)]
    }

    fn at(&self, row: usize, column: usize) -> Option<&Place> {
        let cells = self.row(row);
        let found = cells.binary_search_by_key(&column, |cell| cell.column as usize);
        found.ok().map(|at| &cells[at])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Json,
    Csv,
}

pub struct Table {
    text: Vec<u8>,
    source: Source,
    columns: Vec<Column>,
    cells: Cells,
}

/// It may hold anything: `Debug` says how much.
impl std::fmt::Debug for Table {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Table")
            .field("rows", &self.rows())
            .field("columns", &self.columns.len())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// `None`: a record has more values than the CSV's header has names.
    pub name: Option<String>,
    /// How many characters its longest value has, of the first rows, and its name.
    pub longest: usize,
}

/// What a cell shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub kind: Kind,
    /// Only its start, when it `is_cut`.
    pub text: String,
    pub is_cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its place in the list, from 0, however the table is arranged.
    pub place: usize,
    /// One for each column of the window. `None`: this one has no such field.
    pub cells: Vec<Option<Shown>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub column: usize,
    pub descending: bool,
}

/// Which rows are seen, and in what order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arranged {
    /// `None`: every one, as they came.
    rows: Option<Vec<u32>>,
}

impl Arranged {
    pub const AS_IT_CAME: Self = Self { rows: None };
}

/// Why a table is not arranged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotArranged {
    #[error("it was stopped")]
    Stopped,
    #[error(transparent)]
    Search(#[from] SearchProblem),
}

/// What a column is sorted by. The kinds go in this order.
enum Key<'a> {
    Number(Number),
    /// Without regard to case.
    Text(String),
    Bool(&'a [u8]),
    Inside(Cow<'a, str>),
}

impl Key<'_> {
    fn rank(&self) -> u8 {
        match self {
            Self::Number(_) => 0,
            Self::Text(_) => 1,
            Self::Bool(_) => 2,
            Self::Inside(_) => 3,
        }
    }

    fn compared(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Number(one), Self::Number(other)) => one.in_order(*other),
            (Self::Text(one), Self::Text(other)) => one.cmp(other),
            (Self::Bool(one), Self::Bool(other)) => one.cmp(other),
            (Self::Inside(one), Self::Inside(other)) => one.cmp(other),
            (Self::Number(_) | Self::Text(_) | Self::Bool(_) | Self::Inside(_), _) => {
                self.rank().cmp(&other.rank())
            }
        }
    }
}

impl Table {
    fn new(text: Vec<u8>, source: Source, names: Vec<Option<String>>, cells: Cells) -> Self {
        let longest = |name: &Option<String>| name.as_ref().map_or(0, |name| length(name));
        let columns = names.into_iter().map(|name| Column {
            longest: longest(&name),
            name,
        });
        let mut table = Self {
            text,
            source,
            columns: columns.collect(),
            cells,
        };
        for row in 0..table.rows().min(MEASURED) {
            for at in table.cells.within(row) {
                let place = table.cells.places[at];
                let long = length(&table.says(&place));
                let column = &mut table.columns[place.column as usize];
                column.longest = column.longest.max(long);
            }
        }
        table
    }

    pub fn rows(&self) -> usize {
        self.cells.ends.len()
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    /// How many rows are seen.
    pub fn seen(&self, arranged: &Arranged) -> usize {
        arranged.rows.as_ref().map_or(self.rows(), Vec::len)
    }

    /// The row that is seen at `at`.
    fn row_at(&self, arranged: &Arranged, at: usize) -> Option<usize> {
        match &arranged.rows {
            None => (at < self.rows()).then_some(at),
            Some(rows) => rows.get(at).map(|row| *row as usize),
        }
    }

    /// The whole of what a cell says.
    fn says(&self, place: &Place) -> Cow<'_, str> {
        let raw = &self.text[place.start as usize..place.end as usize];
        match (self.source, place.kind) {
            (Source::Csv, _) => csv::unquoted(raw),
            (Source::Json, Kind::Text) => unquoted(raw),
            (Source::Json, Kind::Inside) => json::compact(raw),
            (Source::Json, Kind::Number | Kind::Bool | Kind::Null) => String::from_utf8_lossy(raw),
        }
    }

    /// A window of the rows that are seen. It ends where the table does.
    pub fn window(
        &self,
        arranged: &Arranged,
        first: usize,
        count: usize,
        columns: Range<usize>,
    ) -> Vec<Row> {
        let end = columns.end.min(self.columns.len());
        let columns = columns.start.min(end)..end;
        let columns = columns.start..columns.end.min(columns.start + WINDOW_COLUMNS);
        let rows = first..first.saturating_add(count.min(WINDOW_ROWS));
        rows.map_while(|at| self.row_at(arranged, at))
            .map(|place| {
                let cell = |column| self.cells.at(place, column).map(|cell| self.shown(cell));
                Row {
                    place,
                    cells: columns.clone().map(cell).collect(),
                }
            })
            .collect()
    }

    fn shown(&self, place: &Place) -> Shown {
        let whole = self.says(place);
        let cut = whole.char_indices().nth(SHOWN).map(|(at, _)| at);
        Shown {
            kind: place.kind,
            text: whole[..cut.unwrap_or(whole.len())].to_owned(),
            is_cut: cut.is_some(),
        }
    }

    /// The whole of a cell that is seen. `None`: there is nothing.
    pub fn cell(&self, arranged: &Arranged, at: usize, column: usize) -> Option<String> {
        let row = self.row_at(arranged, at)?;
        let place = self.cells.at(row, column)?;
        Some(self.says(place).into_owned())
    }

    /// The rows where some cell has the text of `filter`, whatever its case, by the order of
    /// `sort`. With an empty text they are all.
    pub fn arranged(
        &self,
        filter: &str,
        sort: Option<Sort>,
        stop: &Stop,
    ) -> Result<Arranged, NotArranged> {
        if filter.is_empty() && sort.is_none() {
            return Ok(Arranged::AS_IT_CAME);
        }
        let watch = Watch::new(stop);
        let look = || watch.look().map_err(|_| NotArranged::Stopped);
        // They fit: there are no more rows than the text has bytes, and it fits.
        let mut rows: Vec<u32> = (0..self.rows() as u32).collect();
        if !filter.is_empty() {
            let text = SearchText::new(filter, false)?;
            let mut kept = Vec::new();
            for row in rows {
                look()?;
                let cells = self.cells.row(row as usize);
                if cells.iter().any(|cell| text.is_in(&self.says(cell))) {
                    kept.push(row);
                }
            }
            rows = kept;
        }
        if let Some(Sort { column, descending }) = sort {
            let mut keys = Vec::with_capacity(rows.len());
            for row in rows {
                look()?;
                keys.push((row, self.key(row as usize, column)));
            }
            keys.sort_by(|(_, one), (_, other)| match (one, other) {
                (Some(one), Some(other)) if descending => other.compared(one),
                (Some(one), Some(other)) => one.compared(other),
                // What has nothing goes last, in either order.
                (one, other) => other.is_some().cmp(&one.is_some()),
            });
            look()?;
            rows = keys.into_iter().map(|(row, _)| row).collect();
        }
        Ok(Arranged { rows: Some(rows) })
    }

    fn key(&self, row: usize, column: usize) -> Option<Key<'_>> {
        let place = self.cells.at(row, column)?;
        let raw = &self.text[place.start as usize..place.end as usize];
        match place.kind {
            Kind::Null => None,
            Kind::Number => Some(Key::Number(Number::of(self.says(place).as_bytes()))),
            Kind::Bool => Some(Key::Bool(raw)),
            Kind::Inside => Some(Key::Inside(self.says(place))),
            Kind::Text => {
                let text = self.says(place);
                (!text.is_empty()).then(|| Key::Text(text.to_lowercase()))
            }
        }
    }

    /// The rows that are seen as CSV (RFC 4180), under the names of the columns. A value goes as
    /// it is: one that a spreadsheet takes for a formula too.
    fn write_csv(&self, arranged: &Arranged, to: &mut impl Write) -> io::Result<()> {
        let names = self.columns.iter().map(|column| column.name.as_deref());
        csv::write_record(names.map(|name| name.unwrap_or_default().into()), to)?;
        for at in 0..self.seen(arranged) {
            let Some(row) = self.row_at(arranged, at) else {
                break;
            };
            let mut cells = self.cells.row(row).iter().peekable();
            let record = (0..self.columns.len()).map(|column| {
                match cells.next_if(|cell| cell.column as usize == column) {
                    Some(cell) if cell.kind != Kind::Null => self.says(cell),
                    _ => Cow::Borrowed(""),
                }
            });
            csv::write_record(record, to)?;
        }
        Ok(())
    }

    /// The rows that are seen as CSV, to be copied. `None`: it is too long for that.
    pub fn csv(&self, arranged: &Arranged) -> Option<String> {
        let mut to = Short(Vec::new());
        self.write_csv(arranged, &mut to).ok()?;
        String::from_utf8(to.0).ok()
    }

    /// Writes the rows that are seen as CSV to `path`. What was there is replaced only once all
    /// of it is written.
    pub fn save_csv(&self, arranged: &Arranged, path: &Path) -> io::Result<()> {
        write_new(path, |file| {
            let mut file = io::BufWriter::new(file);
            self.write_csv(arranged, &mut file)?;
            file.flush()
        })
    }
}

/// What is written up to `MOST_COPIED`, and no more.
struct Short(Vec<u8>);

impl Write for Short {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.len() + bytes.len() > MOST_COPIED {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// How many characters are seen of a text, up to what a cell shows.
fn length(text: &str) -> usize {
    text.chars().take(SHOWN).count()
}

impl Body {
    /// A list of its JSON as a table: the one that it is, or the one that `path` finds. Several
    /// objects that a path finds are a list too, and so are the ones that go one after another.
    pub fn json_table(&self, path: Option<&BodyPath>, stop: &Stop) -> Result<Table, NotTable> {
        let watch = Watch::new(stop);
        json::table(self.whole()?, path, &watch)
    }

    /// Its CSV as a table: its first record has the names.
    pub fn csv_table(&self, stop: &Stop) -> Result<Table, NotTable> {
        let watch = Watch::new(stop);
        csv::table(self.whole()?, &watch)
    }
}
