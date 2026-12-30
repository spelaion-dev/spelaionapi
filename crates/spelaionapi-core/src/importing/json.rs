//! A JSON as people write it, in the programs that let them: with comments, and with a comma
//! after the last thing that a list has. It is sent without them.

/// `text` without its comments.
pub(crate) fn without_comments(text: &str) -> String {
    let mut now = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(len) = string_at(rest) {
            now.push_str(&rest[..len]);
            rest = &rest[len..];
        } else if rest.starts_with("//") {
            rest = rest.find('\n').map_or("", |end| &rest[end..]);
        } else if let Some(inside) = rest.strip_prefix("/*") {
            rest = inside.split_once("*/").map_or("", |(_, after)| after);
        } else {
            let len = until_next(rest, ['"', '/']);
            now.push_str(&rest[..len]);
            rest = &rest[len..];
        }
    }
    now
}

/// `text`, which has no comments, without the commas that nothing comes after.
pub(crate) fn without_last_commas(text: &str) -> String {
    let mut now = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(len) = string_at(rest) {
            now.push_str(&rest[..len]);
            rest = &rest[len..];
            continue;
        }
        if let Some(after) = rest.strip_prefix(',') {
            let next = after.trim_start();
            let spaces = &after[..after.len() - next.len()];
            if !next.starts_with([']', '}']) {
                now.push(',');
            }
            now.push_str(spaces);
            rest = next;
            continue;
        }
        let len = until_next(rest, ['"', ',']);
        now.push_str(&rest[..len]);
        rest = &rest[len..];
    }
    now
}

/// How long the string that `text` starts with is, with its quotes: to the end when nothing
/// closes it.
fn string_at(text: &str) -> Option<usize> {
    let inside = text.strip_prefix('"')?;
    let mut is_escaped = false;
    let end = inside.bytes().position(|byte| {
        let is_end = byte == b'"' && !is_escaped;
        is_escaped = byte == b'\\' && !is_escaped;
        is_end
    });
    Some(end.map_or(text.len(), |end| end + 2))
}

/// How much of `text` there is until one of `letters`, after the first one that it has.
fn until_next(text: &str, letters: [char; 2]) -> usize {
    let first = text.chars().next().map_or(0, char::len_utf8);
    text[first..]
        .find(letters)
        .map_or(text.len(), |len| first + len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_json_is_sent_without_its_comments() {
        for (written, sent) in [
            ("{\"a\": 1} // x", "{\"a\": 1} "),
            (
                "{ // x\n\"a\": \"http://b\" /* y */ }",
                "{ \n\"a\": \"http://b\"  }",
            ),
            (
                "{\"a\\\"//\": \"\\\\\" /* no end",
                "{\"a\\\"//\": \"\\\\\" ",
            ),
            ("{\"a\": {{b}}}", "{\"a\": {{b}}}"),
            ("\"\\", "\"\\"),
            ("/", "/"),
            ("é/é // é", "é/é "),
        ] {
            assert_eq!(without_comments(written), sent);
        }
    }

    #[test]
    fn a_comma_that_nothing_comes_after_is_not_sent() {
        for (written, sent) in [
            ("[1, 2, ]", "[1, 2 ]"),
            ("{\"a\": [1,\n],\n}", "{\"a\": [1\n]\n}"),
            ("{\"a,]\": \",}\"}", "{\"a,]\": \",}\"}"),
            ("[1,,]", "[1,]"),
            (",", ","),
            ("\"\\\",]", "\"\\\",]"),
        ] {
            assert_eq!(without_last_commas(written), sent);
        }
    }
}
