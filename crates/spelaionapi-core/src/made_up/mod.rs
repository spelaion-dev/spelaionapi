//! `{{$guid}}` and the rest: values that are made up when a request is sent (ADR-008). None says
//! anything of the computer but the time, in UTC. The names are Postman's, with what they mean
//! there, but for the emails and the web pages: they are of domains that are nobody's.

mod chance;
mod invented;
mod javascript;
mod lists;
mod moment;

use std::collections::{BTreeMap, BTreeSet};

use crate::collections::{
    Auth, Body, Content, Row, encoded_in_path, start_of_address, with_made_up,
};
use chance::Chance;
pub(crate) use javascript::{RANDOM_INT, RANDOM_STRING, has_label, in_javascript};
use moment::Moment;

/// The longest that `$randomString` is.
const LONGEST: u64 = 10_000;

/// In bytes, all that one send makes up: some letters written many times could fill the memory.
const MOST: usize = 2_000_000;

/// The ones that are not in `invented`, as they are offered to who writes one.
const OWN: [&str; 7] = [
    "$guid",
    "$timestamp",
    "$isoTimestamp",
    "$date",
    "$date:+2d",
    "$randomInt",
    "$randomInt:1:6",
];
const STRING: &str = "$randomString:12";

/// What one send makes up: the time is read once, and what has a label is the same in all of it.
pub(crate) struct MadeUp {
    now: Moment,
    chance: Chance,
    /// What each one with a label is worth, by all that is written between its braces.
    labelled: BTreeMap<String, String>,
    /// What goes in the place of each one, when it is only to be seen.
    instead: Option<String>,
    /// All that was made up, as it is written, in no order that says anything.
    asked: BTreeSet<String>,
    /// How much can still be made up. `None`: it was too much.
    left: Option<usize>,
}

impl MadeUp {
    pub fn now() -> Self {
        Self::at(Moment::now())
    }

    /// Writes `word` in the place of each one that can be made up: what it will be is not known
    /// until it is sent.
    pub fn as_word(word: &str) -> Self {
        Self {
            instead: Some(word.to_owned()),
            ..Self::now()
        }
    }

    /// The same, with the variable `name`.
    pub fn as_variable(name: &str) -> Self {
        Self::as_word(&format!("{{{{{name}}}}}"))
    }

    fn at(now: Moment) -> Self {
        Self {
            now,
            chance: Chance::new(),
            labelled: BTreeMap::new(),
            instead: None,
            asked: BTreeSet::new(),
            left: Some(MOST),
        }
    }

    /// Whether it stopped, for having made up all that a send can have.
    pub fn is_too_much(&self) -> bool {
        self.left.is_none()
    }

    /// What `written` is worth, with its `$` and without its braces. `None`: there is none that is
    /// called so, or its options are wrong.
    pub fn one(&mut self, written: &str) -> Option<String> {
        let left = self.left?;
        let worth = self.worth(written)?;
        self.asked.insert(written.to_owned());
        if let Some(instead) = &self.instead {
            return Some(instead.clone());
        }
        self.left = left.checked_sub(worth.len());
        self.left.map(|_| worth)
    }

    /// The same, as a value of an address: it neither adds a part to the path nor a parameter.
    pub fn one_of_address(&mut self, written: &str) -> Option<String> {
        let one = self.one(written)?;
        Some(match self.instead {
            Some(_) => one,
            None => encoded_in_path(&one),
        })
    }

    /// What was made up, as it is written, with its `$`.
    pub fn asked(self) -> BTreeSet<String> {
        self.asked
    }

    fn worth(&mut self, written: &str) -> Option<String> {
        if let Some(worth) = self.labelled.get(written) {
            return Some(worth.clone());
        }
        let (name, label, options) = read(written)?;
        let worth = self.made(name, options)?;
        if label.is_some() {
            self.labelled.insert(written.to_owned(), worth.clone());
        }
        Some(worth)
    }

    /// `value` with all that can be made up in it.
    pub fn in_value(&mut self, value: &mut String) {
        if value.contains("{{$") {
            *value = with_made_up(value, |written| self.one(written));
        }
    }

    /// The same, in one line, as a header has it.
    fn in_line(&mut self, value: &mut String) {
        if value.contains("{{$") {
            let one_line = |made: String| made.replace('\n', " ");
            *value = with_made_up(value, |written| self.one(written).map(one_line));
        }
    }

    /// `written`, an address, with what is made up but in its server.
    pub fn in_address(&mut self, written: &str) -> String {
        in_address(written, |one| self.one_of_address(one))
    }

    /// One that is turned off is not sent, and stays as it is written.
    pub fn in_header(&mut self, header: &mut Row) {
        if header.enabled
            && let Some(value) = &mut header.value
        {
            self.in_line(value);
        }
    }

    /// One that is turned off is not sent, and stays as it is written.
    fn in_field(&mut self, row: &mut Row) {
        if row.enabled
            && let Some(value) = &mut row.value
        {
            self.in_value(value);
        }
    }

    pub fn in_auth(&mut self, auth: &mut Auth) {
        match auth {
            Auth::None => {}
            Auth::Basic { username, password } => {
                self.in_line(username);
                self.in_line(password);
            }
            Auth::Bearer { token } => self.in_line(token),
            Auth::ApiKey { value, .. } => self.in_line(value),
            Auth::Aws {
                access_key,
                secret_key,
                session_token,
                region,
                service,
            } => {
                let keys = [access_key, secret_key].into_iter().chain(session_token);
                keys.chain([region, service])
                    .for_each(|value| self.in_line(value));
            }
            Auth::Jwt {
                key,
                claims,
                header,
                prefix,
                algorithm: _,
                expires_in: _,
                place: _,
                name: _,
            } => {
                // They are JSON, where a line is not broken in a string.
                let one_line = |made: String| made.replace('\n', "\\n");
                for text in [claims].into_iter().chain(header) {
                    *text = with_made_up(text, |written| self.one(written).map(one_line));
                }
                for value in [key].into_iter().chain(prefix) {
                    self.in_line(value);
                }
            }
        }
    }

    /// Not in the name of a file.
    pub fn in_body(&mut self, body: &mut Body) {
        match body {
            // It is in a string there, where a line is not broken.
            Body::Json(content) => {
                if let Content::Text {
                    text,
                    variables: true,
                } = content
                {
                    let one_line = |made: String| made.replace('\n', "\\n");
                    *text = with_made_up(text, |written| self.one(written).map(one_line));
                }
            }
            Body::Xml(content) | Body::Text(content) => {
                if let Content::Text {
                    text,
                    variables: true,
                } = content
                {
                    self.in_value(text);
                }
            }
            Body::Form { fields } => fields.iter_mut().for_each(|row| self.in_field(row)),
            Body::Multipart { parts } => {
                for part in parts.iter_mut().filter(|part| part.enabled) {
                    if let Some(value) = &mut part.value {
                        self.in_value(value);
                    }
                    if let Some(says) = &mut part.content_type {
                        self.in_line(says);
                    }
                }
            }
            Body::File { .. } => {}
        }
    }

    fn made(&mut self, name: &str, options: Option<&str>) -> Option<String> {
        let moment = |text: fn(Moment) -> String| {
            let moved = match options {
                Some(by) => self.now.moved(by)?,
                None => self.now,
            };
            Some(text(moved))
        };
        match name {
            "$timestamp" => moment(Moment::seconds),
            "$isoTimestamp" => moment(Moment::iso),
            "$date" => moment(Moment::date),
            "$randomInt" => {
                let (least, most) = match options {
                    Some(options) => {
                        let (least, most) = options.split_once(':')?;
                        (whole_number(least)?, whole_number(most)?)
                    }
                    None => (0, 1000),
                };
                (least <= most).then(|| self.chance.between(least, most).to_string())
            }
            "$randomString" => {
                let len: u64 = digits(options?)?.parse().ok()?;
                let is_right = (1..=LONGEST).contains(&len);
                is_right.then(|| self.chance.letters_and_digits(len))
            }
            _ if options.is_some() => None,
            "$guid" => Some(self.chance.uuid()),
            _ => invented::one(name.strip_prefix('$')?, &mut self.chance, self.now),
        }
    }
}

/// The name of `written`, its label and its options. `None`: it is not written as one.
fn read(written: &str) -> Option<(&str, Option<&str>, Option<&str>)> {
    let (called, options) = match written.split_once(':') {
        Some((called, options)) => (called, Some(options)),
        None => (written, None),
    };
    let (name, label) = match called.split_once('.') {
        Some((name, label)) => (name, Some(label)),
        None => (called, None),
    };
    let is_wrong = label.is_some_and(|label| label.is_empty() || label.contains('+'));
    (!is_wrong).then_some((name, label, options))
}

fn digits(text: &str) -> Option<&str> {
    let is_right = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    is_right.then_some(text)
}

fn whole_number(text: &str) -> Option<i64> {
    digits(text.strip_prefix('-').unwrap_or(text))?;
    text.parse().ok()
}

/// Whether `written`, with its `$`, can be made up.
pub(crate) fn is_one(written: &str) -> bool {
    MadeUp::now().one(written).is_some()
}

/// The address `written` with what is made up as `make` gives it, but in its server: where a
/// request goes is never left to chance.
pub(crate) fn in_address(written: &str, make: impl FnMut(&str) -> Option<String>) -> String {
    let (server, rest) = written.split_at(start_of_address(written).len());
    server.to_owned() + &with_made_up(rest, make)
}

/// One that can be made up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Example {
    /// As it is written, without its braces.
    pub name: String,
    /// What it could be.
    pub example: String,
}

/// All of them, with what each one could be: for who writes one.
pub fn examples() -> Vec<Example> {
    let mut making = MadeUp::now();
    let invented = invented::NAMES.iter().map(|name| format!("${name}"));
    let own = OWN.into_iter().chain([STRING]).map(str::to_owned);
    let one = |name: String| {
        let example = making.one(&name)?;
        Some(Example { name, example })
    };
    own.chain(invented).filter_map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collections::JwtAlgorithm;

    /// 2026-12-29T01:50:07.042Z
    fn making() -> MadeUp {
        MadeUp::at(Moment::from_millis(1_798_509_007_042))
    }

    #[test]
    fn a_moment_is_in_utc_and_can_be_moved() {
        for (written, expected) in [
            ("$timestamp", "1798509007"),
            ("$isoTimestamp", "2026-12-29T01:50:07.042Z"),
            ("$date", "2026-12-29"),
            ("$date:+2d", "2026-12-31"),
            ("$date:+3d", "2027-01-01"),
            ("$date:-2h", "2026-12-28"),
            ("$date:+1w", "2027-01-05"),
            ("$date:+429d", "2028-03-02"),
            ("$isoTimestamp:-90m", "2026-12-29T00:20:07.042Z"),
            ("$timestamp:+10s", "1798509017"),
            ("$timestamp:-1798509008s", "-1"),
            ("$date:-1798509008s", "1969-12-31"),
            ("$date.shipped:+0d", "2026-12-29"),
        ] {
            let made = making().one(written);
            assert_eq!(made.as_deref(), Some(expected), "{written}");
        }
    }

    #[test]
    fn what_does_not_exist_or_has_wrong_options_is_not_made_up() {
        for written in [
            "guid",
            "$",
            "$Guid",
            "$guide",
            "$randomNothing",
            "$guid.",
            "$guid:",
            "$guid:3",
            "$guid.a+b",
            "$randomCity:3",
            "$date:",
            "$date:2d",
            "$date:+d",
            "$date:+2",
            "$date:+2y",
            "$date:++2d",
            "$date:+-2d",
            "$date:+2d:+2d",
            "$date:+99999999999999999999d",
            "$date:+9223372036854775807w",
            "$date:+9999999d",
            "$randomInt:1",
            "$randomInt:6:1",
            "$randomInt:1:6:7",
            "$randomInt::6",
            "$randomInt:+1:6",
            "$randomInt:a:6",
            "$randomInt:1:99999999999999999999",
            "$randomString",
            "$randomString:",
            "$randomString:0",
            "$randomString:+3",
            "$randomString:10001",
        ] {
            assert_eq!(making().one(written), None, "{written}");
            assert!(!is_one(written), "{written}");
        }
    }

    #[test]
    fn numbers_have_both_ends_and_a_text_its_length() {
        let mut making = making();
        let mut all = |written: &str, times: usize| -> BTreeSet<i64> {
            let one = |_| making.one(written).unwrap().parse().unwrap();
            (0..times).map(one).collect()
        };
        let wanted: BTreeSet<i64> = (1..=6).collect();
        assert_eq!(all("$randomInt:1:6", 1000), wanted);
        assert_eq!(all("$randomInt:-1:1", 200), [-1, 0, 1].into());
        assert_eq!(all("$randomInt:7:7", 3), [7].into());
        assert!(
            all("$randomInt", 2000)
                .iter()
                .all(|n| (0..=1000).contains(n))
        );
        // All that a number can be is one more than what a `u64` counts.
        let widest = format!("$randomInt:{}:{}", i64::MIN, i64::MAX);
        assert!(all(&widest, 50).len() > 40);
        for len in [1, 12, 10_000] {
            let text = making.one(&format!("$randomString:{len}")).unwrap();
            assert_eq!(text.len(), len);
            assert!(text.bytes().all(|byte| byte.is_ascii_alphanumeric()));
        }
    }

    #[test]
    fn two_are_two_values_and_a_label_makes_them_one() {
        let mut making = making();
        let mut one = |written: &str| making.one(written).unwrap();
        assert_ne!(one("$guid"), one("$guid"));
        let order = one("$guid.order");
        assert_eq!(one("$guid.order"), order);
        assert_ne!(one("$guid.other"), order);
        assert_ne!(one("$randomUUID.order"), order);
        assert_eq!(one("$randomString.a:20"), one("$randomString.a:20"));
        // Another send makes up others.
        assert_ne!(super::tests::making().one("$guid.order").unwrap(), order);
    }

    #[test]
    fn what_signs_or_says_a_token_takes_one_line() {
        let lines = "{{$randomLoremParagraphs}}".to_owned();
        let mut auth = Auth::Jwt {
            algorithm: JwtAlgorithm::Hs256,
            key: lines.clone(),
            claims: format!("{{\"a\": \"{lines}\"}}"),
            header: Some(format!("{{\"b\": \"{lines}\"}}")),
            expires_in: None,
            place: None,
            name: None,
            prefix: Some(lines),
        };
        making().in_auth(&mut auth);
        let Auth::Jwt {
            key,
            claims,
            header,
            prefix,
            ..
        } = auth
        else {
            unreachable!("it was one");
        };
        for text in [&claims, &header.unwrap()] {
            let read: BTreeMap<String, String> = serde_json::from_str(text).unwrap();
            let said = read.values().next().unwrap();
            assert_eq!(said.matches('\n').count(), 2, "{text}");
        }
        for text in [key, prefix.unwrap()] {
            assert!(!text.contains('\n') && !text.contains("{{"), "{text}");
        }
    }

    #[test]
    fn a_uuid_is_one_of_the_fourth_version() {
        let mut making = making();
        let mut seen = BTreeSet::new();
        for _ in 0..1000 {
            let uuid = making.one("$guid").unwrap();
            let bytes = uuid.as_bytes();
            assert_eq!(uuid.len(), 36);
            assert_eq!(bytes[14], b'4', "{uuid}");
            assert!(b"89ab".contains(&bytes[19]), "{uuid}");
            for (at, byte) in uuid.bytes().enumerate() {
                let is_dash = [8, 13, 18, 23].contains(&at);
                assert_eq!(byte == b'-', is_dash, "{uuid}");
                assert!(is_dash || matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
            }
            assert!(seen.insert(uuid));
        }
    }

    #[test]
    fn an_address_makes_up_nothing_in_its_server() {
        for (written, expected) in [
            ("https://a.test/{{$x}}?b={{$x}}", "https://a.test/1?b=1"),
            ("https://{{$x}}.test/{{$x}}", "https://{{$x}}.test/1"),
            ("https://a.test:{{$x}}/", "https://a.test:{{$x}}/"),
            ("https://a.test{{$x}}?{{$x}}", "https://a.test{{$x}}?1"),
            (r"https://a{{$x}}\{{$x}}", r"https://a{{$x}}\1"),
            ("{{base}}{{$x}}/{{$x}}", "{{base}}{{$x}}/1"),
            ("{{base}}/{{$x}}/{{id}}/{{", "{{base}}/1/{{id}}/{{"),
            ("{{$x}}", "{{$x}}"),
            ("/orders/{{$x}}", "/orders/1"),
        ] {
            let made = in_address(written, |_| Some("1".to_owned()));
            assert_eq!(made, expected, "{written}");
        }
    }

    #[test]
    fn each_one_that_is_offered_can_be_made_up() {
        let all = examples();
        assert_eq!(all.len(), OWN.len() + 1 + invented::NAMES.len());
        for Example { name, .. } in all {
            assert!(is_one(&name), "{name}");
        }
    }
}
