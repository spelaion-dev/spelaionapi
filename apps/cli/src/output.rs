//! What is written. Somebody else wrote much of it, a server or a team, so what a terminal would
//! take for an order is shown and not obeyed. What goes to a file or to another program is as it
//! came.

use std::fmt::Display;
use std::io::{self, IsTerminal as _, Write as _};

use spelaionapi_core::body::Body;
use spelaionapi_core::trust::visible;

/// Bytes that are written at once.
const PIECE: usize = 64 * 1024;
/// Rows of a body that are read at once.
const ROWS: usize = 500;

/// Says something to whoever ran it, apart from what was asked for. It is one line, whatever is in
/// it: a name cannot pass for another thing that is said.
pub fn say(command: &str, what: impl Display) {
    // With nobody who reads it, it goes on.
    let _ = writeln!(
        io::stderr(),
        "spelaionapi {command}: {}",
        visible(&what.to_string(), false)
    );
}

/// One line of what was asked for, with its fields apart from each other by a tab.
pub fn line(fields: &[&str]) -> io::Result<()> {
    let fields: Vec<String> = fields.iter().map(|field| visible(field, false)).collect();
    writeln!(io::stdout(), "{}", fields.join("\t"))
}

/// Whether what was written ended well. Whoever reads it can have had enough, as `head` does.
pub fn is_written(result: &io::Result<()>) -> bool {
    match result {
        Ok(()) => true,
        Err(error) => error.kind() == io::ErrorKind::BrokenPipe,
    }
}

/// Writes a body as it came or, in a terminal, as text.
pub fn body(body: &Body) -> io::Result<()> {
    let mut out = io::stdout().lock();
    if out.is_terminal() {
        as_text(body, &mut out)?;
    } else {
        as_it_came(body, &mut out)?;
    }
    out.flush()
}

fn as_it_came(body: &Body, out: &mut impl io::Write) -> io::Result<()> {
    let mut from = 0;
    while from < body.len() {
        let piece = body.bytes(from, PIECE)?;
        out.write_all(&piece)?;
        from += piece.len() as u64;
    }
    Ok(())
}

fn as_text(body: &Body, out: &mut impl io::Write) -> io::Result<()> {
    let mut first = 0;
    while first < body.rows() {
        let rows = body.window(first, ROWS)?;
        if rows.is_empty() {
            break;
        }
        for row in &rows {
            // One with no line goes on with the one before.
            if first > 0 && row.line.is_some() {
                out.write_all(b"\n")?;
            }
            out.write_all(seen(&row.text).as_bytes())?;
            first += 1;
        }
    }
    if first > 0 {
        out.write_all(b"\n")?;
    }
    Ok(())
}

/// `text` without what moves or colours a terminal. The rest is as it is: a body is read, and it
/// is not what somebody decides by.
fn seen(text: &str) -> String {
    let shown = |letter: char| match letter {
        '\t' => letter,
        letter if letter.is_control() => '\u{fffd}',
        letter => letter,
    };
    text.chars().map(shown).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(bytes: &[u8]) -> String {
        let mut out = Vec::new();
        as_text(&Body::of(bytes).unwrap(), &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_terminal_is_given_text_and_no_orders() {
        let clears = text_of(b"a\x1b[2J\tb\r\nc\x07\xff\n");
        assert_eq!(clears, "a\u{fffd}[2J\tb\nc\u{fffd}\u{fffd}\n");
        // The ones of one byte in Latin-1 are orders too.
        assert_eq!(text_of("\u{9b}2J".as_bytes()), "\u{fffd}2J\n");
        assert_eq!(text_of(b""), "");
        assert_eq!(text_of(b"one"), "one\n");
    }

    #[test]
    fn a_long_text_is_all_there() {
        let lines: String = (0..1200).map(|n| format!("line {n}\n")).collect();
        assert_eq!(text_of(lines.as_bytes()).trim_end(), lines.trim_end());
        let one = "x".repeat(300_000);
        assert_eq!(text_of(one.as_bytes()), format!("{one}\n"));
    }

    #[test]
    fn anything_else_is_given_what_came() {
        let bytes: Vec<u8> = (0..200_000_u32).map(|n| (n % 251) as u8).collect();
        let mut out = Vec::new();
        as_it_came(&Body::of(&bytes).unwrap(), &mut out).unwrap();
        assert!(out == bytes);
    }
}
