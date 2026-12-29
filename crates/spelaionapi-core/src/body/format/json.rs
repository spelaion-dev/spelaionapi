//! JSON laid out as it is read. It is checked on the way, so what is not JSON is never shown as
//! if it were. Several values one after another are each laid out.

use super::{Layout, NotFormatted, Out};

/// The longest number. No value of JSON that is not a text is longer.
const LONGEST: usize = 4096;

/// What can come next, spaces apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    /// The first value, or another one after it.
    Any,
    Value,
    /// After a `[`: a value, or its end.
    ValueOrEnd,
    Name,
    /// After a `{`.
    NameOrEnd,
    Colon,
    /// After a value inside something.
    CommaOrEnd,
}

/// Where in a text, or in a number or a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Inside {
    Nothing,
    Text { is_name: bool, escape: Escape },
    Word,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Escape {
    No,
    /// After a `\`.
    Started,
    /// After `\u`: how many digits are left.
    Digits(u8),
}

pub(super) struct Json {
    /// What each open thing ends with.
    open: Vec<u8>,
    next: Next,
    inside: Inside,
    word: Vec<u8>,
    started: bool,
}

impl Json {
    pub fn new() -> Self {
        Self {
            open: Vec::new(),
            next: Next::Any,
            inside: Inside::Nothing,
            word: Vec::new(),
            started: false,
        }
    }

    /// Writes what goes before a value, or before a name.
    fn place(&mut self, to: &mut Out) -> Result<(), NotFormatted> {
        match self.next {
            Next::Any if self.started => to.line(0),
            Next::Any => {
                self.started = true;
                Ok(())
            }
            // After its name.
            Next::Value if self.open.last() == Some(&b'}') => Ok(()),
            Next::Value | Next::ValueOrEnd | Next::Name | Next::NameOrEnd => {
                to.line(self.open.len())
            }
            Next::Colon | Next::CommaOrEnd => Err(NotFormatted::Malformed),
        }
    }

    fn takes_value(&self) -> bool {
        match self.next {
            Next::Any | Next::Value | Next::ValueOrEnd => true,
            Next::Name | Next::NameOrEnd | Next::Colon | Next::CommaOrEnd => false,
        }
    }

    fn after_value(&self) -> Next {
        if self.open.is_empty() {
            Next::Any
        } else {
            Next::CommaOrEnd
        }
    }

    /// A byte that is in no text, number or word.
    fn between(&mut self, byte: u8, to: &mut Out) -> Result<(), NotFormatted> {
        match byte {
            b' ' | b'\t' | b'\n' | b'\r' => {}
            b'"' => {
                let is_name = matches!(self.next, Next::Name | Next::NameOrEnd);
                self.place(to)?;
                to.put(b"\"")?;
                let escape = Escape::No;
                self.inside = Inside::Text { is_name, escape };
            }
            b'{' | b'[' if self.takes_value() => {
                self.place(to)?;
                to.put(&[byte])?;
                let (end, next) = if byte == b'{' {
                    (b'}', Next::NameOrEnd)
                } else {
                    (b']', Next::ValueOrEnd)
                };
                self.open.push(end);
                self.next = next;
            }
            b'}' | b']' if self.open.last() == Some(&byte) => {
                self.open.pop();
                match self.next {
                    // With nothing in it, it is in one line.
                    Next::NameOrEnd | Next::ValueOrEnd => {}
                    Next::CommaOrEnd => to.line(self.open.len())?,
                    Next::Any | Next::Value | Next::Name | Next::Colon => {
                        return Err(NotFormatted::Malformed);
                    }
                }
                to.put(&[byte])?;
                self.next = self.after_value();
            }
            b',' if self.next == Next::CommaOrEnd => {
                to.put(b",")?;
                self.next = if self.open.last() == Some(&b'}') {
                    Next::Name
                } else {
                    Next::Value
                };
            }
            b':' if self.next == Next::Colon => {
                to.put(b": ")?;
                self.next = Next::Value;
            }
            b'-' | b'0'..=b'9' | b't' | b'f' | b'n' if self.takes_value() => {
                self.place(to)?;
                self.word.clear();
                self.word.push(byte);
                self.inside = Inside::Word;
            }
            _ => return Err(NotFormatted::Malformed),
        }
        Ok(())
    }

    /// Reads `text` to its end, and says how much of it was its.
    fn text(
        &mut self,
        text: &[u8],
        is_name: bool,
        mut escape: Escape,
        to: &mut Out,
    ) -> Result<usize, NotFormatted> {
        for (at, &byte) in text.iter().enumerate() {
            escape = match (escape, byte) {
                (Escape::No, b'"') => {
                    to.put(&text[..=at])?;
                    self.inside = Inside::Nothing;
                    self.next = if is_name {
                        Next::Colon
                    } else {
                        self.after_value()
                    };
                    return Ok(at + 1);
                }
                (Escape::No, b'\\') => Escape::Started,
                // A line end, or any other of those that have to be escaped.
                (Escape::No, ..0x20) => return Err(NotFormatted::Malformed),
                (Escape::No, _) => Escape::No,
                (Escape::Started, b'u') => Escape::Digits(4),
                (Escape::Started, b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {
                    Escape::No
                }
                (Escape::Digits(left), digit) if digit.is_ascii_hexdigit() => match left {
                    0 | 1 => Escape::No,
                    left => Escape::Digits(left - 1),
                },
                (Escape::Started | Escape::Digits(_), _) => return Err(NotFormatted::Malformed),
            };
        }
        to.put(text)?;
        self.inside = Inside::Text { is_name, escape };
        Ok(text.len())
    }

    fn end_word(&mut self, to: &mut Out) -> Result<(), NotFormatted> {
        if !is_word(&self.word) {
            return Err(NotFormatted::Malformed);
        }
        to.put(&self.word)?;
        self.inside = Inside::Nothing;
        self.next = self.after_value();
        Ok(())
    }
}

/// `true`, `false`, `null` or a number.
pub(crate) fn is_word(word: &[u8]) -> bool {
    if matches!(word, b"true" | b"false" | b"null") {
        return true;
    }
    let digits = |text: &[u8]| text.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let rest = word.strip_prefix(b"-").unwrap_or(word);
    let whole = digits(rest);
    if whole == 0 || (whole > 1 && rest[0] == b'0') {
        return false;
    }
    let mut rest = &rest[whole..];
    if let Some(after) = rest.strip_prefix(b".") {
        let part = digits(after);
        if part == 0 {
            return false;
        }
        rest = &after[part..];
    }
    if let [b'e' | b'E', after @ ..] = rest {
        let after = match after {
            [b'+' | b'-', after @ ..] => after,
            after => after,
        };
        let exponent = digits(after);
        return exponent > 0 && exponent == after.len();
    }
    rest.is_empty()
}

impl Layout for Json {
    fn read(&mut self, block: &[u8], to: &mut Out) -> Result<(), NotFormatted> {
        let mut at = 0;
        while at < block.len() {
            match self.inside {
                Inside::Nothing => {
                    self.between(block[at], to)?;
                    at += 1;
                }
                Inside::Text { is_name, escape } => {
                    at += self.text(&block[at..], is_name, escape, to)?;
                }
                Inside::Word => match block[at] {
                    byte @ (b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'+' | b'E') => {
                        if self.word.len() == LONGEST {
                            return Err(NotFormatted::Malformed);
                        }
                        self.word.push(byte);
                        at += 1;
                    }
                    // It is read again: it is not a part of the word.
                    _ => self.end_word(to)?,
                },
            }
        }
        Ok(())
    }

    fn end(&mut self, to: &mut Out) -> Result<(), NotFormatted> {
        if self.inside == Inside::Word {
            self.end_word(to)?;
        }
        let whole = self.inside == Inside::Nothing && self.open.is_empty() && self.started;
        if whole {
            Ok(())
        } else {
            Err(NotFormatted::Malformed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{by_bytes, laid_out};
    use super::super::{Format, NotFormatted};
    use super::Json;

    fn made(content: &str) -> Result<String, NotFormatted> {
        let made = laid_out(Format::Json, content);
        assert_eq!(by_bytes(Json::new(), content), made, "{content}");
        made
    }

    #[test]
    fn each_thing_has_its_line_and_nothing_else_changes() {
        let content = r#"{"b":1.50,"a":[1e3,-0,[],{}, "x\"},\u00e1é"],"b":{"n":null,"t":true}}"#;
        let expected = r#"{
  "b": 1.50,
  "a": [
    1e3,
    -0,
    [],
    {},
    "x\"},\u00e1é"
  ],
  "b": {
    "n": null,
    "t": true
  }
}"#;
        assert_eq!(made(content).unwrap(), expected);
        assert_eq!(made(expected).unwrap(), expected, "again");
        assert_eq!(
            laid_out(Format::Json, "\u{feff} [ 1 , { \"a\" : [ ] } ] \r\n").unwrap(),
            "[\n  1,\n  {\n    \"a\": []\n  }\n]"
        );
    }

    #[test]
    fn a_number_keeps_every_digit() {
        for number in ["12345678901234567890.10", "1E400", "-1.0e-07", "0"] {
            assert_eq!(made(number).unwrap(), number);
        }
    }

    #[test]
    fn values_one_after_another_are_each_laid_out() {
        assert_eq!(
            made("{\"a\":1}\n{\"a\":2} 3").unwrap(),
            "{\n  \"a\": 1\n}\n{\n  \"a\": 2\n}\n3"
        );
    }

    #[test]
    fn what_is_not_json_is_not_laid_out() {
        for content in [
            "",
            " ",
            "{",
            "[1",
            "[1,]",
            "{\"a\":1,}",
            "{\"a\"}",
            "{\"a\" 1}",
            "{1:2}",
            "{a:1}",
            "[1 2]",
            "[,1]",
            "[1]]",
            "[1}",
            "'a'",
            "\"a",
            "\"a\nb\"",
            "\"\\x\"",
            "\"\\u12g4\"",
            "01",
            "1.",
            ".5",
            "+1",
            "1e",
            "--1",
            "tru",
            "truex",
            "NaN",
            "undefined",
            "// a\n1",
            "<html>",
        ] {
            assert_eq!(made(content), Err(NotFormatted::Malformed), "{content:?}");
        }
        let endless = "1".repeat(super::LONGEST + 1);
        assert_eq!(made(&endless), Err(NotFormatted::Malformed));
    }
}
