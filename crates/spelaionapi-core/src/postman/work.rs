//! How much a file can ask for. A small one can ask for more than there is room for: thousands of
//! variables in thousands of environments, or a few that name each other.

/// How much text is read, or written, before it is too much.
const MOST: usize = 1 << 30;

/// What a letter that is written again counts, next to one that is read: all that is written has
/// to fit in the memory, and is read once more.
pub(crate) const AGAIN: usize = 16;

/// What a variable counts in each environment that has it, besides its letters.
pub(crate) const A_ROW: usize = 2048;

/// What is done so far.
#[derive(Default)]
pub(crate) struct Work(usize);

impl Work {
    /// Counts what is done for `len` letters. `true` when it is already too much.
    pub fn adds(&mut self, len: usize) -> bool {
        self.0 = self.0.saturating_add(len).saturating_add(1);
        self.is_too_much()
    }

    /// Counts a variable that is written, with `len` letters.
    pub fn writes(&mut self, len: usize) -> bool {
        self.adds(len.saturating_mul(AGAIN).saturating_add(A_ROW))
    }

    /// Counts what was written and is not there any more: it was only read.
    pub fn did(&mut self, other: &Self) -> bool {
        let is_too_much = other.is_too_much();
        self.adds(if is_too_much { MOST } else { other.0 / AGAIN })
    }

    pub fn is_too_much(&self) -> bool {
        self.0 > MOST
    }
}
