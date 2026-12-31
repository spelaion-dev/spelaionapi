//! The secrets that a send had, to take them out of what came back before it is kept: a server can
//! answer with what it was sent. Kept apart so that a change here needs a person
//! (`.github/CODEOWNERS`).

use std::collections::BTreeSet;
use std::ops::Range;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use icu_normalizer::DecomposingNormalizerBorrowed;
use icu_normalizer::properties::CanonicalCombiningClassMapBorrowed;

use crate::collections::around_variables;
use crate::secrets::{Found, in_order, is_scheme, replaced};
use crate::unseen::is_unseen;

/// Shorter than this it is anywhere by chance, and where it was would say it.
const SHORTEST: usize = 4;

/// What goes in the place of a secret. No longer than any that is taken out.
pub(crate) const HIDDEN: &str = "***";

/// What a server is told of a scheme's parameters, and is no secret: where it is asked and how.
const TOLD: [&str; 7] = [
    "uri",
    "realm",
    "qop",
    "algorithm",
    "nc",
    "signedheaders",
    "userhash",
];

/// How many times what came back may be written inside something else: a JSON that is a text of
/// another one, with an address in it.
const DEEPEST: usize = 3;

/// Secrets, in the ways that are not undone to look for them.
type Forms = BTreeSet<Form>;

/// It has no `Debug`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Form {
    /// What the secret is told by.
    name: String,
    says: String,
    capitals: String,
    /// In hexadecimal. `None`: it is too short, and would be in any number.
    bytes: Option<String>,
}

/// The secrets of a send. It has no `Debug`.
#[derive(Default, Clone)]
pub(crate) struct KnownSecrets {
    whole: Forms,
    /// What is in something that was written, and may be a word as any other: `dark`, of a cookie.
    parts: Forms,
    /// The ones that are too short to be taken out.
    short: Forms,
    /// The whole value of each cookie and of each parameter that was written: one may be a
    /// session, and none is a piece of another text.
    values: Forms,
}

impl KnownSecrets {
    /// One that is known to be a secret, called `name`.
    pub fn add(&mut self, name: &str, secret: &str) {
        for secret in [secret, secret.trim()] {
            let is_short = |way: &String| secret.len().min(way.len()) < SHORTEST;
            for short in ways(secret).filter(|way| !way.is_empty() && is_short(way)) {
                each_form(&mut self.short, name, &short);
            }
            add_forms(&mut self.whole, name, secret);
        }
    }

    /// One that was written in a request, with what is around it there: a scheme, its quotes, the
    /// names of a cookie. What is found by a name can be a word that says nothing.
    pub fn add_written(&mut self, name: &str, written: &str) {
        let whole = written.trim_matches(is_around);
        add_word(&mut self.whole, name, whole);
        // What a variable is called is no secret.
        let mut own = String::new();
        around_variables(whole, |text| {
            own.push_str(text);
            own.push(' ');
            String::new()
        });
        add_values(&mut self.values, name, &own);
        if !own.trim().is_empty() && own.trim().len() < SHORTEST {
            each_form(&mut self.values, name, own.trim());
        }
        let first = own.trim_start().split_once(char::is_whitespace);
        let after = first.filter(|(word, _)| !word.contains(['=', ';', ',', ':']));
        if let Some(values) = after.and_then(|(_, rest)| values_of(rest, ',')) {
            for value in values {
                add_pieces(&mut self.parts, name, &value);
            }
        } else if let Some((scheme, rest)) = after.filter(|(word, _)| is_scheme(word)) {
            add_word(&mut self.whole, name, rest.trim_matches(is_around));
            add_pieces(&mut self.parts, name, rest);
            // The `=` that it may end with are not in `whole`.
            if scheme.eq_ignore_ascii_case("basic")
                && let Ok(decoded) = STANDARD_NO_PAD.decode(rest.trim().trim_end_matches('='))
                && let Ok(decoded) = String::from_utf8(decoded)
                && let Some((user, password)) = decoded.split_once(':')
            {
                let secret = if password.is_empty() { user } else { password };
                add_forms(&mut self.whole, name, secret);
                add_forms(&mut self.whole, name, &STANDARD.encode(&decoded));
            }
        } else if let Some(values) = values_of(&own, ';') {
            for value in values {
                add_pieces(&mut self.parts, name, &value);
            }
        } else {
            add_pieces(&mut self.parts, name, &own);
        }
    }

    /// The password of who goes somewhere with a user, alone and as both are written together.
    pub fn add_basic(&mut self, user: &str, password: &str) {
        self.add("", password);
        let pair = STANDARD.encode(format!("{user}:{password}"));
        self.add_written("", &format!("Basic {pair}"));
    }

    /// Whether every one can be found: one that is too short cannot, and then nothing that came
    /// back is kept.
    pub fn can_be_found(&self) -> bool {
        self.short.is_empty()
    }

    /// Where `text` has a whole one, in any of the ways that it can be written, by its name.
    pub fn places(&self, text: &str) -> Vec<Found> {
        found_in(text, self.whole.iter(), Letters::AsTheyAre)
    }

    /// `text`, which came back, without them. Whoever answers can say them in capitals.
    pub fn out_of(&self, text: &str) -> String {
        let all = self.whole.iter().chain(&self.parts);
        replaced(text, &found_in(text, all, Letters::AlsoCapitals), HIDDEN)
    }

    /// Whether `text`, which would go to another server, has one: also one that is short, or the
    /// whole value of a cookie. It can be there by chance, and then what would go does not.
    pub fn may_be_in(&self, text: &str) -> bool {
        let all = self.whole.iter().chain(&self.short).chain(&self.values);
        !found_in(text, all, Letters::AlsoCapitals).is_empty()
    }

    /// `text`, which the person wrote, without the whole ones, and the names of the ones that it
    /// had. The words that are only a part of one stay: without them it would ask for something
    /// else.
    pub fn out_of_written(&self, text: &str) -> (String, Vec<String>) {
        let found = found_in(text, self.whole.iter(), Letters::AsTheyAre);
        let mut names: Vec<String> = Vec::new();
        for Found { name, .. } in &found {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        (replaced(text, &found, HIDDEN), names)
    }
}

/// Whether `secret` cannot be looked for: also when only what is seen of it is so short.
pub(crate) fn is_too_short(secret: &str) -> bool {
    ways(secret).any(|way| way.len() < SHORTEST)
}

/// `secret` as it is written and, if it is another, as it is seen.
fn ways(secret: &str) -> impl Iterator<Item = String> {
    let seen = Written::of(secret).as_seen();
    let seen = seen.and_then(|seen| String::from_utf8(seen.bytes).ok());
    std::iter::once(secret.to_owned()).chain(seen)
}

fn is_around(c: char) -> bool {
    c.is_whitespace() || "\"'`,;=:<>{}[]()&|".contains(c)
}

/// What can join a secret to another text, as in `ana/secret`, and can be a letter of one too, as
/// in base64: what is around it is looked for apart, and together all the same. A `-` or a `_` is
/// not one: a word of any text has them.
fn may_join(c: char) -> bool {
    is_around(c) || (c.is_ascii_punctuation() && !matches!(c, '-' | '_'))
}

fn add_word(to: &mut Forms, name: &str, word: &str) {
    if !matches!(word, "true" | "false" | "null") && !is_scheme(word) {
        add_forms(to, name, word);
    }
}

/// `text` and each of its words, also of what it says once undone: a secret can be only a part of a
/// value, as in `ana:secret` or in a JSON.
fn add_pieces(to: &mut Forms, name: &str, text: &str) {
    each_undone(text, |written| {
        // What is undone may be no text.
        if let Ok(text) = std::str::from_utf8(&written.bytes) {
            for piece in [text.trim_matches(is_around)]
                .into_iter()
                .chain(text.split(is_around))
                .chain(text.split(may_join))
            {
                add_word(to, name, piece);
            }
        }
    });
}

/// The value of each `name=value` of `text`, a cookie or the parameters of a scheme, whatever
/// else it has, and what each one says once undone.
fn add_values(to: &mut Forms, name: &str, text: &str) {
    for between in [&[';'][..], &[';', ','], &[';', ',', '&']] {
        for pair in text.split(between) {
            let Some((called, value)) = pair.split_once('=') else {
                continue;
            };
            // The scheme can be before the first one.
            let called = called.split_whitespace().last().unwrap_or_default();
            // A cookie can be called so.
            if between.len() > 1 && TOLD.contains(&&*called.to_lowercase()) {
                continue;
            }
            each_undone(value, |written| {
                if let Ok(value) = std::str::from_utf8(&written.bytes) {
                    add_word(to, name, value.trim_matches(is_around));
                }
            });
        }
    }
}

/// One that is short as it is written stays so, though it takes more bytes as it is seen: `sí`.
fn add_forms(to: &mut Forms, name: &str, secret: &str) {
    let is_long = |way: &String| secret.len() >= SHORTEST && way.len() >= SHORTEST;
    for way in ways(secret).filter(is_long) {
        each_form(to, name, &way);
    }
}

fn each_form(to: &mut Forms, name: &str, secret: &str) {
    let bytes = secret.as_bytes();
    for form in [
        secret.to_owned(),
        // In a form, once its other letters are as they were.
        secret.replace(' ', "+"),
        STANDARD.encode(bytes),
        STANDARD_NO_PAD.encode(bytes),
        URL_SAFE.encode(bytes),
        URL_SAFE_NO_PAD.encode(bytes),
    ] {
        to.insert(Form {
            name: name.to_owned(),
            capitals: form.to_uppercase(),
            bytes: (form.len() >= SHORTEST)
                .then(|| form.bytes().map(|byte| format!("{byte:02x}")).collect()),
            says: form,
        });
    }
}

/// The values of `text`, when all of it is `name=value` with `between` after each one.
fn values_of(text: &str, between: char) -> Option<Vec<String>> {
    let mut values = Vec::new();
    for pair in text.split(between).map(str::trim).filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=')?;
        let is_name = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
        // A token in base64 ends so.
        if name.is_empty() || !name.chars().all(is_name) || value.starts_with('=') {
            return None;
        }
        if value.is_empty() && !text.contains(between) {
            return None;
        }
        if TOLD.contains(&&*name.to_lowercase()) && between == ',' {
            continue;
        }
        values.push(value.to_owned());
    }
    (!values.is_empty()).then_some(values)
}

/// How the letters of a secret may be where it is looked for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Letters {
    AsTheyAre,
    AlsoCapitals,
}

/// Where `text` has one of `secrets`, however it is written there: what is written in another way
/// is undone, whoever wrote it, and looked for in that, and in what is seen of it.
fn found_in<'a>(
    text: &str,
    secrets: impl Iterator<Item = &'a Form> + Clone,
    letters: Letters,
) -> Vec<Found> {
    let mut found = Vec::new();
    let mut look = |written: &Written| {
        let digits = written.digits();
        for form in secrets.clone() {
            let mut add = |at| {
                found.push(Found {
                    name: form.name.clone(),
                    at,
                    is_around: false,
                });
            };
            written.find(form.says.as_bytes(), &mut add);
            if letters == Letters::AlsoCapitals && form.capitals != form.says {
                written.find(form.capitals.as_bytes(), &mut add);
            }
            if let (Some(digits), Some(bytes)) = (&digits, &form.bytes) {
                digits.find(bytes.as_bytes(), &mut add);
            }
        }
    };
    each_undone(text, |written| {
        look(written);
        if let Some(seen) = written.as_seen() {
            look(&seen);
        }
    });
    in_order(found)
}

/// Everything that `text`, a whole value, can be read as: as it is, and with each way of writing it
/// in another text undone, one inside another. What is written as `Summer%212024` in a form is
/// `Summer!2024` anywhere else.
pub(crate) fn readings(text: &str) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    let mut left = vec![(text.trim().to_owned(), 0)];
    while let Some((text, depth)) = left.pop() {
        if text.is_empty() || !all.insert(text.clone()) || depth > DEEPEST {
            continue;
        }
        let mut undone: Vec<Vec<u8>> = [Undoing::Backslash, Undoing::Percent, Undoing::Html]
            .into_iter()
            .filter_map(|how| Some(Written::of(&text).undone(how)?.bytes))
            .collect();
        // In a form it is a space, and one that is written as `%2B` is not.
        let with_spaces = text.replace('+', " ");
        undone.extend(
            Written::of(&with_spaces)
                .undone(Undoing::Percent)
                .map(|one| one.bytes),
        );
        undone.push(with_spaces.into_bytes());
        let inside = text.strip_prefix("<![CDATA[");
        let inside = inside.and_then(|text| text.strip_suffix("]]>"));
        undone.extend(inside.map(|text| text.as_bytes().to_vec()));
        let bare = text.trim_end_matches('=');
        undone.extend(STANDARD_NO_PAD.decode(bare));
        undone.extend(URL_SAFE_NO_PAD.decode(bare));
        // Who logs in goes before the password, and a key can be there alone.
        if let Some((user, password)) = text.split_once(':')
            && !password.starts_with("//")
        {
            let secret = if password.is_empty() { user } else { password };
            undone.push(secret.as_bytes().to_vec());
        }
        for bytes in undone {
            // What is undone may be no text.
            if let Ok(text) = String::from_utf8(bytes)
                && !text.contains('\0')
            {
                left.push((text.trim().to_owned(), depth + 1));
            }
        }
    }
    all
}

/// Gives `text` to `look`, as it is and with what is written in another way undone.
fn each_undone(text: &str, mut look: impl FnMut(&Written)) {
    let mut left = vec![(Written::of(text), 0)];
    while let Some((written, depth)) = left.pop() {
        look(&written);
        if depth < DEEPEST {
            let all = [Undoing::Backslash, Undoing::Percent, Undoing::Html];
            let undone = all.into_iter().filter_map(|how| written.undone(how));
            left.extend(undone.map(|undone| (undone, depth + 1)));
        }
    }
}

/// A way to write a letter as others.
#[derive(Clone, Copy)]
enum Undoing {
    /// Of a JSON, of JavaScript or of Rust: `\"`, `\u0026`, `\x26`, `\u{26}`.
    Backslash,
    /// Of an address: `%26`.
    Percent,
    /// Of HTML or XML: `&amp;`, `&#38;`, `&#x26;`.
    Html,
}

/// A text with some of its letters undone, and where each byte is in what it was.
struct Written {
    bytes: Vec<u8>,
    at: Vec<Range<usize>>,
}

impl Written {
    fn of(text: &str) -> Self {
        Self {
            bytes: text.as_bytes().to_vec(),
            at: (0..text.len()).map(|at| at..at + 1).collect(),
        }
    }

    fn find(&self, form: &[u8], mut found: impl FnMut(Range<usize>)) {
        self.find_each(form, |own| found(self.place(&own)));
    }

    /// Where these of its bytes are in what it was.
    fn place(&self, own: &Range<usize>) -> Range<usize> {
        self.at[own.start].start..self.at[own.end - 1].end
    }

    /// The same as `find`, with which of its own bytes they are.
    fn find_each(&self, form: &[u8], mut found: impl FnMut(Range<usize>)) {
        let Some(first) = form.first() else { return };
        let mut from = 0;
        while let Some(at) = self.bytes[from..].iter().position(|byte| byte == first) {
            let at = from + at;
            let last = at + form.len() - 1;
            // Half of a letter is another one: `cafe` is not in `café`.
            let is_whole = || {
                let before = at.checked_sub(1).map(|before| &self.at[before]);
                before != Some(&self.at[at]) && self.at.get(last + 1) != Some(&self.at[last])
            };
            if self.bytes[at..].starts_with(form) && is_whole() {
                found(at..last + 1);
            }
            // One can start inside another.
            from = at + 1;
        }
    }

    /// As it is seen: without what is not drawn, and each letter apart from its accents, which are in
    /// one order, since `é` can be one letter or two. `None` when it is no other.
    fn as_seen(&self) -> Option<Self> {
        let is_kept = |c: char| matches!(c, '\n' | '\r' | '\t') || !is_unseen(c);
        let is_plain = |byte: &u8| byte.is_ascii() && is_kept(char::from(*byte));
        if self.bytes.iter().all(is_plain) {
            return None;
        }
        let classes = CanonicalCombiningClassMapBorrowed::new();
        let mut seen = Self {
            bytes: Vec::with_capacity(self.bytes.len()),
            at: Vec::with_capacity(self.bytes.len()),
        };
        let mut from = 0;
        for chunk in self.bytes.utf8_chunks() {
            // A letter with its accents, and where it is.
            let mut letter = String::new();
            let mut whole = 0..0;
            for c in chunk.valid().chars() {
                let at = self.at[from].start..self.at[from + c.len_utf8() - 1].end;
                from += c.len_utf8();
                if !is_kept(c) {
                    continue;
                }
                // No accent is before that one, and most of any text is.
                if c < '\u{300}' || classes.get_u8(c) == 0 {
                    seen.push_letter(&letter, &whole);
                    letter.clear();
                }
                if letter.is_empty() {
                    whole.start = at.start;
                }
                whole.end = at.end;
                letter.push(c);
            }
            seen.push_letter(&letter, &whole);
            // It is no text.
            for byte in chunk.invalid() {
                seen.bytes.push(*byte);
                seen.at.push(self.at[from].clone());
                from += 1;
            }
        }
        (seen.bytes != self.bytes).then_some(seen)
    }

    /// Adds `letter`, with its accents apart, all of it at `at`.
    fn push_letter(&mut self, letter: &str, at: &Range<usize>) {
        if let [byte] = letter.as_bytes() {
            self.bytes.push(*byte);
            self.at.push(at.clone());
            return;
        }
        let apart = DecomposingNormalizerBorrowed::new_nfd().normalize(letter);
        self.at.extend(apart.bytes().map(|_| at.clone()));
        self.bytes.extend(apart.bytes());
    }

    /// Its hexadecimal digits. `None`: there are not as many together as the shortest secret has.
    fn digits(&self) -> Option<Digits> {
        const FEWEST: usize = 2 * SHORTEST;
        // With an accent it is another letter.
        let is_digit = |at: usize| {
            self.bytes.get(at).is_some_and(u8::is_ascii_hexdigit)
                && self.at.get(at + 1) != Some(&self.at[at])
        };
        let is_marked = |at: usize| {
            let mark = self.bytes.get(at..at + 2);
            mark.is_some_and(|mark| mark.eq_ignore_ascii_case(b"0x")) && is_digit(at + 2)
        };
        let mut digits = Digits {
            all: Self {
                bytes: Vec::new(),
                at: Vec::new(),
            },
            from: Vec::new(),
        };
        // Where the ones that are together start.
        let mut start = 0;
        let mut from = 0;
        while from <= self.bytes.len() {
            if is_marked(from) && (from == 0 || !is_digit(from - 1)) {
                from += 2;
                continue;
            }
            match self.bytes.get(from) {
                Some(digit) if is_digit(from) => {
                    digits.push(digit.to_ascii_lowercase(), self.at[from].clone(), from);
                }
                Some(b':' | b'-') => {}
                Some(space) if space.is_ascii_whitespace() => {}
                // Without the `0x`, they are the numbers of a list.
                Some(b',') if is_marked(self.after_spaces(from + 1)) => {}
                Some(_) | None => {
                    if digits.from.len() - start < FEWEST {
                        digits.truncate(start);
                    } else {
                        digits.push(b'.', 0..0, from);
                    }
                    start = digits.from.len();
                }
            }
            from += 1;
        }
        (!digits.from.is_empty()).then_some(digits)
    }

    fn after_spaces(&self, from: usize) -> usize {
        let rest = self.bytes[from..].iter();
        from + rest.take_while(|byte| byte.is_ascii_whitespace()).count()
    }

    /// `None` when it has nothing to undo.
    fn undone(&self, how: Undoing) -> Option<Self> {
        let mark = match how {
            Undoing::Backslash => b'\\',
            Undoing::Percent => b'%',
            Undoing::Html => b'&',
        };
        let mut undone = Self {
            bytes: Vec::with_capacity(self.bytes.len()),
            at: Vec::with_capacity(self.bytes.len()),
        };
        let mut is_other = false;
        let mut from = 0;
        while let Some(byte) = self.bytes.get(from) {
            let rest = &self.bytes[from..];
            let read = (*byte == mark).then(|| match how {
                Undoing::Backslash => after_backslash(rest),
                Undoing::Percent => number(rest.get(1..3), 16)
                    .and_then(|byte| Some((vec![u8::try_from(byte).ok()?], 3))),
                Undoing::Html => entity(rest),
            });
            if let Some((letter, len)) = read.flatten() {
                is_other = true;
                let at = self.at[from].start..self.at[from + len - 1].end;
                undone.at.extend(letter.iter().map(|_| at.clone()));
                undone.bytes.extend(letter);
                from += len;
            } else {
                undone.bytes.push(*byte);
                undone.at.push(self.at[from].clone());
                from += 1;
            }
        }
        is_other.then_some(undone)
    }
}

/// The hexadecimal digits of a text, in lower case, one after another also where something goes
/// between one byte and the next: `41 4B`, `41:4b`, `0x41, 0x4b`, and in lines. What is another
/// thing is a `.`.
struct Digits {
    all: Written,
    /// Where each one is in the text.
    from: Vec<usize>,
}

impl Digits {
    fn push(&mut self, digit: u8, at: Range<usize>, from: usize) {
        self.all.bytes.push(digit);
        self.all.at.push(at);
        self.from.push(from);
    }

    fn truncate(&mut self, len: usize) {
        self.all.bytes.truncate(len);
        self.all.at.truncate(len);
        self.from.truncate(len);
    }

    /// Where they have `bytes`. The two of a byte are together, and those of `3 1 3 2` are none.
    fn find(&self, bytes: &[u8], mut found: impl FnMut(Range<usize>)) {
        self.all.find_each(bytes, |own| {
            let mut pairs = self.from[own.clone()].chunks(2);
            if pairs.all(|pair| pair[0] + 1 == pair[1]) {
                found(self.all.place(&own));
            }
        });
    }
}

fn number(digits: Option<&[u8]>, base: u32) -> Option<u32> {
    let digits = std::str::from_utf8(digits?).ok()?;
    // `from_str_radix` takes a sign.
    if !digits.chars().all(|digit| digit.is_digit(base)) {
        return None;
    }
    u32::from_str_radix(digits, base).ok()
}

/// The letter that `text` starts with, after a `\`, and how many bytes it takes there.
fn after_backslash(text: &[u8]) -> Option<(Vec<u8>, usize)> {
    let plain = |letter: u8| Some((vec![letter], 2));
    let numbered = |code: u32, len| Some((char::from_u32(code)?.to_string().into_bytes(), len));
    match text.get(1)? {
        b'n' => plain(b'\n'),
        b'r' => plain(b'\r'),
        b't' => plain(b'\t'),
        b'b' => plain(8),
        b'f' => plain(12),
        letter @ (b'"' | b'\'' | b'\\' | b'/') => plain(*letter),
        b'x' => numbered(number(text.get(2..4), 16)?, 4),
        b'u' if text.get(2) == Some(&b'{') => {
            const MOST_DIGITS: usize = 6;
            let digits = text.get(3..)?;
            let ends = digits.iter().take(MOST_DIGITS + 1);
            let end = ends.copied().position(|byte| byte == b'}')?;
            numbered(number(Some(&digits[..end]), 16)?, 3 + end + 1)
        }
        b'u' => {
            let unit = number(text.get(2..6), 16)?;
            if !(0xD800..0xDC00).contains(&unit) {
                return numbered(unit, 6);
            }
            let low = text.get(6..12).filter(|low| low.starts_with(b"\\u"))?;
            let low = number(low.get(2..), 16)?.checked_sub(0xDC00)?;
            numbered(0x10000 + ((unit - 0xD800) << 10) + low, 12)
        }
        _ => None,
    }
}

/// The letter that `text` starts with, as HTML writes it, and how many bytes it takes there.
fn entity(text: &[u8]) -> Option<(Vec<u8>, usize)> {
    let end = text.iter().take(12).position(|byte| *byte == b';')?;
    let name = &text[1..end];
    let code = match name {
        b"amp" => 38,
        b"lt" => 60,
        b"gt" => 62,
        b"quot" => 34,
        b"apos" => 39,
        [b'#', b'x' | b'X', digits @ ..] => number(Some(digits), 16)?,
        [b'#', digits @ ..] => number(Some(digits), 10)?,
        _ => return None,
    };
    Some((char::from_u32(code)?.to_string().into_bytes(), end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_found_however_it_is_written() {
        let secret = "p&ss/ \"ñ'<1";
        let mut known = KnownSecrets::default();
        known.add("token", secret);
        for form in [
            secret,
            "p%26ss%2F+%22%C3%B1%27%3C1",
            "p%26ss%2f%20%22%c3%b1%27%3c1",
            "p&ss/ \\\"ñ'<1",
            "p&ss\\/ \\\"\\u00f1'<1",
            "p&ss/ \\\\\\\"ñ'<1",
            "p&amp;ss/ &quot;ñ&#39;&lt;1",
            "cCZzcy8gIsOxJzwx",
            // As Go, .NET and JavaScript write it.
            r#"p\u0026ss/ \"ñ'\u003c1"#,
            r"p\u0026ss/ \u0022\u00F1\u0027\u003C1",
            r"p\x26ss\/ \x22ñ\'\x3c1",
            // As Rust and the new JavaScript do.
            r"p\u{26}ss/ \u{000022}\u{F1}\u{27}\u{3c}1",
            "p%26ss%2F%20%22%C3%B1'%3C1",
            "p&#38;ss&#x2F; &#34;&#xF1;&apos;&lt;1",
            // An address in a JSON that is a text of another one.
            r"p%26ss\\\/%20%22%C3%B1\\u0027%3C1",
        ] {
            let text = format!("a {form} b {form}");
            assert_eq!(known.out_of(&text), "a *** b ***", "{form}");
            assert_eq!(known.out_of_written(&text).1, ["token"]);
        }
        for text in [
            "nothing",
            "50%",
            "%zz &zz; \\",
            "\\ud83d",
            "\\u+123",
            "&#;",
            "\\u{",
            "\\u{}",
            "\\u{+1}",
            "\\u{d800}",
            "\\u{0000026}",
            "\\u{ñ}",
        ] {
            assert_eq!(known.out_of(text), text);
        }
    }

    #[test]
    fn a_secret_is_found_in_hexadecimal() {
        let secret = "Ab1-\u{f1}\"z";
        let mut known = KnownSecrets::default();
        known.add("token", secret);
        for form in [
            "4162312dc3b1227a",
            "4162312DC3B1227A",
            "41 62 31 2d c3 b1 22 7a",
            "41 62 31 2D  C3 B1 22 7A",
            "41:62:31:2d:c3:b1:22:7a",
            "41-62-31-2D-C3-B1-22-7A",
            "4162 312d c3b1 227a",
            "4162312d\nc3b1227a",
            "41 62 31 2d\r\n\tc3 b1 22 7a",
            // Of a JSON, where a line is a letter.
            r"41 62 31 2d\nc3 b1 22 7a",
            r"41 62 31 2d\\nc3 b1 22 7a",
            // Of an address and of a form.
            "41%2062%2031%202d%20c3%20b1%2022%207a",
            "41%3A62%3A31%3A2d%3Ac3%3Ab1%3A22%3A7a",
            // What it is as base64 has.
            "51 57 49 78 4c 63 4f 78 49 6e 6f 3d",
        ] {
            let text = format!("a: {form}; g {form}");
            assert_eq!(known.out_of(&text), "a: ***; g ***", "{form}");
            assert_eq!(known.out_of_written(&text).1, ["token"]);
            assert!(known.may_be_in(&text));
        }
        for form in [
            "0x4162312dc3b1227a",
            "0x41 0x62 0x31 0x2d 0xc3 0xb1 0x22 0x7a",
            "0X41, 0X62, 0X31, 0X2D, 0XC3, 0XB1, 0X22, 0X7A",
            "0x41,0x62,0x31,0x2d,\n  0xc3,0xb1,0x22,0x7a",
        ] {
            let told = known.out_of(&format!("[{form}]")).to_lowercase();
            assert_eq!(told, "[0x***]", "{form}");
        }
        // Inside of more, wherever each byte of it starts.
        assert_eq!(known.out_of("004162312dc3b1227aff"), "00***ff");
        assert_eq!(known.out_of("f4162312dc3b1227aff"), "f***ff");
    }

    /// Whoever looks at an answer needs what is no secret in it.
    #[test]
    fn what_is_in_hexadecimal_and_is_no_secret_stays() {
        let mut known = KnownSecrets::default();
        known.add("token", "hunter2-of-the-test");
        known.add("pin", "1234");
        known.add_written("Cookie", "lang=es; theme=dark; id=7");
        for text in [
            // Of nothing, and of `hunter2`.
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "F52FBD32B2B3B86FF88EF6C490628285F482AF15DDCB29541F94BCF526A3F6C7",
            "0f8fad5b-d9cb-469f-a165-70867728950e",
            "00:1A:2B:3C:4D:5E",
            "2001:db8:85a3::8a2e:370:7334",
            // A part of it is not one.
            "68756e74657232",
            // The digits of one, which are not its bytes.
            "3 1 3 2 3 3 3 4",
            "[31.32, 33.34]",
            "[31, 32, 33, 34]",
            "a bad cafe, faded",
            "6573 is not 6573",
            "0x",
            "0x0x31",
        ] {
            assert_eq!(known.out_of(text), text);
            assert!(!known.may_be_in(text), "{text}");
        }
    }

    /// Without what is not drawn, and with an accent apart or not, in the other ways too.
    #[test]
    fn what_is_seen_is_looked_for_in_hexadecimal_and_in_capitals() {
        let mut known = KnownSecrets::default();
        known.add("token", "caf\u{e9}-12x");
        for form in [
            "63 61 66 c3 a9 2d 31 32 78",
            "63616665CC812D313278",
            "63\u{200b}61\u{200b}66\u{200b}c3\u{200b}a9\u{200b}2d\u{200b}31\u{200b}32\u{200b}78",
            "6\u{2060}3616665cc812d31327\u{ad}8",
            r"6\u20603:61:66:c3:a9:2d:31:32:78",
            "CAF\u{c9}-12X",
            "CAFE\u{301}-12X",
            "CA\u{ad}F\u{c9}-1\u{200d}2X",
            r"CAFE\u0301-12X",
        ] {
            let text = format!("ñ {form} é");
            assert_eq!(known.out_of(&text), "ñ *** é", "{form:?}");
            assert!(known.may_be_in(&text));
        }
        // A digit with an accent is no digit, and two that are apart are no byte.
        let mut known = KnownSecrets::default();
        known.add("token", "abcj");
        for text in ["6162636\u{e1}", "6 1 6 2 6 3 6\u{200b} a", "ABC\u{134}"] {
            assert_eq!(known.out_of(text), text);
        }
        assert_eq!(known.out_of("6162636a \u{301}"), "*** \u{301}");
    }

    #[test]
    fn a_secret_is_found_in_capitals() {
        let mut known = KnownSecrets::default();
        known.add("token", "sek-9f8e7d\u{f1}");
        known.add_written("X-Key", "ana:other-Word");
        let text = "SEK-9F8E7D\u{d1}, \"SEK-9F8E7D\\u00D1\", id=OTHER-WORD, Sek-9";
        assert_eq!(known.out_of(text), "***, \"***\", id=***, Sek-9");
        assert!(known.may_be_in("https://b.test/SEK-9F8E7D%C3%91"));
        // Of what the person wrote, only what is written as it is.
        assert_eq!(known.out_of_written(text).0, text);
        // The value of a cookie does not go to another server in capitals either.
        known.add_written("Cookie", "s=9f8e7d6c5b; a=1");
        assert!(known.may_be_in("https://b.test/?s=9F8E7D6C5B"));
        assert!(!known.may_be_in("https://b.test/?s=9F8E7D6C5A"));
    }

    #[test]
    fn a_letter_that_takes_two_numbers_is_undone() {
        let mut known = KnownSecrets::default();
        known.add("a", "ab😀cd");
        assert_eq!(known.out_of(r"-ab\ud83d\uDE00cd-"), "-***-");
    }

    #[test]
    fn a_secret_is_found_as_it_is_seen() {
        for (secret, written) in [
            ("caf\u{e9}-12", "cafe\u{301}-12"),
            ("cafe\u{301}-12", "caf\u{e9}-12"),
            // The accents of a letter in another order.
            ("ab\u{1ec7}cd", "abe\u{302}\u{323}cd"),
            ("e\u{302}\u{323}bcd", "\u{ea}\u{323}bcd"),
            ("a\u{ac01}bc", "a\u{1100}\u{1161}\u{11a8}bc"),
            // Without what is not drawn, or with another.
            ("ab\u{200d}cd", "abcd"),
            ("abcd", "a\u{2060}b\u{ad}c\u{fe0f}\u{e0041}d"),
            ("ab\u{2060}cd", "ab\u{61c}cd"),
            ("abcd", "a\u{1bca0}b\u{1bca3}c\u{1d173}\u{1d17a}d"),
            ("caf\u{e9}", "cafe\u{200d}\u{301}"),
            ("a\u{0}bcd", "abcd"),
            // And written in another way too.
            ("caf\u{e9}-12", r"cafe\u0301-12"),
            ("caf\u{e9}-12", "cafe%CC%81-12"),
            ("abcd", r"ab\u{2060}cd"),
            ("abcd", "ab&#x2060;cd"),
        ] {
            let mut known = KnownSecrets::default();
            known.add("x", secret);
            assert!(known.can_be_found());
            for (text, left) in [
                (format!("ñ {written} é"), "ñ *** é"),
                (format!("{written}{written}"), "******"),
            ] {
                assert_eq!(known.out_of(&text), left, "{secret:?} {text:?}");
                assert!(known.may_be_in(&text));
            }
        }
        // It is another letter, and what is around it stays as it was.
        let mut known = KnownSecrets::default();
        known.add("x", "cafe");
        for text in ["a caf\u{e9} b", "a\u{200d}b e\u{301}", "ca\nfe", "ca\tfe"] {
            assert_eq!(known.out_of(text), text);
        }
    }

    #[test]
    fn what_is_no_text_once_undone_is_looked_at_all_the_same() {
        let mut known = KnownSecrets::default();
        known.add("x", "caf\u{e9}-12");
        assert_eq!(known.out_of("%ffcafe%CC%81-12%fe%CC"), "%ff***%fe%CC");
    }

    #[test]
    fn two_that_overlap_leave_nothing_of_either() {
        let mut known = KnownSecrets::default();
        known.add("a", "abcd12");
        known.add("b", "12zzzz");
        known.add("c", "xyxy");
        assert_eq!(known.out_of("-abcd12zzzz-xyxyxy-"), "-***-***-");
    }

    #[test]
    fn one_that_is_too_short_is_said_to_be_so() {
        let mut known = KnownSecrets::default();
        known.add_written("pin", "1");
        assert!(known.can_be_found());
        known.add("pin", "123");
        assert!(!known.can_be_found());
        // What is seen of it is as short.
        let mut known = KnownSecrets::default();
        known.add("pin", "1\u{200d}23");
        assert!(!known.can_be_found());
        assert!(known.may_be_in("it is 123"));
        assert_eq!(known.out_of("it is 123"), "it is 123");
        assert!(is_too_short("1\u{200d}23") && !is_too_short("1234"));
    }

    #[test]
    fn a_short_one_whose_accents_go_apart_is_short_all_the_same() {
        for (word, apart, text) in [
            ("sí", "si\u{301}", "así que sí"),
            ("김", "\u{1100}\u{1175}\u{11b7}", "김치 김"),
        ] {
            let mut known = KnownSecrets::default();
            known.add("x", word);
            assert!(!known.can_be_found() && is_too_short(word));
            assert!(known.may_be_in(text) && known.may_be_in(apart));
            assert_eq!(known.out_of(text), text);
            assert_eq!(known.out_of(apart), apart);
            let encoded: String = word.bytes().map(|byte| format!("%{byte:02X}")).collect();
            for written in [
                word.to_owned(),
                format!("accepts={word}"),
                format!("accepts={encoded}; a=1"),
            ] {
                let mut known = KnownSecrets::default();
                known.add_written("x", &written);
                assert!(known.can_be_found());
                assert_eq!(known.out_of(text), text, "{written}");
                assert_eq!(known.out_of_written(text).0, text, "{written}");
            }
        }
    }

    #[test]
    fn what_is_written_in_a_request_is_found_alone() {
        for (written, secret) in [
            ("Bearer hunter2", "hunter2"),
            ("\"hunter2\"", "hunter2"),
            ("a=hunter2; b=1", "hunter2"),
            ("Basic YW5hOmh1bnRlcjI=", "hunter2"),
            ("Basic YW5hOmh1bnRlcjI=", "YW5hOmh1bnRlcjI="),
            ("ana:hunter2", "hunter2"),
        ] {
            let mut known = KnownSecrets::default();
            known.add_written("x", written);
            assert_eq!(known.out_of(secret), HIDDEN, "{written}");
            assert_eq!(known.out_of("Bearer true"), "Bearer true");
        }
    }

    #[test]
    fn a_secret_that_is_only_a_part_of_a_value_is_found_alone() {
        let secret = "sek-9f8e7d6c5b";
        for written in [
            "s=ana:sek-9f8e7d6c5b",
            r#"p={"t":"sek-9f8e7d6c5b"}; a=1"#,
            "id=1234, key=sek-9f8e7d6c5b",
            // Encoded once, twice, and as a JSON that is a text.
            "p=%7B%22t%22%3A%22sek-9f8e7d6c5b%22%7D; a=1",
            "p=%257B%2522t%2522%253A%2522sek-9f8e7d6c5b%2522%257D",
            r#"p="{\"t\":\"sek-9f8e7d6c5b\"}"; a=1"#,
            "ana%3Asek-9f8e7d6c5b",
            // Of a scheme, with parameters and without.
            "ApiKey ana:sek-9f8e7d6c5b",
            "Token ana%3Asek-9f8e7d6c5b",
            r#"Custom id="ana:sek-9f8e7d6c5b", realm="x""#,
            "Custom id=1; key=sek-9f8e7d6c5b",
            // Joined by what is no mark of a list.
            "SharedAccessSignature sr=a.test%2Fd1&sig=sek-9f8e7d6c5b&se=1767225600",
            "u=ana|sek-9f8e7d6c5b",
            "u=ana%7Csek-9f8e7d6c5b; a=1",
            "ana/sek-9f8e7d6c5b",
            "ana%2Fsek-9f8e7d6c5b",
            "s=s:ana.sek-9f8e7d6c5b",
            "ana@sek-9f8e7d6c5b",
            "ana+sek-9f8e7d6c5b",
            "ana~sek-9f8e7d6c5b#1",
        ] {
            let mut known = KnownSecrets::default();
            known.add_written("x", written);
            let answer = |secret: &str| format!("{{\"received\": \"{secret}\"}}");
            assert_eq!(known.out_of(&answer(secret)), answer(HIDDEN), "{written}");
            // It changes nothing of the request that is kept.
            assert_eq!(known.out_of_written(secret).0, secret, "{written}");
        }
    }

    #[test]
    fn a_word_that_is_part_of_what_is_written_changes_nothing_of_the_request() {
        for (written, secrets, words) in [
            (
                "session=9f8e7d6c5b; user=ana1; lang=es; theme=dark",
                &["9f8e7d6c5b"][..],
                &["session", "user", "theme", "lang"][..],
            ),
            (
                "AWS4-HMAC-SHA256 Credential=AKIA1/20260101/s3, SignedHeaders=host;x-amz-date, \
                 Signature=0a1b2c3d",
                &["0a1b2c3d", "AKIA1/20260101/s3"],
                &["host", "x-amz-date", "Signature"],
            ),
            (
                "Digest username=\"mina\", uri=\"/v1/users\", response=\"6629fae4\"",
                &["6629fae4"],
                &["/v1/users", "username", "response"],
            ),
            ("s=a%2Fb%2Bc", &["a%2Fb%2Bc", "a/b+c"], &["s"]),
            // Of base64: whole, and not only what is around its own signs.
            (
                "u=ab+cd/efgh==|x",
                &["ab+cd/efgh", "ab%2Bcd%2Fefgh"],
                &["ab+cd"],
            ),
            ("Bearer {{token}}", &[], &["token", "Bearer"]),
        ] {
            let mut known = KnownSecrets::default();
            known.add_written("x", written);
            for secret in secrets {
                assert_eq!(known.out_of(secret), HIDDEN, "{written}");
                assert_eq!(known.out_of_written(secret).0, *secret, "{written}");
            }
            for word in words {
                assert_eq!(known.out_of(word), *word, "{written}");
            }
            assert_eq!(known.out_of_written("theme=dark").0, "theme=dark");
        }
        let mut known = KnownSecrets::default();
        known.add_written("x", "Bearer aHVudGVyMg==");
        assert_eq!(known.out_of_written("a aHVudGVyMg==").0, "a ***==");
    }
}
