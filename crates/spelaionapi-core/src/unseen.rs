//! What is not seen in a text that somebody else wrote. Kept apart so that a change here needs a
//! person (`.github/CODEOWNERS`): a review and the list of what agents asked for count on it.

use spelaion_files::is_hidden_char;

/// Whether `c` is not drawn, or changes how the rest is: the ones that the shared crate counts among
/// the hidden ones, line breaks and tabs with them, and others that are not drawn either.
pub(crate) fn is_unseen(c: char) -> bool {
    is_hidden_char(c)
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{2060}'..='\u{206f}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}
