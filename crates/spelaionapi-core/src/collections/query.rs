//! A parameter of a query: what its file has, what it says to a person, and how it goes in an
//! address (ADR-002 and ADR-019). Nothing that a row has is another parameter, nor another
//! request. Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

use super::model::{Parameter, Row};
use super::path::encoded_in_path;
use super::template::{Piece, around_variables, pieces};

impl Parameter {
    /// One that is a text: what means something else in an address is encoded when it goes.
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: Some(value.into()),
            encoded: false,
            enabled: true,
            description: None,
        }
    }

    /// The one that an address has written so: `scope=a%2Cb`. It has the mark only when it would go
    /// in another way without it (`address.ts` does the same).
    pub fn typed(written: &str) -> Self {
        let halves = |written: &str| match written.split_once('=') {
            Some((name, value)) => (name.to_owned(), Some(value.to_owned())),
            None => (written.to_owned(), None),
        };
        let (name, value) = halves(written);
        let text = Self {
            value: value.as_deref().map(decoded),
            ..Self::new(decoded(&name), "")
        };
        let goes = as_it_goes(written);
        if as_it_goes(&text.written()) == goes {
            return text;
        }
        let (name, value) = halves(&goes);
        Self {
            name,
            value,
            encoded: true,
            ..text
        }
    }

    /// As an address has it: `scope=a%2Cb`, or `scope` with no value.
    pub fn written(&self) -> String {
        let half = |text: &str, is_name| match self.encoded {
            true => text.to_owned(),
            false => encoded_in_query(text, is_name),
        };
        let name = half(&self.name, true);
        match &self.value {
            None => name,
            Some(value) => format!("{name}={}", half(value, false)),
        }
    }

    /// What it is called, whatever way it is written in: `api%5Fkey` is `api_key`. Whoever looks for
    /// a parameter by its name looks for this one.
    pub fn called(&self) -> String {
        self.said(&self.name)
    }

    /// What it is worth, the same way.
    pub fn worth(&self) -> Option<String> {
        self.value.as_deref().map(|value| self.said(value))
    }

    fn said(&self, half: &str) -> String {
        match self.encoded {
            true => decoded(half),
            false => half.to_owned(),
        }
    }

    /// What it says, with nothing encoded: what whoever looks for a secret by its name reads.
    pub(crate) fn as_text(&self) -> Row {
        Row {
            name: self.called(),
            value: self.worth(),
            enabled: self.enabled,
            description: self.description.clone(),
        }
    }

    /// With another name or value that is a text, written as the rest of it is.
    pub(crate) fn saying(&mut self, name: String, value: Option<String>) {
        let written = |text: String| match self.encoded {
            true => around_variables(&text, encoded_in_path),
            false => text,
        };
        if name != self.called() {
            self.name = written(name);
        }
        if value != self.worth() {
            self.value = value.map(written);
        }
    }

    /// Whether it has the mark for nothing: its value is a variable alone, and what that is worth is
    /// encoded with it or without it.
    pub(crate) fn has_the_mark_for_nothing(&self) -> bool {
        let is_one = |piece: &Piece<'_>| matches!(piece, Piece::Variable(_) | Piece::MadeUp(_));
        let pieces = pieces(self.value.as_deref().unwrap_or_default());
        let is_alone = !pieces.is_empty() && pieces.iter().all(is_one);
        let text = Self {
            encoded: false,
            ..self.clone()
        };
        self.encoded && is_alone && text.written() == self.written()
    }
}

/// What a row says is a text.
impl From<Row> for Parameter {
    fn from(row: Row) -> Self {
        let Row {
            name,
            value,
            enabled,
            description,
        } = row;
        Self {
            name,
            value,
            encoded: false,
            enabled,
            description,
        }
    }
}

/// Whether the name or the value of a row with the mark goes as it is written, and is of that
/// parameter alone.
pub(super) fn goes_as_it_is(half: &str, is_name: bool) -> bool {
    !half.contains('&') && !(is_name && half.contains('=')) && as_it_goes(half) == half
}

/// `text` as a part of a query: only what would mean something else is encoded.
fn encoded_in_query(text: &str, is_name: bool) -> String {
    let means = |letter: char| {
        matches!(letter, '%' | '&' | '#' | '+' | '\u{feff}')
            || (is_name && letter == '=')
            || letter.is_whitespace()
            || letter.is_control()
    };
    around_variables(text, |text| {
        let mut whole = String::with_capacity(text.len());
        for letter in text.chars() {
            if means(letter) {
                push_encoded(&mut whole, letter);
            } else {
                whole.push(letter);
            }
        }
        whole
    })
}

/// `query`, a part of it or all, as whoever sends an address writes what is around its variables:
/// what cannot be in one is encoded, and a `%` that encodes nothing too.
fn as_it_goes(query: &str) -> String {
    around_variables(&as_it_reads(query), |text| {
        let mut whole = String::with_capacity(text.len());
        for letter in text.chars() {
            if letter.is_ascii_graphic() && !matches!(letter, '"' | '\'' | '<' | '>' | '#') {
                whole.push(letter);
            } else {
                push_encoded(&mut whole, letter);
            }
        }
        whole
    })
}

/// `query` with what would not arrive as it reads encoded, but in its variables: a `%` that encodes
/// nothing, which a server may refuse, and the characters that whoever reads an address takes out
/// of it.
pub(crate) fn as_it_reads(query: &str) -> String {
    let encodes = |after: &str| {
        let digits = after.as_bytes().get(..2);
        digits.is_some_and(|two| two.iter().all(u8::is_ascii_hexdigit))
    };
    around_variables(query, |text| {
        let mut whole = String::with_capacity(text.len());
        for (at, letter) in text.char_indices() {
            match letter {
                '%' if !encodes(&text[at + 1..]) => whole.push_str("%25"),
                '\t' | '\n' | '\r' => push_encoded(&mut whole, letter),
                letter => whole.push(letter),
            }
        }
        whole
    })
}

fn push_encoded(to: &mut String, letter: char) {
    for byte in letter.encode_utf8(&mut [0; 4]).bytes() {
        to.push_str(&format!("%{byte:02X}"));
    }
}

/// What a part of a query says, with its variables as they are. A `%` that encodes nothing is a
/// `%`, and what does not encode a text stays as it is written.
fn decoded(part: &str) -> String {
    around_variables(part, |text| {
        let mut whole = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(letter) = rest.chars().next() {
            let run = encoded_run(rest);
            if run.is_empty() {
                whole.push(if letter == '+' { ' ' } else { letter });
                rest = &rest[letter.len_utf8()..];
                continue;
            }
            let bytes = run.as_bytes().chunks(3);
            let bytes = bytes.filter_map(|one| {
                let digits = std::str::from_utf8(one.get(1..)?).ok()?;
                u8::from_str_radix(digits, 16).ok()
            });
            match String::from_utf8(bytes.collect()) {
                Ok(says) => whole.push_str(&says),
                Err(_) => whole.push_str(run),
            }
            rest = &rest[run.len()..];
        }
        whole
    })
}

/// The `%C3%A1` that `text` starts with, as many as there are together.
fn encoded_run(text: &str) -> &str {
    let is_one = |three: &&[u8]| matches!(three, [b'%', high, low] if high.is_ascii_hexdigit() && low.is_ascii_hexdigit());
    let many = text.as_bytes().chunks(3).take_while(is_one).count();
    &text[..many * 3]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_mark(name: &str, value: Option<&str>) -> Parameter {
        Parameter {
            value: value.map(str::to_owned),
            encoded: true,
            ..Parameter::new(name, "")
        }
    }

    #[test]
    fn only_what_would_go_in_another_way_has_the_mark() {
        for (typed, name, value) in [
            ("q=a,b", "q", "a,b"),
            ("q=a%20b", "q", "a b"),
            ("q=a b", "q", "a b"),
            ("city=C%C3%A1diz", "city", "Cádiz"),
            ("city=Cádiz", "city", "Cádiz"),
            ("off=100%", "off", "100%"),
            ("p=%2541", "p", "%41"),
            ("a=b=c", "a", "b=c"),
            ("u=https://b/c?d=1", "u", "https://b/c?d=1"),
            ("q=\"{x}\"<'>|\\^`", "q", "\"{x}\"<'>|\\^`"),
            ("id={{id}}", "id", "{{id}}"),
            // A `+` of what is made up is not a space.
            ("since={{$date:+2d}}", "since", "{{$date:+2d}}"),
        ] {
            assert_eq!(
                Parameter::typed(typed),
                Parameter::new(name, value),
                "{typed}"
            );
        }
        for (typed, name, value) in [
            ("q=a%2Cb", "q", "a%2Cb"),
            ("q=a+b", "q", "a+b"),
            ("q=%7e", "q", "%7e"),
            ("q=c%c3%a1", "q", "c%c3%a1"),
            ("q=%FF", "q", "%FF"),
            ("filter%5Bstatus%5D=1", "filter%5Bstatus%5D", "1"),
            ("sig=ab%2Fcd%3D", "sig", "ab%2Fcd%3D"),
            // What it writes is what was being sent.
            ("q=a%2Cb 'c' ñ 5%", "q", "a%2Cb%20%27c%27%20%C3%B1%205%25"),
            ("f=name%3D{{name}}", "f", "name%3D{{name}}"),
            ("f=a%2C{{$date:+2d}}", "f", "a%2C{{$date:+2d}}"),
        ] {
            assert_eq!(
                Parameter::typed(typed),
                with_mark(name, Some(value)),
                "{typed}"
            );
        }
        assert_eq!(Parameter::typed("a%2Cb"), with_mark("a%2Cb", None));
        let alone = Parameter {
            value: None,
            ..Parameter::new("expand", "")
        };
        assert_eq!(Parameter::typed("expand"), alone);
    }

    #[test]
    fn what_was_typed_goes_the_same_once_it_is_saved() {
        for typed in [
            "a=1",
            "a",
            "a=",
            "=1",
            "q=a%2Cb",
            "q=a+b",
            "q=%2b+%2B",
            "q=%",
            "q=%4",
            "q=%zz",
            "q=%4{{x}}",
            "q=%{{x}}",
            "q={{x}}1",
            "q=a%26b%3Dc%23d",
            "a%3Db=c",
            "q=%FF%C3",
            "q=\u{a0}\u{feff}",
            "q=%e2%82%ac€",
            "q=\t%09",
            "q=%00",
            "q={{",
            "q={{ x }}+",
            "q=;/?:@!$()*,~",
        ] {
            let saved = Parameter::typed(typed);
            assert_eq!(as_it_goes(&saved.written()), as_it_goes(typed), "{typed}");
            assert_eq!(Parameter::typed(&saved.written()), saved, "{typed}");
            if saved.encoded {
                assert!(goes_as_it_is(&saved.name, true), "{saved:?}");
                let value = saved.value.as_deref().unwrap_or_default();
                assert!(goes_as_it_is(value, false), "{saved:?}");
            }
        }
    }

    #[test]
    fn a_row_with_the_mark_is_one_parameter() {
        for wrong in [
            "a&admin=true",
            "a b",
            "a\nb",
            "a\r\nX: 1",
            "a\tb",
            "a\0",
            "a\u{7f}",
            "a#b",
            "a\"b",
            "a'b",
            "a<b",
            "a>b",
            "ñ",
            "\u{a0}",
            "%",
            "%4",
            "%zz",
            "%{{x}}",
            "a%2",
            "%4{{x}}",
        ] {
            assert!(!goes_as_it_is(wrong, false), "{wrong:?}");
            assert!(!goes_as_it_is(wrong, true), "{wrong:?}");
        }
        assert!(!goes_as_it_is("a=b", true));
        for right in [
            "",
            "a=b",
            "a%2Cb",
            "a+b",
            "{{x}}",
            "a%26{{$date:+2d}}",
            "[a]{b}|\\^`",
        ] {
            assert!(goes_as_it_is(right, false), "{right}");
        }
    }

    #[test]
    fn it_is_called_as_it_reads() {
        let row = with_mark("api%5Fkey", Some("a%2Cb+c{{$date:+2d}}"));
        assert_eq!(row.called(), "api_key");
        assert_eq!(row.worth().as_deref(), Some("a,b c{{$date:+2d}}"));
        let text = Parameter::new("api%5Fkey", "a+b");
        assert_eq!(text.called(), "api%5Fkey");
        assert_eq!(text.worth().as_deref(), Some("a+b"));
    }

    #[test]
    fn what_changes_of_one_with_the_mark_is_encoded_whole() {
        let mut row = with_mark("filter%5Ba%5D", Some("a%2Cb"));
        row.saying("filter[a]".into(), Some("a,c {{x}}&d".into()));
        let now = with_mark("filter%5Ba%5D", Some("a%2Cc%20{{x}}%26d"));
        assert_eq!(row, now);
        row.saying("filter[a]".into(), row.worth());
        assert_eq!(row, now, "nothing changed");
        let mut text = Parameter::new("a", "b");
        text.saying("a".into(), Some("c d".into()));
        assert_eq!(text, Parameter::new("a", "c d"));
    }

    #[test]
    fn the_mark_says_nothing_of_a_variable_alone() {
        for (name, value, is_for_nothing) in [
            ("a", "{{x}}", true),
            ("a", "{{x}}{{$guid}}", true),
            // It is for its name.
            ("a%5Bb%5D", "{{x}}", false),
            ("a", "", false),
            ("a", "a{{x}}", false),
            ("a", "{{x}}-", false),
            ("a", "-", false),
            ("a", "{{", false),
        ] {
            let row = with_mark(name, Some(value));
            assert_eq!(
                row.has_the_mark_for_nothing(),
                is_for_nothing,
                "{name}={value}"
            );
            let text = Parameter::new(name, value);
            assert!(!text.has_the_mark_for_nothing());
        }
    }
}
