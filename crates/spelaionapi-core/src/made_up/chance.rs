//! What is left to chance.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher as _;

const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// Its keys are the system's, at random, and are never the same twice: neither is what it gives,
/// which cannot be told from what came before.
pub(super) struct Chance {
    keys: RandomState,
    given: u64,
}

impl Chance {
    pub fn new() -> Self {
        Self {
            keys: RandomState::new(),
            given: 0,
        }
    }

    fn next(&mut self) -> u64 {
        self.given += 1;
        self.keys.hash_one(self.given)
    }

    /// From 0 to `limit`, which is not one of them. With no `limit`, it is 0.
    pub fn below(&mut self, limit: u64) -> u64 {
        // The high half of the product: each one comes out as often as the others.
        let product = u128::from(self.next()) * u128::from(limit);
        u64::try_from(product >> 64).unwrap_or_default()
    }

    /// Both are among them.
    pub fn between(&mut self, least: i64, most: i64) -> i64 {
        let more = most.abs_diff(least);
        let by = match more.checked_add(1) {
            Some(many) => self.below(many),
            None => self.next(),
        };
        least.saturating_add_unsigned(by)
    }

    pub fn is_heads(&mut self) -> bool {
        self.below(2) == 0
    }

    /// One of `all`; nothing when there is none.
    pub fn of(&mut self, all: &[&'static str]) -> &'static str {
        let at = self.below(all.len() as u64);
        let at = usize::try_from(at).unwrap_or_default();
        all.get(at).copied().unwrap_or_default()
    }

    pub fn from(&mut self, letters: &[u8], len: u64) -> String {
        let one = |_| {
            let at = usize::try_from(self.below(letters.len() as u64)).unwrap_or_default();
            letters.get(at).copied().map_or('0', char::from)
        };
        (0..len).map(one).collect()
    }

    pub fn letters_and_digits(&mut self, len: u64) -> String {
        self.from(ALPHABET, len)
    }

    pub fn digits(&mut self, len: u64) -> String {
        self.from(b"0123456789", len)
    }

    pub fn hexadecimal(&mut self, len: u64) -> String {
        self.from(b"0123456789abcdef", len)
    }

    /// Of the fourth version: all of it but what says so is at random.
    pub fn uuid(&mut self) -> String {
        let (high, low) = (self.next(), self.next());
        let high = (high & !0xf000) | 0x4000;
        let low = (low & !(0b11 << 62)) | (0b10 << 62);
        format!(
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            high >> 32,
            (high >> 16) & 0xffff,
            high & 0xffff,
            low >> 48,
            low & 0xffff_ffff_ffff
        )
    }
}
