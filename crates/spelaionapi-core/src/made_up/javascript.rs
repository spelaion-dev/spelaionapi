//! What is made up, as JavaScript that makes up another one each time that it runs. Only what a
//! line or two can do: the invented people and places are a list of each, and stay in the app.

use super::{LONGEST, digits, read, whole_number};
use crate::made_up::moment::moved_by;

/// The largest whole number that JavaScript never rounds.
const LARGEST: u64 = (1 << 53) - 1;

/// A number for `$randomInt`, as text.
pub(crate) const RANDOM_INT: &str = r"
// A whole number between the two, which can be either.
function randomInt(least, most) {
  return String(least + Math.floor(Math.random() * (most - least + 1)));
}
";

pub(crate) const RANDOM_STRING: &str = r#"
// So many letters and digits.
function randomString(length) {
  const all = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
  let text = "";
  while (text.length < length) {
    text += all[Math.floor(Math.random() * all.length)];
  }
  return text;
}
"#;

/// A text that is what `written`, with its `$`, is worth, where `now` is when it is sent, in
/// milliseconds. `None`: it is not known how to make it up there.
pub(crate) fn in_javascript(written: &str, now: &str) -> Option<String> {
    let (name, _, options) = read(written)?;
    let moment = || match options {
        None => Some(now.to_owned()),
        Some(options) => {
            let by = moved_by(options)?;
            let sign = if by < 0 { '-' } else { '+' };
            Some(format!("{now} {sign} {}", by.unsigned_abs()))
        }
    };
    let iso = || Some(format!("new Date({}).toISOString()", moment()?));
    match name {
        "$timestamp" => Some(format!("String(Math.floor(({}) / 1000))", moment()?)),
        "$isoTimestamp" => iso(),
        "$date" => Some(format!("{}.slice(0, 10)", iso()?)),
        "$randomInt" => {
            let (least, most) = match options {
                Some(options) => {
                    let (least, most) = options.split_once(':')?;
                    (whole_number(least)?, whole_number(most)?)
                }
                None => (0, 1000),
            };
            let is_exact = |number: u64| number <= LARGEST;
            let is_right = least <= most
                && is_exact(least.unsigned_abs())
                && is_exact(most.unsigned_abs())
                && most.abs_diff(least) < LARGEST;
            is_right.then(|| format!("randomInt({least}, {most})"))
        }
        "$randomString" => {
            let len: u64 = digits(options?)?.parse().ok()?;
            let is_right = (1..=LONGEST).contains(&len);
            is_right.then(|| format!("randomString({len})"))
        }
        "$guid" if options.is_none() => Some("crypto.randomUUID()".to_owned()),
        _ => None,
    }
}

/// Whether `written` is the same in all of one send.
pub(crate) fn has_label(written: &str) -> bool {
    matches!(read(written), Some((_, Some(_), _)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_one_is_written_as_a_text_or_not_at_all() {
        for (written, expected) in [
            ("$guid", "crypto.randomUUID()"),
            ("$guid.order", "crypto.randomUUID()"),
            ("$timestamp", "String(Math.floor((now) / 1000))"),
            (
                "$timestamp:-90m",
                "String(Math.floor((now - 5400000) / 1000))",
            ),
            ("$isoTimestamp", "new Date(now).toISOString()"),
            (
                "$date.sent:+2d",
                "new Date(now + 172800000).toISOString().slice(0, 10)",
            ),
            ("$randomInt", "randomInt(0, 1000)"),
            ("$randomInt:-6:-1", "randomInt(-6, -1)"),
            ("$randomString:12", "randomString(12)"),
        ] {
            let made = in_javascript(written, "now");
            assert_eq!(made.as_deref(), Some(expected), "{written}");
        }
        for written in [
            "$randomFullName",
            "$randomEmail.a",
            "$nothing",
            "$guid:3",
            "$guid.",
            "$date:2d",
            "$randomInt:6:1",
            "$randomInt:0:9007199254740992",
            "$randomInt:-9007199254740991:9007199254740991",
            "$randomString",
            "$randomString:10001",
            "$randomString:1);x(",
        ] {
            assert_eq!(in_javascript(written, "now"), None, "{written}");
        }
    }
}
