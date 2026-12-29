//! CSV, read and written as RFC 4180 says. What is read can also have its values between
//! semicolons, tabs or bars, and its lines end in any way.

use std::borrow::Cow;
use std::io::{self, Write};

use super::{Cells, Kind, MOST_COLUMNS, NotTable, Place, Source, Table};
use crate::body::is_json_word;
use crate::paths::{NotFound, Watch};

/// What can go between two values. Of the ones that are in the first record, the one that is
/// more times; of two, the first here.
const SEPARATORS: [u8; 4] = *b",;\t|";

/// Where a value is in the text, with its quotes, and what is after it.
struct Value {
    start: usize,
    end: usize,
    ends_record: bool,
}

/// The value that starts at `start`. `None`: its quotes do not end.
fn value(text: &[u8], start: usize, separator: Option<u8>) -> Option<Value> {
    let mut at = start;
    if text.get(at) == Some(&b'"') {
        at += 1;
        loop {
            at += memchr::memchr(b'"', text.get(at..)?)? + 1;
            if text.get(at) != Some(&b'"') {
                break;
            }
            at += 1;
        }
    }
    let is_end = |byte: &u8| matches!(byte, b'\n' | b'\r') || Some(*byte) == separator;
    let rest = &text[at..];
    let end = at + rest.iter().position(is_end).unwrap_or(rest.len());
    Some(Value {
        start,
        end,
        ends_record: text.get(end).is_none_or(|byte| Some(*byte) != separator),
    })
}

/// Where the next record starts, after the line end that is at `at`, if there is one.
fn after_line(text: &[u8], at: usize) -> usize {
    match text.get(at..) {
        Some([b'\r', b'\n', ..]) => at + 2,
        Some([_, ..]) => at + 1,
        _ => at,
    }
}

fn separator_of(text: &[u8], start: usize) -> u8 {
    let mut counts = [0_usize; SEPARATORS.len()];
    let mut in_quotes = false;
    for byte in &text[start..] {
        match byte {
            b'"' => in_quotes = !in_quotes,
            _ if in_quotes => {}
            b'\n' | b'\r' => break,
            byte => {
                if let Some(at) = SEPARATORS.iter().position(|one| one == byte) {
                    counts[at] += 1;
                }
            }
        }
    }
    let most = counts.iter().copied().max().unwrap_or_default();
    let at = counts.iter().position(|count| *count == most);
    SEPARATORS[at.unwrap_or_default()]
}

pub(super) fn table(text: Vec<u8>, watch: &Watch) -> Result<Table, NotTable> {
    // Every place in it is kept in 32 bits.
    if u32::try_from(text.len()).is_err() {
        return Err(NotFound::TooLong.into());
    }
    let is_line_end = |byte: &u8| matches!(byte, b'\n' | b'\r');
    let mut at = if text.starts_with(b"\xef\xbb\xbf") {
        3
    } else {
        0
    };
    while text.get(at).is_some_and(is_line_end) {
        at += 1;
    }
    let separator = separator_of(&text, at);
    let mut names: Vec<Option<String>> = Vec::new();
    let mut cells = Cells::default();
    let mut is_header = true;
    while at < text.len() {
        // A line with nothing is no record.
        if text.get(at).is_some_and(is_line_end) {
            at += 1;
            continue;
        }
        let mut column = 0;
        loop {
            watch.look()?;
            let value = value(&text, at, Some(separator)).ok_or(NotFound::Malformed)?;
            let raw = &text[value.start..value.end];
            if column == names.len() {
                if column == MOST_COLUMNS {
                    return Err(NotTable::TooWide);
                }
                names.push(is_header.then(|| unquoted(raw).into_owned()));
            }
            if !is_header {
                cells.put(Place {
                    column: column as u32,
                    start: value.start as u32,
                    end: value.end as u32,
                    kind: kind_of(raw),
                })?;
            }
            column += 1;
            if value.ends_record {
                at = after_line(&text, value.end);
                break;
            }
            at = value.end + 1;
        }
        if !is_header {
            cells.end_row();
        }
        is_header = false;
    }
    Ok(Table::new(text, Source::Csv, names, cells))
}

/// A value of a CSV is a text, unless it is written as a number of JSON: `007` is not one.
fn kind_of(raw: &[u8]) -> Kind {
    let inside = raw
        .strip_prefix(b"\"")
        .and_then(|raw| raw.strip_suffix(b"\""));
    let raw = inside.unwrap_or(raw);
    let is_number = raw
        .first()
        .is_some_and(|byte| byte.is_ascii_digit() || *byte == b'-');
    if is_number && is_json_word(raw) {
        Kind::Number
    } else {
        Kind::Text
    }
}

/// What a value says. What is after its quotes, which nothing should be, goes with it.
pub(super) fn unquoted(raw: &[u8]) -> Cow<'_, str> {
    let Some(quoted) = raw.strip_prefix(b"\"") else {
        return String::from_utf8_lossy(raw);
    };
    let mut said = Vec::with_capacity(quoted.len());
    let mut rest = quoted;
    while let Some(at) = memchr::memchr(b'"', rest) {
        said.extend_from_slice(&rest[..at]);
        rest = &rest[at + 1..];
        let Some(after) = rest.strip_prefix(b"\"") else {
            break;
        };
        said.push(b'"');
        rest = after;
    }
    said.extend_from_slice(rest);
    Cow::Owned(String::from_utf8_lossy(&said).into_owned())
}

pub(super) fn write_record<'a>(
    values: impl Iterator<Item = Cow<'a, str>>,
    to: &mut impl Write,
) -> io::Result<()> {
    let mut is_empty = true;
    for (at, value) in values.enumerate() {
        if at > 0 {
            to.write_all(b",")?;
        }
        is_empty = at == 0 && value.is_empty();
        let has = |letters: &[char]| value.contains(letters);
        if has(&[',', '"', '\n', '\r']) || value.starts_with(' ') || value.ends_with(' ') {
            to.write_all(b"\"")?;
            to.write_all(value.replace('"', "\"\"").as_bytes())?;
            to.write_all(b"\"")?;
        } else {
            to.write_all(value.as_bytes())?;
        }
    }
    // A record with one value and nothing in it would be a line with nothing.
    if is_empty {
        to.write_all(b"\"\"")?;
    }
    to.write_all(b"\r\n")
}
