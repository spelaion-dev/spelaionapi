//! Texts made of pieces put together at random, for what has to hold whatever somebody writes.
//! They are the same ones each time, so one that fails fails again.

/// `how_many` texts, each one of up to `longest` of `pieces`.
pub(crate) fn random_texts(
    pieces: &[&str],
    longest: usize,
    how_many: usize,
) -> impl Iterator<Item = String> {
    // Marsaglia's xorshift: it is for tests, and needs no dependency.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = move |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state >> 33).unwrap() % limit
    };
    (0..how_many).map(move |_| {
        let len = below(longest) + 1;
        (0..len).map(|_| pieces[below(pieces.len())]).collect()
    })
}
