//! What may be secret inside something that may be secret: a JSON that is a text of another one, an
//! address with two credentials in a line of a log. Whoever shows one again says that one is no
//! secret, and nothing of the others in it. A change here needs a person too, by its name
//! (`.github/CODEOWNERS`).

use std::cmp::Reverse;
use std::ops::Range;

use crate::known_secrets::{Undoing, Written};
use crate::secrets::{DEEPEST, Found, end_of_string, is_scheme, places_in_body, places_in_value};

/// What an XML has around a text, and is not of it.
const MARKS: [&str; 4] = ["<![CDATA[", "]]>", "<!--", "-->"];

/// A place where something may be secret, with the ones that are in it. All are places of the text
/// that was first looked at.
pub(super) struct Inner {
    /// What it is called: more than one when all that is secret in it are the ones inside. One that
    /// is empty has no name.
    pub names: Vec<String>,
    pub at: Range<usize>,
    /// The same without its quotes, nor the scheme before a credential.
    core: Range<usize>,
    /// It is no secret itself, but a text that has some.
    is_around: bool,
    /// Apart from one another, and in order.
    pub inside: Vec<Inner>,
}

/// What may be secret in `text`, by the rules of the history, and in `others`. Each place is once.
pub(super) fn secrets_in(text: &str, others: Vec<Found>) -> Vec<Inner> {
    let mut all = arranged(&[Written::of(text)], places_in_body, 0);
    for other in others {
        put(&mut all, Inner::alone(other.name, other.at));
    }
    all.into_iter().map(Inner::named).collect()
}

/// What `places` finds in `readings`, the ways to read one text, which is inside `depth` others.
/// What is inside is looked for once: in the outermost ones, which have nothing in common.
fn arranged(readings: &[Written], places: impl Fn(&str) -> Vec<Found>, depth: usize) -> Vec<Inner> {
    let mut all = Vec::new();
    for reading in readings {
        // What is undone may be no text.
        let Some(says) = reading.text() else { continue };
        let found = places(says).into_iter().filter(|one| !one.at.is_empty());
        // The same again: its text is this one.
        let found = found.filter(|one| depth == 0 || !is_all_of(says, &one.at));
        all.extend(found.map(|one| (reading.place(one.at.clone()), reading, one)));
    }
    all.sort_by_key(|(at, ..)| (at.start, Reverse(at.end)));
    // Two rules may find the same one, and only one of them say what it is called.
    all.dedup_by(|(at, _, one), (last_at, _, last)| {
        let is_same = at == last_at;
        if is_same && last.name.is_empty() {
            last.name = std::mem::take(&mut one.name);
        }
        is_same
    });
    let mut apart: Vec<Inner> = Vec::new();
    for (at, reading, found) in all {
        match apart.last_mut() {
            Some(last) if at.start < last.at.end => put(&mut apart, Inner::alone(found.name, at)),
            Some(_) | None => apart.push(Inner::of(reading, found, depth)),
        }
    }
    apart
}

impl Inner {
    fn alone(name: String, at: Range<usize>) -> Self {
        Self {
            names: vec![name],
            core: at.clone(),
            at,
            is_around: false,
            inside: Vec::new(),
        }
    }

    /// `found`, which is in `written`, with what it has inside. `written` is inside `depth` others.
    fn of(written: &Written, found: Found, depth: usize) -> Self {
        let at = written.place(found.at.clone());
        let (content, is_string) = content_of(written.part(found.at));
        let core = content.whole().unwrap_or_else(|| at.clone());
        let inside = if depth < DEEPEST {
            let more = [Undoing::Backslash, Undoing::Percent, Undoing::Html];
            // What a string says was undone already.
            let more = more.iter().skip(usize::from(is_string));
            let mut readings: Vec<_> = more.filter_map(|how| content.undone(*how)).collect();
            readings.insert(0, content);
            arranged(&readings, places_in_any, depth + 1)
        } else {
            Vec::new()
        };
        Self {
            names: vec![found.name],
            // Inside a string, the quotes of another one stay.
            at: if depth > 0 && is_string {
                core.clone()
            } else {
                at
            },
            core,
            is_around: found.is_around,
            inside,
        }
    }

    /// What is only around others is called as they are. With one alone, to show it is to show
    /// that one.
    fn named(mut self) -> Self {
        self.inside = self.inside.into_iter().map(Self::named).collect();
        // An XML does not say which ones are.
        let is_named_by_one = |one: &Self| one.names.iter().any(|name| self.names.contains(name));
        if !self.is_around && !self.inside.iter().any(is_named_by_one) {
            return self;
        }
        match self.inside.len() {
            0 => {}
            1 => {
                for only in std::mem::take(&mut self.inside) {
                    self.names = only.names;
                    self.inside = only.inside;
                }
            }
            _ => {
                self.names.clear();
                for name in self.inside.iter().flat_map(|one| &one.names) {
                    if !self.names.contains(name) {
                        self.names.push(name.clone());
                    }
                }
            }
        }
        self
    }

    /// Whether `other`, which is in the same place or in a part of it, is the same secret.
    fn is_same(&self, other: &Self) -> bool {
        other.core.start <= self.core.start && other.core.end >= self.core.end
    }
}

/// Puts `one` where it goes among `all`: inside the one that has it, or around the ones that it
/// has. What it has in common with another one is inside that one, and the rest is apart.
fn put(all: &mut Vec<Inner>, mut one: Inner) {
    let is_apart = |other: &Inner| other.at.end <= one.at.start || other.at.start >= one.at.end;
    let Some(n) = all.iter().position(|other| !is_apart(other)) else {
        let n = all.partition_point(|other| other.at.start < one.at.start);
        all.insert(n, one);
        return;
    };
    let other = &mut all[n];
    if other.at.start <= one.at.start && other.at.end >= one.at.end {
        if other.is_same(&one) {
            for inner in one.inside {
                put(&mut other.inside, inner);
            }
        } else {
            put(&mut other.inside, one);
        }
        return;
    }
    if one.at.start <= other.at.start && one.at.end >= other.at.end {
        let other = all.remove(n);
        if one.is_same(&other) {
            for inner in other.inside {
                put(&mut one.inside, inner);
            }
        } else {
            put(&mut one.inside, other);
        }
        return put(all, one);
    }
    let (shared, rest) = if one.at.start < other.at.start {
        (other.at.start..one.at.end, one.at.start..other.at.start)
    } else {
        (one.at.start..other.at.end, other.at.end..one.at.end)
    };
    let name = one.names.join(", ");
    put(&mut other.inside, Inner::alone(name.clone(), shared));
    put(all, Inner::alone(name, rest));
}

/// What may be secret in a text that was a value: it can be a line of a log, or an address.
fn places_in_any(text: &str) -> Vec<Found> {
    let mut found = places_in_body(text);
    // It takes the whole value when anything in it has the shape of a secret, and it was found.
    found.extend(places_in_value("", text));
    found
}

/// What `part` says, without what it has around: spaces, the marks of an XML, the scheme before a
/// credential and the quotes of a string. And whether it was one.
fn content_of(part: Written) -> (Written, bool) {
    let mut content = part;
    let mut is_string = false;
    // A string may say another one, and nothing else.
    for _ in 0..DEEPEST {
        for mark in MARKS {
            content = content.without(mark);
        }
        let Some(says) = content.text() else { break };
        let core = without_scheme(says);
        let Some(inner) = in_quotes(&says[core.clone()]) else {
            content = content.part(core);
            break;
        };
        let inner = content.part(core.start + inner.start..core.start + inner.end);
        content = inner.undone(Undoing::Backslash).unwrap_or(inner);
        is_string = true;
    }
    (content, is_string)
}

/// Where `says` is without the spaces around it, nor the scheme before a credential.
fn without_scheme(says: &str) -> Range<usize> {
    let mut start = says.len() - says.trim_start().len();
    let end = says.trim_end().len().max(start);
    if let Some((scheme, _)) = says[start..end].split_once(' ')
        && is_scheme(scheme)
    {
        start += scheme.len() + 1;
    }
    start..end
}

/// Where `text`, when it is a string, has what is in its quotes. A text that was cut may not have
/// the last one.
fn in_quotes(text: &str) -> Option<Range<usize>> {
    let bytes = text.as_bytes();
    let quote = bytes.first().filter(|byte| b"\"'".contains(byte))?;
    if bytes.len() > 1 && bytes.last() == Some(quote) {
        return Some(1..bytes.len() - 1);
    }
    end_of_string(bytes, 0).is_none().then_some(1..bytes.len())
}

/// Whether `at` is all that `says` has, but for its quotes and the scheme before it.
fn is_all_of(says: &str, at: &Range<usize>) -> bool {
    let is_around = |c: char| c.is_whitespace() || c == '"' || c == '\'';
    let before = says[..at.start].trim_matches(is_around);
    let after = says[at.end..].trim_matches(is_around);
    after.is_empty() && (before.is_empty() || is_scheme(before))
}
