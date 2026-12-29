//! A list of JSON objects as a table: a column for each different field, in the order in which
//! they are first seen.

use std::borrow::Cow;
use std::collections::HashMap;

use super::{Cells, Kind, MOST_COLUMNS, NotTable, Place, Source, Table};
use crate::paths::{BodyPath, Id, Kind as Value, Tree, Watch};

pub(super) fn table(
    text: Vec<u8>,
    path: Option<&BodyPath>,
    watch: &Watch,
) -> Result<Table, NotTable> {
    let (names, cells) = {
        let tree = Tree::read(&text, watch)?;
        let objects = objects(&tree, path, watch)?;
        read(&tree, &objects, watch)?
    };
    let names = names.into_iter().map(Some).collect();
    Ok(Table::new(text, Source::Json, names, cells))
}

/// The objects that are the rows.
fn objects(tree: &Tree<'_>, path: Option<&BodyPath>, watch: &Watch) -> Result<Vec<Id>, NotTable> {
    let (found, is_one) = match path {
        None => (tree.roots.clone(), tree.roots.len() == 1),
        Some(path) => path.find_in(tree, watch)?,
    };
    let objects = match *found {
        [list] if tree.kind(list) == Value::Array => tree.children(list).collect(),
        // One object alone is not a list, unless the path could have found more.
        [_] if is_one => return Err(NotTable::NotList),
        _ => found,
    };
    let is_object = |id: &Id| tree.kind(*id) == Value::Object;
    if objects.iter().all(is_object) {
        Ok(objects)
    } else {
        Err(NotTable::NotList)
    }
}

fn read(tree: &Tree<'_>, objects: &[Id], watch: &Watch) -> Result<(Vec<String>, Cells), NotTable> {
    let mut columns: HashMap<Cow<'_, str>, u32> = HashMap::new();
    let mut names = Vec::new();
    let mut cells = Cells::default();
    let mut row: Vec<Place> = Vec::new();
    for object in objects {
        row.clear();
        for field in tree.children(*object) {
            watch.look()?;
            let name = tree.name(field);
            let column = match columns.get(&name) {
                Some(column) => *column,
                None => {
                    if names.len() == MOST_COLUMNS {
                        return Err(NotTable::TooWide);
                    }
                    let column = names.len() as u32;
                    names.push(name.clone().into_owned());
                    columns.insert(name, column);
                    column
                }
            };
            let place = tree.place(field);
            row.push(Place {
                column,
                // They fit: the tree keeps them in 32 bits.
                start: place.start as u32,
                end: place.end as u32,
                kind: match tree.kind(field) {
                    Value::Object | Value::Array => Kind::Inside,
                    Value::Text => Kind::Text,
                    Value::Number => Kind::Number,
                    Value::True | Value::False => Kind::Bool,
                    Value::Null => Kind::Null,
                },
            });
        }
        row.sort_by_key(|cell| cell.column);
        for (at, cell) in row.iter().enumerate() {
            // Of a name that is twice, the last one, as every reader of JSON takes it.
            if row
                .get(at + 1)
                .is_none_or(|next| next.column != cell.column)
            {
                cells.put(*cell)?;
            }
        }
        cells.end_row();
    }
    Ok((names, cells))
}

/// A JSON that is well written, without the spaces that it does not need.
pub(super) fn compact(raw: &[u8]) -> Cow<'_, str> {
    if !raw.iter().any(u8::is_ascii_whitespace) {
        return String::from_utf8_lossy(raw);
    }
    let mut kept = Vec::with_capacity(raw.len());
    let (mut in_text, mut escaped) = (false, false);
    for byte in raw {
        if !in_text && byte.is_ascii_whitespace() {
            continue;
        }
        kept.push(*byte);
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = in_text,
            b'"' => in_text = !in_text,
            _ => {}
        }
    }
    let kept = String::from_utf8(kept);
    Cow::Owned(kept.unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned()))
}
