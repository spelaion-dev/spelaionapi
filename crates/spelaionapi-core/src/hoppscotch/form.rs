//! A form of Hoppscotch's, which is a text there: a field in each line, `name: value`. One that
//! starts with `#` is off, and what would not be read well is between quotes, as in a JSON.

use crate::importing::Row;

pub(super) fn rows(text: &str) -> Vec<Row> {
    text.lines().filter_map(row).collect()
}

fn row(line: &str) -> Option<Row> {
    let line = line.trim();
    let (line, enabled) = match line.strip_prefix('#') {
        Some(line) => (line.trim_start(), false),
        None => (line, true),
    };
    let quoted_name = quoted(line).and_then(|(name, after)| {
        let after = after.trim_start().strip_prefix(':');
        after.map(|value| (name, value))
    });
    let (name, value) = quoted_name.unwrap_or_else(|| {
        let (name, value) = line.split_once(':').unwrap_or((line, ""));
        (name.trim().to_owned(), value)
    });
    let value = value.trim();
    let value = match quoted(value) {
        Some((value, "")) => value,
        Some(_) | None => value.to_owned(),
    };
    (!name.is_empty()).then_some(Row {
        name,
        value,
        enabled,
        description: String::new(),
    })
}

/// The string that `text` starts with, and what is after it.
fn quoted(text: &str) -> Option<(String, &str)> {
    if !text.starts_with('"') {
        return None;
    }
    let mut all = serde_json::Deserializer::from_str(text).into_iter::<String>();
    let says = all.next()?.ok()?;
    Some((says, &text[all.byte_offset()..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_line_is_a_field() {
        let text =
            "a: 1\n  b :two words \r\n# c: off\n\n\"d: #\": \"x\\ny\"\ne: \"f\" g\nh\n: i\n\"j: k";
        let found: Vec<_> = rows(text)
            .into_iter()
            .map(|row| (row.name, row.value, row.enabled))
            .collect();
        let expected = [
            ("a", "1", true),
            ("b", "two words", true),
            ("c", "off", false),
            ("d: #", "x\ny", true),
            ("e", "\"f\" g", true),
            ("h", "", true),
            ("\"j", "k", true),
        ];
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(name, value, enabled)| (name.to_owned(), value.to_owned(), enabled))
            .collect();
        assert_eq!(found, expected);
    }
}
