//! How much a document is looked at. A short one can say the same thing in as many places as it
//! likes, so what is looked at is counted here before it is, whatever comes of it: all of it goes
//! through an `At`. When there is no more, each place has nothing in it, so that what was being
//! read ends; and nothing of what was read is used (`openapi::read`).

use std::cell::Cell;

/// How many times all of it can be looked at. Large ones that somebody writes take up to a third.
/// With all of it, one is refused in some 20 seconds, more or less with each computer.
const MOST: usize = 300_000_000;
/// The letters of a text that cost as much as looking at one thing.
const LETTERS: usize = 16;
/// The same in one that is cleaned, when there is nothing more in it.
const PLAIN: usize = 8;
/// How many times what is kept for as long as the document is read costs, for each letter.
const KEPT: usize = 16;
/// How many times what can be next to a secret costs in a text that is cleaned: a name, an address
/// or a tag. It is read once for each shape that a secret can have.
const MARK: usize = 18;
/// The same for what lays out a text.
const LAYOUT: usize = 3;
/// How many times each letter costs in one where a secret of a known issuer starts, in a word of
/// its own or in another one.
const SHAPE: usize = 8;
const IN_A_WORD: usize = 2;
/// How those start, and what takes as much: what is no tag of an XML.
const SHAPES: [&str; 17] = [
    "eyJ",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "sk-",
    "k_live_",
    "k_test_",
    "xox",
    "AKIA",
    "ASIA",
    "AIza",
    "-----BEGIN",
    "<!",
];
/// How many times each start of the long ones costs, also when the rest of it is not there.
const START: usize = 30;
const STARTS: [&str; 4] = ["gith", "glpa", "k_l", "k_t"];

pub(super) struct Looks(Cell<usize>);

impl Default for Looks {
    fn default() -> Self {
        Self(Cell::new(MOST))
    }
}

impl Looks {
    /// Counts `times` more. When it says no, there is no more.
    pub fn look(&self, times: usize) -> bool {
        self.0.set(self.0.get().saturating_sub(times));
        !self.is_over()
    }

    /// The same for one thing with a text of `len` letters.
    pub fn read(&self, len: usize) -> bool {
        self.look(1 + len / LETTERS)
    }

    /// The same for a text of `len` letters that is kept.
    pub fn keep(&self, len: usize) -> bool {
        self.look(1 + len.saturating_mul(KEPT))
    }

    /// The same for `text`, whose secrets are looked for. One that is only letters costs little,
    /// however long it is: the bytes of a file are written so.
    pub fn clean(&self, text: &str) -> bool {
        let mut before = b' ';
        let cost = |letter: u8| match (std::mem::replace(&mut before, letter), letter) {
            (_, b'=' | b':' | b'<' | b'>' | b'@' | b'`' | b'*')
            | (b'-', b'-')
            | (b'"', b'"')
            | (b'\'', b'\'') => MARK,
            (_, b'"' | b'\'' | b'{' | b'}' | b'[' | b']' | b'|' | b'\\' | b'\n') => LAYOUT,
            _ => 0,
        };
        let marks: usize = text.bytes().map(cost).sum();
        let shape = |shape: &&str| {
            let mut all = text.match_indices(*shape).peekable();
            all.peek()?;
            let is_in_a_word = |c: char| c.is_alphanumeric() || c == '_';
            let is_alone = all.any(|(at, _)| !text[..at].ends_with(is_in_a_word));
            Some(if is_alone { SHAPE } else { IN_A_WORD })
        };
        let shapes = SHAPES.iter().filter_map(shape).max();
        let shapes = text.len() * shapes.unwrap_or_default();
        let starts = STARTS.iter().map(|start| text.matches(*start).count());
        let starts = starts.sum::<usize>() * START;
        self.look(1 + text.len() / PLAIN + marks + shapes + starts)
    }

    pub fn is_over(&self) -> bool {
        self.0.get() == 0
    }

    /// No more than `most` times.
    #[cfg(test)]
    pub fn of(most: usize) -> Self {
        Self(Cell::new(most))
    }

    /// How many times it was looked at.
    #[cfg(test)]
    pub fn taken(&self) -> usize {
        MOST - self.0.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a text costs is what it takes to look for its secrets, and not how long it is.
    #[test]
    fn a_text_counts_by_what_is_in_it() {
        const LONG: usize = 100_000;
        let cost = |one: &str| {
            let looks = Looks::default();
            assert!(looks.clean(&one.repeat(LONG / one.len())));
            looks.taken()
        };
        for one in [
            "a",
            "iVBORw0KGgoAAAANSUhEUg",
            "Some words, and a date-time. ",
        ] {
            assert!(cost(one) <= LONG / 8 + 1, "{one}: {}", cost(one));
        }
        // One of what can start a secret, in what people write.
        let words = "and what else there is to say of it ".repeat(5);
        for start in ["a task_list ", "github.com "] {
            let one = format!("{start}{words}");
            assert!(cost(&one) <= LONG / 2, "{start}: {}", cost(&one));
        }
        for (one, least) in [
            ("a=", 9),
            ("a: ", 6),
            ("<a>", 12),
            ("a@", 9),
            ("`a", 9),
            ("*a", 9),
            ("-", 17),
            ("\"\"", 17),
            ("''", 17),
            ("\"a", 1),
            ("{", 3),
            ("a|", 1),
            ("a\n", 1),
            ("eyJ", 8),
            ("sk-a", 8),
            ("aeyJ", 2),
            ("<!", 8),
            // The start is enough.
            ("gith ", 6),
            ("glpa/", 6),
            ("sk_l ", 6),
            ("rk_t.", 6),
        ] {
            assert!(cost(one) >= LONG * least - LONG, "{one}: {}", cost(one));
        }
        let looks = Looks::of(LONG);
        assert!(!looks.clean(&"a=".repeat(LONG)));
        assert!(looks.is_over());
    }
}
