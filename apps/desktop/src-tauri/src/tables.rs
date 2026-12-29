//! A list of an answer as a table. The core keeps it, and the page reads a window of its cells
//! at a time.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use specta::Type;
use specta_typescript::Number;
use spelaionapi_core::body::{Format, Look};
use spelaionapi_core::paths::{BodyPath, Stop};
use spelaionapi_core::table::{Arranged, Kind, NotArranged, NotTable, Shown, Sort};
use spelaionapi_desktop_macros::command;
use tauri::{State, WebviewWindow};

use crate::answers::{blocking, save_as};
use crate::error::{CmdResult, CommandError};
use crate::paths::{not_found, not_written};
use crate::sends::{SeenTable, Sends};

/// Why there is no table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NoTableItem {
    /// It is not a list of objects, nor a CSV.
    NotList,
    TooWide,
    TooLarge,
    Stopped,
    /// To be copied: it can be saved.
    TooLongToCopy,
}

fn no_table(problem: NoTableItem) -> CommandError {
    CommandError::NoTable { problem }
}

fn not_table(path: &str, problem: NotTable) -> CommandError {
    match problem {
        NotTable::NotList => no_table(NoTableItem::NotList),
        NotTable::TooWide => no_table(NoTableItem::TooWide),
        NotTable::TooLarge => no_table(NoTableItem::TooLarge),
        NotTable::NotFound(problem) => not_found(path, problem),
    }
}

/// A table with the rows that are seen of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TableItem {
    /// What it is called by. Arranging it makes another.
    pub table: u32,
    /// How many are seen, of `rows`.
    #[specta(type = Number)]
    pub seen: usize,
    #[specta(type = Number)]
    pub rows: usize,
}

fn item(number: u32, seen: &SeenTable) -> TableItem {
    TableItem {
        table: number,
        seen: seen.table.seen(&seen.arranged),
        rows: seen.table.rows(),
    }
}

/// Reads an answer as a table: the list that a path finds in it, or itself with no path. The one
/// before stays until this one is read.
#[command]
pub async fn make_table(
    send: u32,
    path: Option<String>,
    sends: State<'_, Sends>,
) -> CmdResult<TableItem> {
    let answer = sends.answer(send)?;
    let is_csv = match answer.look() {
        Look::Csv => true,
        Look::Formatted(Format::Json) => false,
        Look::Text | Look::Formatted(Format::Xml) | Look::Picture(_) => {
            return Err(no_table(NoTableItem::NotList));
        }
    };
    let read = path.as_deref().map(|path| {
        BodyPath::read(path, Format::Json).map_err(|problem| not_written(path, problem))
    });
    let read = read.transpose()?;
    let stop = Stop::default();
    let number = sends.tabling(send, stop.clone())?;
    let table = blocking(move || {
        let table = if is_csv {
            answer.body.csv_table(&stop)
        } else {
            answer.body.json_table(read.as_ref(), &stop)
        };
        table.map_err(|problem| not_table(&path.unwrap_or_default(), problem))
    })
    .await?;
    let seen = SeenTable {
        table: Arc::new(table),
        arranged: Arc::new(Arranged::AS_IT_CAME),
    };
    let item = item(number, &seen);
    sends.tabled(send, number, seen)?;
    Ok(item)
}

#[derive(Debug, Clone, Copy, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SortItem {
    pub column: u32,
    pub descending: bool,
}

/// Has only the rows of its table with a text in some cell, whatever its case, by the order of a
/// column. An empty text is in every row, and with no `sort` they go as they came.
#[command]
pub async fn arrange_table(
    send: u32,
    filter: String,
    sort: Option<SortItem>,
    sends: State<'_, Sends>,
) -> CmdResult<TableItem> {
    let table = sends.any_table(send)?;
    let stop = Stop::default();
    let number = sends.tabling(send, stop.clone())?;
    let sort = sort.map(|SortItem { column, descending }| Sort {
        column: column as usize,
        descending,
    });
    let seen = blocking(move || {
        let arranged = table.arranged(&filter, sort, &stop);
        let arranged = arranged.map_err(|problem| match problem {
            NotArranged::Stopped => no_table(NoTableItem::Stopped),
            NotArranged::Search(problem) => CommandError::NotSearched {
                problem: problem.into(),
            },
        })?;
        let arranged = Arc::new(arranged);
        Ok(SeenTable { table, arranged })
    })
    .await?;
    let item = item(number, &seen);
    sends.tabled(send, number, seen)?;
    Ok(item)
}

/// Stops reading an answer as a table, and lets go of the one there is.
#[command]
pub async fn stop_table(send: u32, sends: State<'_, Sends>) -> CmdResult<()> {
    sends.stop_table(send);
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ColumnItem {
    /// `null`: the header of the CSV has no name for it.
    pub name: Option<String>,
    /// How many characters its longest value has, of the first rows, and its name.
    #[specta(type = Number)]
    pub longest: usize,
}

#[command]
pub async fn table_columns(
    send: u32,
    table: u32,
    sends: State<'_, Sends>,
) -> CmdResult<Vec<ColumnItem>> {
    let SeenTable { table, .. } = sends.table(send, table)?;
    let columns = table.columns().iter();
    Ok(columns
        .map(|column| ColumnItem {
            name: column.name.clone(),
            longest: column.longest,
        })
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CellKindItem {
    Text,
    Number,
    Bool,
    Null,
    Inside,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CellItem {
    pub kind: CellKindItem,
    /// Only its start, when it `is_cut`.
    pub text: String,
    pub is_cut: bool,
}

impl From<Shown> for CellItem {
    fn from(shown: Shown) -> Self {
        Self {
            kind: match shown.kind {
                Kind::Text => CellKindItem::Text,
                Kind::Number => CellKindItem::Number,
                Kind::Bool => CellKindItem::Bool,
                Kind::Null => CellKindItem::Null,
                Kind::Inside => CellKindItem::Inside,
            },
            text: shown.text,
            is_cut: shown.is_cut,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TableRowItem {
    /// Its place in the list, from 0, however it is arranged.
    #[specta(type = Number)]
    pub place: usize,
    /// One for each column of the window. `null`: this one has no such field.
    pub cells: Vec<Option<CellItem>>,
}

#[derive(Debug, Clone, Copy, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TableWindowItem {
    /// The first row of the ones that are seen, from 0.
    pub first: u32,
    pub count: u16,
    pub first_column: u32,
    pub columns: u16,
}

/// The cells of a window of a table.
#[command]
pub async fn read_table(
    send: u32,
    table: u32,
    window: TableWindowItem,
    sends: State<'_, Sends>,
) -> CmdResult<Vec<TableRowItem>> {
    let seen = sends.table(send, table)?;
    blocking(move || {
        let from = window.first_column as usize;
        let rows = seen.table.window(
            &seen.arranged,
            window.first as usize,
            window.count.into(),
            from..from + usize::from(window.columns),
        );
        let row = |row: spelaionapi_core::table::Row| TableRowItem {
            place: row.place,
            cells: row
                .cells
                .into_iter()
                .map(|cell| cell.map(CellItem::from))
                .collect(),
        };
        Ok(rows.into_iter().map(row).collect())
    })
    .await
}

/// The rows that are seen of a table as CSV, to be copied.
#[command]
pub async fn copy_table(send: u32, table: u32, sends: State<'_, Sends>) -> CmdResult<String> {
    let seen = sends.table(send, table)?;
    blocking(move || {
        let csv = seen.table.csv(&seen.arranged);
        csv.ok_or(no_table(NoTableItem::TooLongToCopy))
    })
    .await
}

/// The whole of a cell; `null` when there is nothing in it.
#[command]
pub async fn copy_cell(
    send: u32,
    table: u32,
    row: u32,
    column: u32,
    sends: State<'_, Sends>,
) -> CmdResult<Option<String>> {
    let seen = sends.table(send, table)?;
    let cell = move || {
        seen.table
            .cell(&seen.arranged, row as usize, column as usize)
    };
    blocking(move || Ok(cell())).await
}

/// Asks the person for a file, in the system's own dialog, and writes to it the rows that are
/// seen of a table as CSV. Answers with the file, or `null` when the person closed the dialog.
#[command]
pub async fn save_table(
    send: u32,
    table: u32,
    window: WebviewWindow,
    sends: State<'_, Sends>,
) -> CmdResult<Option<String>> {
    let seen = sends.table(send, table)?;
    save_as(&window, "response.csv".to_owned(), move |path| {
        seen.table.save_csv(&seen.arranged, path)
    })
    .await
}
