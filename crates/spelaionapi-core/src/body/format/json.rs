//! JSON laid out as it is read. It is checked on the way, so what is not JSON is never shown as
//! if it were. Several values one after another are each laid out.

use super::{Layout, NotFormatted, Out, WrongJson};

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
    /// After a variable where no value goes: it can be a name, a comma, some members or nothing,
    /// so anything that JSON has can follow it.
    Anything,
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
    /// Whether `word` has a variable in it: what it is once it is replaced is not known.
    word_varies: bool,
    /// Whether a variable ended just before: what touches it stays beside it.
    after_variable: bool,
    started: bool,
    /// How many bytes were read, up to the word, the text or the byte that is being read.
    read: usize,
}

impl Json {
    pub fn new() -> Self {
        Self {
            open: Vec::new(),
            next: Next::Any,
            inside: Inside::Nothing,
            word: Vec::new(),
            word_varies: false,
            after_variable: false,
            started: false,
            read: 0,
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
            Next::Value if self.in_object() => Ok(()),
            Next::Value | Next::ValueOrEnd | Next::Name | Next::NameOrEnd => {
                to.line(self.open.len())
            }
            Next::Anything if self.after_variable => Ok(()),
            Next::Anything => to.line(self.open.len()),
            Next::Colon | Next::CommaOrEnd => Err(NotFormatted::Malformed),
        }
    }

    fn in_object(&self) -> bool {
        self.open.last() == Some(&b'}')
    }

    /// How far it was read, and what is wrong there. `byte` is the one that could not be, or
    /// `None` when the body ended.
    pub fn wrong(&self, byte: Option<u8>) -> (usize, WrongJson) {
        let what = match (self.inside, self.next, byte) {
            (Inside::Text { .. }, _, Some(_)) => WrongJson::Text,
            (Inside::Word, _, _) => WrongJson::Word,
            (_, _, None) => WrongJson::NotEnded,
            (Inside::Nothing, _, Some(b'/' | b'#')) => WrongJson::Comment,
            (Inside::Nothing, Next::Name, Some(b'}')) => WrongJson::LastComma,
            (Inside::Nothing, Next::Value, Some(b']')) if !self.in_object() => WrongJson::LastComma,
            (Inside::Nothing, Next::Any | Next::Value | Next::ValueOrEnd, _) => WrongJson::Value,
            (Inside::Nothing, Next::Name | Next::NameOrEnd, _) => WrongJson::Name,
            (Inside::Nothing, Next::Colon, _) => WrongJson::Colon,
            (Inside::Nothing, Next::CommaOrEnd | Next::Anything, _) => WrongJson::CommaOrEnd,
        };
        (self.read, what)
    }

    fn takes_value(&self) -> bool {
        match self.next {
            Next::Any | Next::Value | Next::ValueOrEnd => true,
            Next::Anything => !self.in_object(),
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
                let is_name = match self.next {
                    Next::Name | Next::NameOrEnd => true,
                    Next::Anything => self.in_object(),
                    Next::Any | Next::Value | Next::ValueOrEnd | Next::Colon | Next::CommaOrEnd => {
                        false
                    }
                };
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
                    Next::CommaOrEnd | Next::Anything => to.line(self.open.len())?,
                    Next::Any | Next::Value | Next::Name | Next::Colon => {
                        return Err(NotFormatted::Malformed);
                    }
                }
                to.put(&[byte])?;
                self.next = self.after_value();
            }
            b',' if matches!(self.next, Next::CommaOrEnd | Next::Anything)
                && !self.open.is_empty() =>
            {
                to.put(b",")?;
                self.next = if self.in_object() {
                    Next::Name
                } else {
                    Next::Value
                };
            }
            b':' if self.next == Next::Colon
                || (self.next == Next::Anything && self.in_object()) =>
            {
                to.put(b": ")?;
                self.next = Next::Value;
            }
            b'-' | b'0'..=b'9' | b't' | b'f' | b'n' if self.takes_value() => {
                self.place(to)?;
                self.word.clear();
                self.word.push(byte);
                self.word_varies = false;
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
                (Escape::No, ..0x20) => {
                    self.read += at;
                    return Err(NotFormatted::Malformed);
                }
                (Escape::No, _) => Escape::No,
                (Escape::Started, b'u') => Escape::Digits(4),
                (Escape::Started, b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {
                    Escape::No
                }
                (Escape::Digits(left), digit) if digit.is_ascii_hexdigit() => match left {
                    0 | 1 => Escape::No,
                    left => Escape::Digits(left - 1),
                },
                (Escape::Started | Escape::Digits(_), _) => {
                    self.read += at;
                    return Err(NotFormatted::Malformed);
                }
            };
        }
        to.put(text)?;
        self.inside = Inside::Text { is_name, escape };
        Ok(text.len())
    }

    fn end_word(&mut self, to: &mut Out) -> Result<(), NotFormatted> {
        if !self.word_varies && !is_word(&self.word) {
            self.read -= self.word.len();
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
                    self.after_variable = false;
                    at += 1;
                    self.read += 1;
                }
                Inside::Text { is_name, escape } => {
                    let taken = self.text(&block[at..], is_name, escape, to)?;
                    at += taken;
                    self.read += taken;
                }
                Inside::Word => match block[at] {
                    byte @ (b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'+' | b'E') => {
                        if self.word.len() == LONGEST {
                            return Err(NotFormatted::Malformed);
                        }
                        self.word.push(byte);
                        at += 1;
                        self.read += 1;
                    }
                    // It is read again: it is not a part of the word.
                    _ => self.end_word(to)?,
                },
            }
        }
        Ok(())
    }

    fn variable(&mut self, whole: &[u8], to: &mut Out) -> Result<(), NotFormatted> {
        match self.inside {
            // Where it says nothing of how it is written: it has no quote and no `\`.
            Inside::Text { .. } => return self.read(whole, to),
            Inside::Word => {
                self.word.extend_from_slice(whole);
                self.word_varies = true;
            }
            // The value itself, or what one starts with.
            Inside::Nothing if self.next != Next::Anything && self.takes_value() => {
                self.place(to)?;
                self.word.clear();
                self.word.extend_from_slice(whole);
                self.word_varies = true;
                self.inside = Inside::Word;
            }
            Inside::Nothing => {
                match self.next {
                    // Beside what it follows.
                    Next::Colon | Next::CommaOrEnd => to.put(b" ")?,
                    Next::Any
                    | Next::Value
                    | Next::ValueOrEnd
                    | Next::Name
                    | Next::NameOrEnd
                    | Next::Anything => self.place(to)?,
                }
                to.put(whole)?;
                self.next = Next::Anything;
                self.after_variable = true;
            }
        }
        self.read += whole.len();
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
