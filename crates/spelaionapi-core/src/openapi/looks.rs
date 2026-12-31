//! How much a document is looked at. A short one can say the same thing in as many places as it
//! likes, so what is looked at is counted here before it is, whatever comes of it: all of it goes
//! through an `At`. When there is no more, each place has nothing in it, so that what was being
//! read ends; and nothing of what was read is used (`openapi::read`).

use std::cell::Cell;

/// How many times all of it can be looked at. Large ones that somebody writes take a sixth, and
/// all of it is some seconds.
const MOST: usize = 400_000_000;
/// The letters of a text that cost as much as looking at one thing.
const LETTERS: usize = 16;
/// How many times what is kept for as long as the document is read costs, for each letter.
const KEPT: usize = 16;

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
