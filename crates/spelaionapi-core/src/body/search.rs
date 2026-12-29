//! Looking for a text in a body, a block at a time: from any place, forwards or backwards, and
//! round the end.

use std::io;

use regex::bytes::{Regex, RegexBuilder};

use super::Body;

/// The longest text to look for, in characters.
pub const MAX_SEARCH: usize = 1000;

const BLOCK: usize = 1024 * 1024;

/// A text to look for.
#[derive(Debug, Clone)]
pub struct SearchText {
    regex: Regex,
    /// What a match can go past the end of a block. Without regard to case, a letter's other
    /// form may be longer.
    past: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SearchProblem {
    #[error("there is nothing to look for")]
    Empty,
    #[error("a text to look for has {MAX_SEARCH} characters at the most")]
    TooLong,
}

impl SearchText {
    pub fn new(text: &str, match_case: bool) -> Result<Self, SearchProblem> {
        let length = text.chars().count();
        if length == 0 {
            return Err(SearchProblem::Empty);
        }
        if length > MAX_SEARCH {
            return Err(SearchProblem::TooLong);
        }
        let regex = RegexBuilder::new(&regex::escape(text))
            .case_insensitive(!match_case)
            .build()
            // What it could refuse is its size.
            .map_err(|_| SearchProblem::TooLong)?;
        let past = length * 4;
        Ok(Self { regex, past })
    }

    pub(crate) fn is_in(&self, text: &str) -> bool {
        self.regex.is_match(text.as_bytes())
    }
}

/// Where to start looking from. Past an end it goes on from the other one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    Top,
    /// Forwards, from the match at this offset without it.
    After(u64),
    /// Backwards, the same.
    Before(u64),
}

/// Where a text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// Of its first byte in the body: where the next search starts from.
    pub offset: u64,
    pub row: u64,
    /// The characters of the row before it, as UTF-16 counts them: how a page does.
    pub column: usize,
    /// How many it takes, counted the same way. A text that goes on in the next row takes the
    /// rest of this one.
    pub length: usize,
}

impl Body {
    pub fn find(&self, text: &SearchText, start: Start) -> io::Result<Option<Found>> {
        let end = self.len();
        let found = match start {
            Start::Top => self.forwards(text, 0, end)?,
            Start::After(at) => {
                let next = at.saturating_add(1).min(end);
                match self.forwards(text, next, end)? {
                    Some(found) => Some(found),
                    None => self.forwards(text, 0, next)?,
                }
            }
            Start::Before(at) => {
                let at = at.min(end);
                match self.backwards(text, 0, at)? {
                    Some(found) => Some(found),
                    None => self.backwards(text, at, end)?,
                }
            }
        };
        match found {
            Some((offset, length)) => self.place(offset, length),
            None => Ok(None),
        }
    }

    /// The first match that starts in `from..to`, and its length.
    fn forwards(&self, text: &SearchText, from: u64, to: u64) -> io::Result<Option<(u64, usize)>> {
        let mut at = from;
        while at < to {
            let end = to.min(at + BLOCK as u64);
            let block = self.bytes(at, (end - at) as usize + text.past)?;
            if let Some(found) = text.regex.find(&block)
                && at + (found.start() as u64) < end
            {
                return Ok(Some((at + found.start() as u64, found.len())));
            }
            at = end;
        }
        Ok(None)
    }

    /// The last one.
    fn backwards(&self, text: &SearchText, from: u64, to: u64) -> io::Result<Option<(u64, usize)>> {
        let mut end = to;
        while end > from {
            let at = from.max(end.saturating_sub(BLOCK as u64));
            let block = self.bytes(at, (end - at) as usize + text.past)?;
            let last = text
                .regex
                .find_iter(&block)
                .take_while(|found| at + (found.start() as u64) < end)
                .last();
            if let Some(found) = last {
                return Ok(Some((at + found.start() as u64, found.len())));
            }
            end = at;
        }
        Ok(None)
    }

    fn place(&self, offset: u64, length: usize) -> io::Result<Option<Found>> {
        let Some((row, span)) = self.row_of(offset)? else {
            return Ok(None);
        };
        let bytes = self.bytes(span.start, (span.end - span.start) as usize)?;
        let from = (offset - span.start) as usize;
        let to = bytes.len().min(from + length);
        let units = |bytes: &[u8]| String::from_utf8_lossy(bytes).encode_utf16().count();
        Ok(Some(Found {
            offset,
            row,
            column: units(&bytes[..from]),
            length: units(&bytes[from..to]),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::every_way;
    use super::*;

    fn text(text: &str) -> SearchText {
        SearchText::new(text, false).unwrap()
    }

    /// Row and column of each match, going one way until it comes round.
    fn all(body: &Body, text: &SearchText, back: bool) -> Vec<(u64, usize)> {
        let mut found = Vec::new();
        let mut start = if back {
            Start::Before(u64::MAX)
        } else {
            Start::Top
        };
        let mut first = None;
        while let Some(one) = body.find(text, start).unwrap() {
            if first == Some(one.offset) {
                break;
            }
            first = first.or(Some(one.offset));
            found.push((one.row, one.column));
            start = if back {
                Start::Before(one.offset)
            } else {
                Start::After(one.offset)
            };
        }
        found
    }

    #[test]
    fn goes_round_both_ways() {
        for body in every_way("uno\nñ Uno 𝄞uno\n\ndos".as_bytes()) {
            let mut places = vec![(0, 0), (1, 2), (1, 8)];
            assert_eq!(all(&body, &text("uno"), false), places);
            places.reverse();
            assert_eq!(all(&body, &text("uno"), true), places);
            let exact = SearchText::new("Uno", true).unwrap();
            assert_eq!(all(&body, &exact, false), [(1, 2)]);
            // The only one there is, from itself.
            let only = body.find(&exact, Start::Top).unwrap().unwrap();
            assert_eq!(
                body.find(&exact, Start::After(only.offset)).unwrap(),
                Some(only)
            );
            assert_eq!(
                body.find(&exact, Start::Before(only.offset)).unwrap(),
                Some(only)
            );
            assert_eq!(body.find(&text("tres"), Start::Top).unwrap(), None);
        }
    }

    #[test]
    fn what_is_looked_for_is_text_and_not_a_pattern() {
        for body in every_way(b"a.c abc A.C [x]") {
            assert_eq!(all(&body, &text("a.c"), false), [(0, 0), (0, 8)]);
            assert_eq!(all(&body, &text("[x]"), false), [(0, 12)]);
        }
        for body in every_way("STRASSE ÑU \u{212a}".as_bytes()) {
            assert_eq!(all(&body, &text("ñu"), false), [(0, 8)]);
            // The Kelvin sign is a K, and takes three times as much.
            assert_eq!(all(&body, &text("k"), false), [(0, 11)]);
        }
    }

    #[test]
    fn a_match_between_two_blocks_is_found_once() {
        for before in [BLOCK - 3, BLOCK - 1, BLOCK, BLOCK + 1, 2 * BLOCK - 2] {
            let mut content = vec![b'.'; before];
            content.extend_from_slice(b"needle");
            content.extend(vec![b'.'; BLOCK]);
            let mut writer = super::super::Writer::new();
            writer.write(&content).unwrap();
            let body = writer.finish();
            for back in [false, true] {
                let start = if back {
                    Start::Before(u64::MAX)
                } else {
                    Start::Top
                };
                let found = body.find(&text("NEEDLE"), start).unwrap().unwrap();
                assert_eq!(found.offset, before as u64);
                assert_eq!(all(&body, &text("needle"), back).len(), 1);
            }
        }
    }

    #[test]
    fn a_match_that_goes_on_in_the_next_row_takes_the_rest_of_its_own() {
        let content = format!("{}needle", ".".repeat(super::super::rows::ROW - 2));
        let body = every_way(content.as_bytes()).remove(0);
        let found = body.find(&text("needle"), Start::Top).unwrap().unwrap();
        assert_eq!((found.row, found.length), (0, 2));
    }

    #[test]
    fn too_much_or_nothing_is_not_looked_for() {
        assert_eq!(
            SearchText::new("", false).unwrap_err(),
            SearchProblem::Empty
        );
        assert!(SearchText::new(&"ñ".repeat(MAX_SEARCH), false).is_ok());
        assert_eq!(
            SearchText::new(&"a".repeat(MAX_SEARCH + 1), false).unwrap_err(),
            SearchProblem::TooLong
        );
    }
}
