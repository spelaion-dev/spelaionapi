//! The secrets that a send had, to take them out of what came back before it is kept: a server can
//! answer with what it was sent. Kept apart so that a change here needs a person
//! (`.github/CODEOWNERS`).

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use aho_corasick::{AhoCorasick, AhoCorasickKind};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};

use crate::collections::around_variables;
use crate::secrets::{Found, in_order, is_scheme, replaced};

/// Shorter than this it is anywhere by chance, and where it was would say it.
pub(crate) const SHORTEST: usize = 4;

/// What a server gives and is longer than this is looked for whole, and not each of its words.
const LONG: usize = 256;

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

/// What the end can leave of a letter that is written as others, in bytes: a few times inside
/// something else, as in `%255Cu00`.
const HALF_LETTER: usize = 64;

/// How much of the start of a text goes in the search, in bytes. The rest of a longer one is looked
/// at where its start is: a search takes many times what it has in it.
const START: usize = 64;

/// In how many places what may be one is looked at. Only a text that is made for it has more, with
/// the same letters again and again in it and in a cookie.
pub(crate) const MOST_PLACES: usize = 10_000_000;

/// How much of a long one is compared in the time of looking at one place more, in bytes.
const AT_ONCE: usize = 1024;

/// Secrets, by the name that each one is told by, in the ways that are not undone to look for
/// them. It has no `Debug`.
type Forms = BTreeSet<(String, String)>;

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
    /// Whether the path that is asked for has one that cannot be found there.
    is_in_path: bool,
    /// All of them, to look for them at once. Made when one is looked for, and not there again
    /// once another one is added.
    search: OnceLock<Arc<Search>>,
}

/// Which of the texts of a `KnownSecrets` one is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Whole,
    Part,
    Short,
    Value,
}

/// Every text that is looked for, in one search: what came back is read once, however many they
/// are. It has no `Debug`.
struct Search {
    /// The start of each one. `None`: they do not fit.
    starts: Option<AhoCorasick>,
    /// The ones that they start, in the same order.
    texts: Vec<Sought>,
}

struct Sought {
    kind: Kind,
    /// What it is told by.
    name: String,
    start: Start,
    /// What goes after its start.
    rest: Vec<u8>,
}

impl KnownSecrets {
    /// One that is known to be a secret, called `name`.
    pub fn add(&mut self, name: &str, secret: &str) {
        self.search.take();
        for secret in [secret, secret.trim()] {
            for secret in with_each_line_end(secret) {
                if !secret.is_empty() && secret.len() < SHORTEST {
                    each_form(&mut self.short, name, &secret);
                }
            }
            add_forms(&mut self.whole, name, secret);
        }
    }

    /// One that was written in a request, with what is around it there: a scheme, its quotes, the
    /// names of a cookie. What is found by a name can be a word that says nothing.
    pub fn add_written(&mut self, name: &str, written: &str) {
        self.search.take();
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

    /// The same, of one that has a word in the place of each variable, which `worth` changes for what
    /// it is worth. That goes whole, whatever signs it has: only what is around it is read.
    pub fn add_written_with(&mut self, written: &str, worth: impl Fn(&str) -> String) {
        self.search.take();
        let mut words = Self::default();
        words.add_written("", written);
        for (to, from) in [
            (&mut self.whole, words.whole),
            (&mut self.parts, words.parts),
            (&mut self.values, words.values),
        ] {
            for (name, form) in from {
                let now = worth(&form);
                if now == form {
                    to.insert((name, form));
                    continue;
                }
                each_undone(&now, |written| {
                    if let Ok(text) = std::str::from_utf8(&written.bytes) {
                        add_word(to, &name, text.trim());
                    }
                });
            }
        }
    }

    /// The password of who goes somewhere with a user, alone and as both are written together.
    pub fn add_basic(&mut self, user: &str, password: &str) {
        self.add("", password);
        let pair = STANDARD.encode(format!("{user}:{password}"));
        self.add_written("", &format!("Basic {pair}"));
    }

    /// One that a server gave, as a cookie or the code of a redirect: whole, and each of its words.
    /// It can give one that any text has, as `code`, `https` or its own name, and those stay: the
    /// ones that are short, the words with no number, and what `is_said` finds.
    pub fn add_given(&mut self, given: &str, is_said: impl Fn(&str) -> bool) {
        self.search.take();
        let has_number = |word: &str| word.bytes().any(|byte| byte.is_ascii_digit());
        let has_letter = |word: &str| word.bytes().any(|byte| byte.is_ascii_alphabetic());
        each_undone(given, |written| {
            let Ok(text) = std::str::from_utf8(&written.bytes) else {
                return;
            };
            let whole = text.trim_matches(is_around);
            let is_one = whole.len() >= 8 || (whole.len() >= 6 && has_number(whole));
            if is_one && !is_said(whole) {
                add_word(&mut self.whole, "", whole);
            }
            if given.len() > LONG {
                return;
            }
            for word in text.split(is_around).chain(text.split(may_join)) {
                let is_one =
                    word.len() >= 20 || (word.len() >= 8 && has_number(word) && has_letter(word));
                if is_one && !is_said(word) {
                    add_word(&mut self.parts, "", word);
                }
            }
        });
    }

    /// The path that is asked for has one, and it is too short, or too common, to be found: none of
    /// the path can be told.
    pub fn hide_path(&mut self) {
        self.is_in_path = true;
    }

    pub fn hides_path(&self) -> bool {
        self.is_in_path
    }

    /// Whether nothing of `text` would be told.
    pub fn is_all_of(&self, text: &str) -> bool {
        let found = self.found_in(text, &[Kind::Whole, Kind::Part]);
        matches!(&found[..], [Found { at, .. }] if *at == (0..text.len()))
    }

    /// Whether every one can be found: one that is too short cannot, and then nothing that came
    /// back is kept.
    pub fn can_be_found(&self) -> bool {
        self.short.is_empty()
    }

    /// `text`, which came back alone, without them.
    pub fn out_of(&self, text: &str) -> String {
        self.out_of_one(text, false, &mut MOST_PLACES.clone())
    }

    /// The same of one of many texts, without the ones of [`Self::places_in`].
    pub fn out_of_one(&self, text: &str, is_cut: bool, left: &mut usize) -> String {
        replaced(text, &self.places_in(text, is_cut, left), HIDDEN)
    }

    /// Where `text`, one of the many that went or came, has them. When it `is_cut` it is only the
    /// start of what there was, and what its end leaves of one is found too: the rest, which it
    /// would be known by, is not there. What may be one is looked at in no more places of all of
    /// the texts than there are `left`, and with none left all of a text is one.
    pub fn places_in(&self, text: &str, is_cut: bool, left: &mut usize) -> Vec<Found> {
        self.found_within(text, &[Kind::Whole, Kind::Part], is_cut, left)
    }

    /// How many texts are looked for.
    pub fn len(&self) -> usize {
        self.whole.len() + self.parts.len()
    }

    /// All of them in lower case, to look for them in the names of headers: by the network those
    /// are not written as they were. hyper changes their capitals, and so may a server.
    pub fn in_lower(&self) -> BTreeSet<String> {
        let all = self.whole.iter().chain(&self.parts);
        all.map(|(_, form)| form.to_ascii_lowercase()).collect()
    }

    /// Whether `text`, which would go to another server, has one: also one that is short, or the
    /// whole value of a cookie. It can be there by chance, and then what would go does not.
    pub fn may_be_in(&self, text: &str) -> bool {
        let all = [Kind::Whole, Kind::Short, Kind::Value];
        !self.found_in(text, &all).is_empty()
    }

    /// `text`, which the person wrote, without the whole ones, and the names of the ones that it
    /// had. The words that are only a part of one stay: without them it would ask for something
    /// else.
    pub fn out_of_written(&self, text: &str) -> (String, Vec<String>) {
        let found = self.found_in(text, &[Kind::Whole]);
        let mut names: Vec<String> = Vec::new();
        for Found { name, .. } in &found {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        (replaced(text, &found, HIDDEN), names)
    }

    /// Where `text` has one of any of these `kinds`, however it is written there: what is written in
    /// another way is undone, whoever wrote it, and looked for in that.
    fn found_in(&self, text: &str, kinds: &[Kind]) -> Vec<Found> {
        let mut left = MOST_PLACES;
        self.found_within(text, kinds, false, &mut left)
    }

    fn found_within(
        &self,
        text: &str,
        kinds: &[Kind],
        is_cut: bool,
        left: &mut usize,
    ) -> Vec<Found> {
        let search = self.search.get_or_init(|| Arc::new(Search::of(self)));
        let mut found = Vec::new();
        each_undone(text, |written| {
            found.extend(search.found_in(written, kinds, is_cut, left));
        });
        if *left == 0 {
            // Not all of it was looked at: any place may have one.
            return vec![found_at("", 0..text.len())];
        }
        in_order(found)
    }
}

impl Search {
    fn of(known: &KnownSecrets) -> Self {
        let mut starts = Vec::new();
        let mut texts = Vec::new();
        for (kind, forms) in [
            (Kind::Whole, &known.whole),
            (Kind::Part, &known.parts),
            (Kind::Short, &known.short),
            (Kind::Value, &known.values),
        ] {
            for (name, form) in forms {
                let (start, rest) = form.as_bytes().split_at(form.len().min(START));
                starts.push(start);
                texts.push(Sought {
                    kind,
                    name: name.clone(),
                    start: Start::of(start.to_vec()),
                    rest: rest.to_vec(),
                });
            }
        }
        let starts = AhoCorasick::builder()
            // The quickest one has a place for every letter after each one, which is too much.
            .kind(Some(AhoCorasickKind::ContiguousNFA))
            .build(starts)
            .ok();
        Self { starts, texts }
    }

    /// Looks in no more places than there are `left`: with none left, some were not looked at.
    fn found_in(
        &self,
        written: &Written,
        kinds: &[Kind],
        is_cut: bool,
        left: &mut usize,
    ) -> Vec<Found> {
        let Some(starts) = &self.starts else {
            *left = 0;
            return Vec::new();
        };
        let mut found: Vec<Found> = Vec::new();
        let is_sought = |one: &&Sought| kinds.contains(&one.kind);
        if is_cut {
            // The end can leave less than the start that the search has.
            for one in self.texts.iter().filter(is_sought) {
                *left = left.saturating_sub(1);
                if let Some(at) = written.cut_from(&one.start) {
                    found.push(found_at(&one.name, at));
                }
            }
            found = in_order(found);
        }
        // One can start inside another.
        for one in starts.find_overlapping_iter(&written.bytes) {
            let sought = &self.texts[one.pattern()];
            let Sought { name, rest, .. } = sought;
            let after = &written.bytes[one.end()..];
            *left = left.saturating_sub(1 + rest.len().min(after.len()) / AT_ONCE);
            if *left == 0 {
                break;
            }
            if !is_sought(&sought) {
                continue;
            }
            let end = if after.starts_with(rest) {
                one.end() + rest.len()
            } else if is_cut && written.cuts(one.end(), rest) {
                written.bytes.len()
            } else {
                continue;
            };
            let at = written.at[one.start()].start..written.at[end - 1].end;
            // The ones that end where another does are in it.
            let is_in = |other: &Found| other.at.start <= at.start && at.end <= other.at.end;
            if !found.last().is_some_and(is_in) {
                found.push(found_at(name, at));
            }
        }
        in_order(found)
    }
}

fn found_at(name: &str, at: Range<usize>) -> Found {
    Found {
        name: name.to_owned(),
        at,
        is_around: false,
    }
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

fn add_forms(to: &mut Forms, name: &str, secret: &str) {
    for secret in with_each_line_end(secret) {
        if secret.len() >= SHORTEST {
            each_form(to, name, &secret);
        }
    }
}

/// `text`, and with the line ends that it can have on its way: a body is sent with LF, and whoever
/// gets it can write CRLF.
fn with_each_line_end(text: &str) -> Vec<Cow<'_, str>> {
    let mut all = vec![Cow::Borrowed(text)];
    if text.contains('\n') {
        let lf = text.replace("\r\n", "\n");
        all.push(lf.replace('\n', "\r\n").into());
        all.push(lf.into());
    }
    all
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
        to.insert((name.to_owned(), form));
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

/// Whether a letter that is written as others may start with it.
fn is_mark(byte: &u8) -> bool {
    matches!(byte, b'\\' | b'%' | b'&')
}

/// How a text that is looked for starts.
struct Start {
    text: Vec<u8>,
    /// For each length of it, how much of its end is its start too: where to go on from when the
    /// next letter is another one.
    again: Vec<usize>,
}

impl Start {
    fn of(text: Vec<u8>) -> Self {
        let mut start = Self {
            again: vec![0; text.len()],
            text,
        };
        let mut len = 0;
        for at in 1..start.text.len() {
            len = start.after(len, start.text[at]);
            start.again[at] = len;
        }
        start
    }

    /// How much of it there is once `byte` comes after `len` bytes of it.
    fn after(&self, mut len: usize, byte: u8) -> usize {
        while len > 0 && self.text.get(len) != Some(&byte) {
            len = self.again[len - 1];
        }
        len + usize::from(self.text.get(len) == Some(&byte))
    }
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

    /// Where what the end can leave of a letter that is written as others starts.
    fn half(&self) -> usize {
        self.bytes.len().saturating_sub(HALF_LETTER)
    }

    /// Whether what there is `from` there up to the end, or up to a letter that is written as others
    /// and that the end cuts, is how `rest` starts.
    fn cuts(&self, from: usize, rest: &[u8]) -> bool {
        let sure = self.half().max(from);
        let Some(rest) = rest.strip_prefix(&self.bytes[from..sure]) else {
            return false;
        };
        let end = &self.bytes[sure..];
        let same = end.iter().zip(rest).take_while(|(a, b)| a == b).count();
        same == end.len() || end[..=same].iter().any(is_mark)
    }

    /// Where the first part of `form` is that goes up to the same.
    fn cut_from(&self, form: &Start) -> Option<Range<usize>> {
        let half = self.half();
        let from = half.saturating_sub(form.text.len());
        let mut starts = Vec::new();
        let mut len = 0;
        for (at, byte) in self.bytes.iter().enumerate().skip(from) {
            if len > 0 && at >= half && is_mark(byte) {
                starts.push(at - len);
            }
            len = form.after(len, *byte);
        }
        if len > 0 {
            starts.push(self.bytes.len() - len);
        }
        let first = starts.into_iter().min()?;
        Some(self.at[first].start..self.at.last()?.end)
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
    use url::form_urlencoded;

    use super::*;

    impl KnownSecrets {
        fn out_of_start(&self, text: &str) -> String {
            self.out_of_one(text, true, &mut MOST_PLACES.clone())
        }
    }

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
    fn a_letter_that_takes_two_numbers_is_undone() {
        let mut known = KnownSecrets::default();
        known.add("a", "ab😀cd");
        assert_eq!(known.out_of(r"-ab\ud83d\uDE00cd-"), "-***-");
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

    /// What a variable is worth goes whole, whatever signs it has, and what it has in it is not
    /// taken apart: the names of a JSON are in any text.
    #[test]
    fn what_a_variable_is_worth_is_one_word_of_what_is_written() {
        let text = r#"{"user": "ana1", "scope": "a/b"}"#;
        let worth = |written: &str| {
            written
                .replace("zz0zz", "s3c&r/et=?")
                .replace("zz1zz", text)
                .replace("zz2zz", " s3c%2Fr\\/et\n")
        };
        for (written, secrets, words) in [
            (
                "postgres:zz0zz",
                &["s3c&r/et=?", "s3c%26r%2Fet%3D%3F", "postgres:s3c&r/et=?"][..],
                &["s3c", "r/et"][..],
            ),
            ("a=prezz0zz; b=1", &["pres3c&r/et=?"], &["s3c&r/et=?"]),
            ("zz0zz:hunter2", &["s3c&r/et=?", "hunter2"], &["r/et"]),
            ("Bearer zz0zz", &["s3c&r/et=?"], &["Bearer"]),
            (
                "a:zz2zz",
                &["s3c%2Fr\\/et", "s3c/r\\/et", "s3c%2Fr/et"],
                &["s3c", "r"],
            ),
            ("zz1zz", &[text], &["user", "scope", "ana1"]),
        ] {
            let mut known = KnownSecrets::default();
            known.add_written_with(written, worth);
            for secret in secrets {
                assert_eq!(known.out_of(secret), HIDDEN, "{written}");
            }
            assert_eq!(known.out_of(&STANDARD.encode(secrets[0])), HIDDEN);
            for word in words {
                assert_eq!(known.out_of(word), *word, "{written}");
            }
            // Of what the person wrote only all of it is taken out.
            assert_eq!(known.out_of_written("postgres://a").0, "postgres://a");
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
    fn of_what_a_server_gives_the_words_of_any_text_stay() {
        let long = "ana01234 ".repeat(40).trim().to_owned();
        for (given, secrets, words) in [
            (
                "https%3A%2F%2Fapp.a.test%2Fcallback%3Fs%3Dana0123456",
                &["ana0123456", "https://app.a.test/callback?s=ana0123456"][..],
                &["https", "app.a.test", "callback"][..],
            ),
            ("\"abcdefgh\"", &["abcdefgh"], &[]),
            ("ana:sek-9f8e7d6c5b", &["sek-9f8e7d6c5b"], &["ana"]),
            ("123456", &["123456"], &[]),
            ("code", &[], &["code"]),
            ("2026", &[], &["2026"]),
            ("www.a.test", &[], &["www.a.test"]),
            // One that is long is looked for whole.
            (&*long, &[&*long], &["ana01234"]),
        ] {
            let mut known = KnownSecrets::default();
            known.add_given(given, |word| "https://www.a.test:80".contains(word));
            for secret in secrets {
                assert_eq!(known.out_of(secret), HIDDEN, "{given}");
            }
            for word in words {
                assert_eq!(known.out_of(word), *word, "{given}");
            }
            assert!(known.can_be_found());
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

    /// Its line ends are other ones once it is sent, and the server's are any.
    #[test]
    fn one_of_several_lines_is_found_with_any_line_ends() {
        for secret in ["one\r\ntwo\r\n", "one\ntwo", "\r\none\r\ntwo"] {
            let mut known = KnownSecrets::default();
            known.add("x", secret);
            let mut written = KnownSecrets::default();
            written.add_written("x", &format!("Bearer {}", secret.trim()));
            for said in [
                "one\ntwo",
                "one\r\ntwo",
                "one\\ntwo",
                "one%0D%0Atwo",
                "b25lCnR3bw==",
                "b25lDQp0d28=",
            ] {
                for known in [&known, &written] {
                    assert_eq!(
                        known.out_of(&format!("a {said} b")),
                        "a *** b",
                        "{secret:?}"
                    );
                }
            }
        }
        // It is as short as the shortest way to write it.
        let mut known = KnownSecrets::default();
        known.add("x", "a\r\nb");
        assert!(!known.can_be_found());
    }

    /// Wherever the end cuts it, also in the middle of a letter.
    #[test]
    fn of_one_that_the_end_cuts_nothing_stays() {
        type Write = fn(char) -> String;
        let percent: Write = |c| {
            let mut bytes = [0; 4];
            let bytes = c.encode_utf8(&mut bytes).bytes();
            bytes.map(|byte| format!("%{byte:02x}")).collect()
        };
        let ways: [Write; 9] = [
            |c| c.to_string(),
            percent,
            |c| format!("\\u{{{:x}}}", u32::from(c)),
            |c| format!("%255Cu%257B{:06X}%257D", u32::from(c)),
            |c| format!("\\u{:04x}", u32::from(c)),
            |c| format!("\\\\u{:04X}", u32::from(c)),
            |c| format!("&#{};", u32::from(c)),
            |c| format!("&amp;#x{:08x};", u32::from(c)),
            |c| format!("%255Cu%2530%2530{:02x}", u32::from(c)),
        ];
        let secret = "abacabadé\"&%\\\r\nabacabadé\"&%\\last";
        for (at, way) in ways.into_iter().enumerate() {
            // The last one writes only some letters.
            let secret = if at < 8 { secret } else { "abacabadabacabae" };
            let mut known = KnownSecrets::default();
            known.add("x", secret);
            let said: String = secret.chars().map(way).collect();
            let whole = format!("before {said}");
            assert_eq!(known.out_of(&whole), "before ***", "{at}");
            let first = "before ".len() + way(secret.chars().next().unwrap()).len();
            for end in (first..whole.len()).filter(|end| whole.is_char_boundary(*end)) {
                let text = &whole[..end];
                assert_eq!(known.out_of_start(text), "before ***", "{at}: {text}");
            }
        }
        let mut known = KnownSecrets::default();
        known.add("x", "abacabad");
        let encoded = STANDARD.encode("abacabad");
        for end in 1..encoded.len() {
            assert_eq!(known.out_of_start(&encoded[..end]), HIDDEN);
        }
        // It starts again inside what seemed to be one.
        assert_eq!(known.out_of_start("so abacabac"), "so abac***");
        // What only starts as one stays, and so does what the end does not cut.
        assert_eq!(known.out_of_start("abac, abacus"), "abac, abacus");
        assert_eq!(known.out_of("it is abaca"), "it is abaca");
        // Also of one that is only a part of what was written.
        known.add_written("x", "ana:s3cret-of-ana");
        assert_eq!(known.out_of_start("say s3cret-o"), "say ***");
        // Of a long one, all that there is has to be of it.
        let long: String = (0..60).map(|at| format!("k{at:03}")).collect();
        known.add("x", &long);
        assert_eq!(known.out_of_start(&long[..231]), HIDDEN);
        let other = format!("{}{}{}", &long[..64], "-".repeat(100), &long[164..231]);
        assert_eq!(known.out_of_start(&other), other);
    }

    /// Every place where one is, found without a search: one text after another, each one in all
    /// that came.
    fn one_by_one(known: &KnownSecrets, text: &str, kinds: &[Kind]) -> Vec<Found> {
        let all = [
            (Kind::Whole, &known.whole),
            (Kind::Part, &known.parts),
            (Kind::Short, &known.short),
            (Kind::Value, &known.values),
        ];
        let mut found = Vec::new();
        each_undone(text, |Written { bytes, at }| {
            for (_, forms) in all.iter().filter(|(kind, _)| kinds.contains(kind)) {
                for (name, form) in *forms {
                    let form = form.as_bytes();
                    for start in memchr::memchr_iter(form[0], bytes) {
                        if bytes[start..].starts_with(form) {
                            let end = at[start + form.len() - 1].end;
                            found.push(found_at(name, at[start].start..end));
                        }
                    }
                }
            }
        });
        found
    }

    /// Numbers that are always the same.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, most: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            usize::try_from(self.0 % most as u64).unwrap()
        }

        /// Of a few pieces, so that one starts, ends or is inside another very often.
        fn text(&mut self, most: usize) -> String {
            const PIECES: [&str; 21] = [
                "a", "b", "ab", "ba", "1", "=", ";", " ", ":", "/", "+", "\"", "\\", "%", "&",
                "%61", "\\u0061", "\\u{62}", "&#98;", "&amp;", "ñ",
            ];
            let many = 1 + self.below(most);
            (0..many)
                .map(|_| PIECES[self.below(PIECES.len())])
                .collect()
        }
    }

    #[test]
    fn the_same_is_found_at_once_as_one_by_one() {
        let mut dice = Dice(88_172_645_463_325_252);
        let (mut places, mut long) = (0, 0);
        for round in 0..300 {
            let mut known = KnownSecrets::default();
            let mut secrets = Vec::new();
            for at in 0..=dice.below(5) {
                // Some go past their start.
                let most = if dice.below(4) == 0 { 120 } else { 8 };
                let secret = dice.text(most);
                match dice.below(3) {
                    0 => known.add(&format!("n{at}"), &secret),
                    1 => known.add_written(&format!("n{at}"), &secret),
                    _ => known.add_given(&secret, |word| word == "ab"),
                }
                secrets.push(secret);
            }
            let mut text = String::new();
            for _ in 0..dice.below(12) {
                let secret = &secrets[dice.below(secrets.len())];
                // Of one that is not all there, only what is another one goes.
                let cut = secret.chars().count().saturating_sub(dice.below(3));
                match dice.below(5) {
                    0 => text.push_str(secret),
                    1 => text.extend(secret.chars().take(cut)),
                    2 => text.extend(form_urlencoded::byte_serialize(secret.as_bytes())),
                    3 => text.push_str(&STANDARD.encode(secret)),
                    _ => text.push_str(&dice.text(6)),
                }
            }
            for kinds in [
                &[Kind::Whole, Kind::Part][..],
                &[Kind::Whole, Kind::Short, Kind::Value],
                &[Kind::Whole],
            ] {
                let found = known.found_in(&text, kinds);
                let each = one_by_one(&known, &text, kinds);
                for Found { name, at, .. } in &found {
                    let mut starts = each.iter().filter(|one| one.at.start == at.start);
                    assert!(starts.any(|one| one.name == *name), "{round}: {name}");
                    places += 1;
                    long += usize::from(at.len() > START);
                }
                let at =
                    |found: Vec<Found>| -> Vec<_> { found.into_iter().map(|one| one.at).collect() };
                assert_eq!(at(found), at(in_order(each)), "{round}: {text}");
            }
        }
        assert!(places > 1_000 && long > 50, "{places} places, {long} long");
    }

    #[test]
    fn a_long_one_is_looked_for_to_its_end() {
        for len in [START - 1, START, START + 1, 5_000] {
            let secret: String = ('a'..='z').cycle().take(len).collect();
            let mut known = KnownSecrets::default();
            known.add("x", &secret);
            assert_eq!(known.out_of(&format!("1{secret}1")), "1***1", "{len}");
            let other = format!("1{}1", &secret[..len - 1]);
            assert_eq!(known.out_of(&other), other, "{len}");
        }
    }

    #[test]
    fn one_that_is_known_after_looking_is_found_too() {
        type Add = fn(&mut KnownSecrets);
        let adds: [Add; 3] = [
            |known| known.add("x", "hunter2-1"),
            |known| known.add_written("x", "Bearer hunter2-1"),
            |known| known.add_given("hunter2-1", |_| false),
        ];
        for add in adds {
            let mut known = KnownSecrets::default();
            known.add("x", "another");
            assert_eq!(known.out_of("a hunter2-1"), "a hunter2-1");
            // A copy of one that has looked is not the same one.
            let mut copy = known.clone();
            add(&mut copy);
            assert_eq!(copy.out_of("a hunter2-1"), "a ***");
            assert_eq!(known.out_of("a hunter2-1"), "a hunter2-1");
        }
    }

    #[test]
    fn with_no_places_left_every_text_is_hidden_whole() {
        let mut known = KnownSecrets::default();
        known.add("x", "hunter2");
        let mut left = 3;
        let mut out = |text: &str| {
            let found = known.places_in(text, false, &mut left);
            replaced(text, &found, HIDDEN)
        };
        assert_eq!(out("a hunter2"), "a ***");
        assert_eq!(out("hunter2 and hunter2"), HIDDEN);
        assert_eq!(out("no more"), HIDDEN);
    }

    /// Each word of the cookie is the start of the next one, and the text is all of them in every
    /// place, written in every way.
    #[test]
    fn a_text_that_is_made_to_take_long_is_hidden_whole() {
        let mut known = KnownSecrets::default();
        let words: Vec<String> = (4..300).map(|len| "a".repeat(len)).collect();
        known.add_written("", &format!("c={}", words.join(":")));
        let line = format!(
            "{} \\\\\\\\n %252525 &amp;amp;amp; end\n",
            "a".repeat(2_000)
        );
        let start = std::time::Instant::now();
        assert_eq!(known.out_of(&line.repeat(30)), HIDDEN);
        assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
        // One that is not hides only what it has to.
        assert_eq!(known.out_of("an end: aaaaa."), "an end: ***.");
    }

    #[test]
    fn with_no_search_all_is_hidden() {
        let (starts, texts) = (None, Vec::new());
        let known = KnownSecrets {
            search: OnceLock::from(Arc::new(Search { starts, texts })),
            ..KnownSecrets::default()
        };
        assert_eq!(known.out_of("a word"), HIDDEN);
        assert!(known.may_be_in("a word"));
    }
}
