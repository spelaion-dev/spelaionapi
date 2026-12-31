//! Rows merged into the ones a file has (`headers = [{ … }]`), so that a row that changes is one
//! line of a diff: each one keeps its place, its comments and how it is written.

use std::collections::{BTreeMap, VecDeque};

use spelaion_files::edit::merge_tables;
use toml_edit::{Array, ArrayOfTables, InlineTable, Item, TableLike, Value};

const INDENT: &str = "\n  ";

/// What a row is that does not say it.
const USUAL: [(&str, bool); 2] = [("enabled", true), ("encoded", false)];

/// Writes `rows` one per line.
pub(super) fn lay_out(rows: &mut Array) {
    if rows.is_empty() {
        return;
    }
    for row in rows.iter_mut() {
        row.decor_mut().set_prefix(INDENT);
        row.decor_mut().set_suffix("");
    }
    rows.set_trailing("\n");
    rows.set_trailing_comma(true);
}

/// Makes the rows of `old` say what `new` says.
pub(super) fn merge_rows(old: &mut Item, new: &Array) {
    match old {
        Item::Value(Value::Array(rows)) if new.is_empty() => {
            // With none before either, it is as someone wrote it.
            if !rows.is_empty() {
                rows.clear();
                rows.set_trailing("");
                rows.set_trailing_comma(false);
            }
        }
        Item::Value(Value::Array(rows)) => merge_array(rows, new),
        Item::ArrayOfTables(tables) if !new.is_empty() => merge_array_of_tables(tables, new),
        Item::None | Item::Value(_) | Item::Table(_) | Item::ArrayOfTables(_) => {
            *old = Item::Value(Value::Array(new.clone()));
        }
    }
}

/// A row as the file has it.
struct Written {
    /// From the end of the line before: its own comments and its indentation.
    before: String,
    row: Value,
    /// After its comma, in its line: ` # why`.
    after: String,
}

/// An array taken apart, so that each comment goes with its row.
struct Rows {
    /// After the `[`, in its line.
    head: String,
    rows: Vec<Option<Written>>,
    /// After the last row's line.
    foot: String,
}

/// `text` between two rows: what is of the line of the first one, and what is of the second.
fn split_line(text: &str) -> (String, String) {
    match text.find('\n') {
        Some(end) => (text[..end].to_owned(), text[end..].to_owned()),
        None => (String::new(), text.to_owned()),
    }
}

impl Rows {
    fn of(array: &Array) -> Self {
        let text = |raw: Option<&toml_edit::RawString>| {
            raw.and_then(|raw| raw.as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let mut head = None;
        let mut rows: Vec<Written> = Vec::new();
        let mut end = String::new();
        let last = array.len().saturating_sub(1);
        for (n, row) in array.iter().enumerate() {
            let (line, before) = split_line(&text(row.decor().prefix()));
            match rows.last_mut() {
                Some(previous) => previous.after = line,
                None => head = Some(line),
            }
            let mut row = row.clone();
            // With no comma after it, what follows the last row is written as part of it.
            if n == last && !array.trailing_comma() {
                end = text(row.decor().suffix());
                row.decor_mut().set_suffix("");
            }
            rows.push(Written {
                before,
                row,
                after: String::new(),
            });
        }
        end.push_str(array.trailing().as_str().unwrap_or_default());
        let (line, foot) = split_line(&end);
        match rows.last_mut() {
            Some(previous) => previous.after = line,
            None => head = Some(line),
        }
        Self {
            head: head.unwrap_or_default(),
            rows: rows.into_iter().map(Some).collect(),
            foot,
        }
    }

    /// What new rows are written after: a line and the others' indentation, or nothing when
    /// they are all in one line.
    fn indent(&self) -> Option<String> {
        if self.rows.is_empty() {
            return Some(INDENT.to_owned());
        }
        self.rows
            .iter()
            .flatten()
            .find_map(|row| row.before.rfind('\n').map(|at| row.before[at..].to_owned()))
    }
}

fn merge_array(old: &mut Array, new: &Array) {
    let pairs = pair(&said_by(old), &said_by(new));
    let mut written = Rows::of(old);
    let indent = written.indent();
    let comma = old.is_empty() || old.trailing_comma();
    let first_before = written.rows.first().and_then(Option::as_ref);
    let first_before = first_before.map_or(String::new(), |row| row.before.clone());

    let mut merged = Array::new();
    // What is still to be written in the line of the row before.
    let mut line = std::mem::take(&mut written.head);
    for (n, (new_row, paired)) in new.iter().zip(pairs).enumerate() {
        let old_row = paired.and_then(|at| Some((at, written.rows.get_mut(at)?.take()?)));
        let (mut before, mut row, after) = match old_row {
            Some((at, old_row)) => {
                let mut row = old_row.row;
                merge_row(&mut row, new_row);
                let before = match &indent {
                    // All in one line: only the first has nothing before it.
                    None if n > 0 && at == 0 => " ".to_owned(),
                    None if n == 0 => first_before.clone(),
                    None | Some(_) => old_row.before,
                };
                (before, row, old_row.after)
            }
            None => {
                let before = match &indent {
                    Some(indent) => indent.clone(),
                    None if n == 0 => first_before.clone(),
                    None => " ".to_owned(),
                };
                (before, new_row.clone(), String::new())
            }
        };
        if line.contains('#') && !before.starts_with('\n') {
            before.insert_str(0, indent.as_deref().unwrap_or(INDENT));
        }
        row.decor_mut().set_prefix(format!("{line}{before}"));
        if paired.is_none() {
            row.decor_mut().set_suffix("");
        }
        merged.push_formatted(row);
        line = after;
    }
    let ends_in_a_line_of_its_own = indent.is_some() && old.is_empty();
    if (line.contains('#') || ends_in_a_line_of_its_own) && !written.foot.starts_with('\n') {
        written.foot.insert(0, '\n');
    }
    merged.set_trailing(format!("{line}{}", written.foot));
    merged.set_trailing_comma(comma);
    *merged.decor_mut() = old.decor().clone();
    *old = merged;
}

/// `[[headers]]`: the same, a table each.
fn merge_array_of_tables(old: &mut ArrayOfTables, new: &Array) {
    let old_says: Vec<Said> = old.iter().map(|table| said(table)).collect();
    let pairs = pair(&old_says, &said_by(new));
    let in_place = old.len() == new.len() && pairs.iter().copied().eq((0..old.len()).map(Some));
    let first = old.iter().filter_map(toml_edit::Table::position).min();
    let mut merged = ArrayOfTables::new();
    for (new_row, paired) in new.iter().zip(pairs) {
        let Some(new_row) = new_row.as_inline_table() else {
            continue;
        };
        let mut table = match paired.and_then(|at| old.get(at)) {
            Some(old_table) => {
                let mut table = old_table.clone();
                let new_row = with_explicit(&table, new_row);
                merge_tables(&mut table, &new_row, false);
                table
            }
            None => {
                let mut table = new_row.clone().into_table();
                table.decor_mut().set_prefix("\n");
                table
            }
        };
        // Tables are written by their position in the file: with the same one, in this order.
        if !in_place {
            table.set_position(first);
        }
        merged.push(table);
    }
    *old = merged;
}

/// Makes the row `old` say what `new` says.
pub(super) fn merge_row(old: &mut Value, new: &Value) {
    let (Some(old), Some(new)) = (old.as_inline_table_mut(), new.as_inline_table()) else {
        return;
    };
    let new = with_explicit(old, new);
    let last = |table: &InlineTable| table.iter().last().map(|(key, _)| key.to_owned());
    // The space before the `}` is written as part of the last value, and another one may be the
    // last now.
    let mut space = None;
    if let Some(value) = last(old).and_then(|key| old.get_mut(&key)) {
        space = value.decor().suffix().cloned();
        if space.is_some() {
            value.decor_mut().set_suffix("");
        }
    }
    merge_tables(old, &new, true);
    if let (Some(space), Some(key)) = (space, last(old))
        && let Some(value) = old.get_mut(&key)
    {
        value.decor_mut().set_suffix(space);
    }
}

/// `new`, with what `old` writes though it need not: `enabled = true`, `encoded = false`.
fn with_explicit(old: &dyn TableLike, new: &InlineTable) -> InlineTable {
    let mut new = new.clone();
    for (key, usual) in USUAL {
        let is_explicit = old.get(key).and_then(Item::as_bool) == Some(usual);
        if is_explicit && !new.contains_key(key) {
            new.insert(key, usual.into());
        }
    }
    new
}

/// What a row says, however it is written.
type Said = BTreeMap<String, String>;

fn said(row: &dyn TableLike) -> Said {
    row.iter()
        .filter_map(|(key, item)| {
            let value = match (item.as_str(), item.as_bool()) {
                (Some(text), _) => text.to_owned(),
                (None, Some(is)) if !USUAL.contains(&(key, is)) => is.to_string(),
                (None, Some(_) | None) => return None,
            };
            Some((key.to_owned(), value))
        })
        .collect()
}

fn said_by(rows: &Array) -> Vec<Said> {
    rows.iter()
        .map(|row| {
            row.as_inline_table()
                .map(|row| said(row))
                .unwrap_or_default()
        })
        .collect()
}

/// Which old row each new one is: the same one, wherever it is now; one of the same name
/// between the same two; or, when as many are left between them, the one in its place.
fn pair(old: &[Said], new: &[Said]) -> Vec<Option<usize>> {
    let mut paired = vec![None; new.len()];
    let mut free = vec![true; old.len()];
    let join = |paired: &mut Vec<Option<usize>>, free: &mut Vec<bool>, pairs: &[Pair]| {
        for (o, n) in pairs {
            paired[*n] = Some(*o);
            free[*o] = false;
        }
    };
    let olds: Vec<usize> = (0..old.len()).collect();
    let news: Vec<usize> = (0..new.len()).collect();
    let same = common(&olds, &news, |o, n| old[o] == new[n]);
    join(&mut paired, &mut free, &same);
    for n in 0..new.len() {
        if paired[n].is_none()
            && let Some(o) = (0..old.len()).find(|o| free[*o] && old[*o] == new[n])
        {
            join(&mut paired, &mut free, &[(o, n)]);
        }
    }
    for (olds, news) in gaps(&olds, &news, &same) {
        let olds: Vec<usize> = olds.into_iter().filter(|o| free[*o]).collect();
        let news: Vec<usize> = news.into_iter().filter(|n| paired[*n].is_none()).collect();
        let named = common(&olds, &news, |o, n| {
            old[o].get("name") == new[n].get("name")
        });
        join(&mut paired, &mut free, &named);
        for (olds, news) in gaps(&olds, &news, &named) {
            if olds.len() == news.len() {
                let pairs: Vec<Pair> = olds.into_iter().zip(news).collect();
                join(&mut paired, &mut free, &pairs);
            }
        }
    }
    paired
}

/// An old row and a new one.
type Pair = (usize, usize);

/// The longest list of pairs that are the `same`, in the order of both.
fn common(olds: &[usize], news: &[usize], same: impl Fn(usize, usize) -> bool) -> Vec<Pair> {
    let width = news.len() + 1;
    // The longest from each pair on.
    let mut longest = vec![0_u32; (olds.len() + 1) * width];
    for (i, o) in olds.iter().enumerate().rev() {
        for (j, n) in news.iter().enumerate().rev() {
            longest[i * width + j] = if same(*o, *n) {
                longest[(i + 1) * width + j + 1] + 1
            } else {
                longest[(i + 1) * width + j].max(longest[i * width + j + 1])
            };
        }
    }
    let mut pairs = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < olds.len() && j < news.len() {
        if same(olds[i], news[j]) {
            pairs.push((olds[i], news[j]));
            i += 1;
            j += 1;
        } else if longest[(i + 1) * width + j] >= longest[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

/// What is left between each two `pairs`, before the first and after the last.
fn gaps(olds: &[usize], news: &[usize], pairs: &[Pair]) -> Vec<(Vec<usize>, Vec<usize>)> {
    let mut olds: VecDeque<usize> = olds.iter().copied().collect();
    let mut news: VecDeque<usize> = news.iter().copied().collect();
    let mut gaps = Vec::new();
    for (old, new) in pairs {
        gaps.push((until(&mut olds, *old), until(&mut news, *new)));
    }
    gaps.push((olds.into(), news.into()));
    gaps
}

/// Takes what is before `end`, and `end`, which is not given back.
fn until(rows: &mut VecDeque<usize>, end: usize) -> Vec<usize> {
    let mut before = Vec::new();
    while let Some(row) = rows.pop_front() {
        if row == end {
            break;
        }
        before.push(row);
    }
    before
}
