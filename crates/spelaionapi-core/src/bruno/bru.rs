//! A file `.bru`: blocks with a name, each with pairs, with a text or with a list. A block ends
//! in a line that starts with what closes it: what is inside has spaces before.

use std::collections::BTreeMap;

pub(super) struct Block {
    pub name: String,
    pub says: Says,
}

pub(super) enum Says {
    Pairs(Vec<Pair>),
    Text(String),
    List(Vec<String>),
}

/// `name: value`, with what is written before and after it.
#[derive(Default)]
pub(super) struct Pair {
    pub name: String,
    pub is_on: bool,
    pub value: String,
    pub list: Vec<String>,
    pub description: String,
    /// What `@contentType(…)` says after the value.
    pub media: String,
    /// `object` when `@object` says that the value is a JSON.
    pub kind: String,
}

/// The blocks of a file, and the pairs that are in none: an environment has some.
#[derive(Default)]
pub(super) struct File {
    pub blocks: Vec<Block>,
    pub pairs: Vec<Pair>,
}

impl File {
    /// One that is there already goes on: with more pairs, or with another text. Each example is
    /// one of its own.
    fn add(&mut self, name: String, says: Says, places: &mut BTreeMap<String, usize>) {
        let there = places.get(&name).filter(|_| name != "example");
        let there = there.and_then(|at| self.blocks.get_mut(*at));
        match (there.map(|block| &mut block.says), says) {
            (Some(Says::Pairs(own)), Says::Pairs(more)) => own.extend(more),
            (Some(Says::List(own)), Says::List(more)) => own.extend(more),
            (Some(Says::Text(own)), Says::Text(text)) => *own = text,
            (_, says) => {
                places.insert(name.clone(), self.blocks.len());
                self.blocks.push(Block { name, says });
            }
        }
    }

    pub fn pairs(&self, name: &str) -> &[Pair] {
        let mut all = self.blocks.iter().filter(|block| block.name == name);
        let own = all.find_map(|block| match &block.says {
            Says::Pairs(pairs) => Some(pairs.as_slice()),
            Says::Text(_) | Says::List(_) => None,
        });
        own.unwrap_or_default()
    }

    pub fn text(&self, name: &str) -> &str {
        let mut all = self.blocks.iter().filter(|block| block.name == name);
        let own = all.find_map(|block| match &block.says {
            Says::Text(text) => Some(text.as_str()),
            Says::Pairs(_) | Says::List(_) => None,
        });
        own.unwrap_or_default()
    }

    pub fn has(&self, name: &str) -> bool {
        self.blocks.iter().any(|block| block.name == name)
    }
}

/// The value of the pair `name`, or nothing. Of two, the last one.
pub(super) fn value(pairs: &[Pair], name: &str) -> String {
    let own = pairs.iter().rfind(|pair| pair.name == name);
    own.map(|pair| pair.value.clone()).unwrap_or_default()
}

/// Whether what is in the block `name` is a text, and not pairs.
fn is_text(name: &str) -> bool {
    match name.split_once(':') {
        Some(("body", kind)) => !matches!(
            kind,
            "form-urlencoded" | "multipart-form" | "file" | "grpc" | "ws"
        ),
        Some(("script", _)) => true,
        Some(_) => false,
        None => matches!(name, "body" | "tests" | "docs" | "example"),
    }
}

/// What a file says. `None` when it is not written as one.
pub(super) fn read(text: &str) -> Option<File> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut lines = text.lines();
    let mut found = File::default();
    let mut places = BTreeMap::new();
    while let Some(line) = lines.next() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((name, after)) = opens(line, '{') {
            let name = name.to_owned();
            let inside = if after.trim() == "}" {
                Vec::new()
            } else if after.trim().is_empty() {
                until(&mut lines, '}')?
            } else {
                return None;
            };
            let says = if is_text(&name) {
                let blank = |line: &&&str| line.trim().is_empty();
                let start = inside.iter().take_while(blank).count();
                let lines = inside[start..].iter().map(|line| without_spaces(line, 2));
                Says::Text(lines.collect::<Vec<_>>().join("\n"))
            } else {
                Says::Pairs(pairs(&name, &inside)?)
            };
            found.add(name, says, &mut places);
        } else if let Some((name, after)) = opens(line, '[') {
            let mut all = vec![after.trim_end_matches(']')];
            if !after.contains(']') {
                all.extend(until(&mut lines, ']')?);
            }
            let says = Says::List(names(&all));
            found.add(name.to_owned(), says, &mut places);
        } else {
            let (name, value) = line.split_once(':')?;
            let is_a_word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
            if name.is_empty() || !name.chars().all(is_a_word) {
                return None;
            }
            let value = value.trim();
            let list = value
                .strip_prefix('[')
                .map(|list| names(&[list.trim_end_matches(']')]));
            found.pairs.push(Pair {
                name: name.to_owned(),
                is_on: true,
                list: list.unwrap_or_default(),
                value: value.to_owned(),
                ..Pair::default()
            });
        }
    }
    Some(found)
}

/// The name of the block that `line` starts, and what is after its `{`.
fn opens(line: &str, sign: char) -> Option<(&str, &str)> {
    let (name, after) = line.split_once(sign)?;
    let name = name.trim_end();
    let can_be = |c: char| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-' | '.');
    // `extends: [a]` is a pair.
    let is_one = !name.is_empty() && !name.ends_with(':') && name.chars().all(can_be);
    is_one.then_some((name, after))
}

/// The lines before the one that starts with `sign`. `None` when there is none.
fn until<'a>(lines: &mut std::str::Lines<'a>, sign: char) -> Option<Vec<&'a str>> {
    let mut inside = Vec::new();
    for line in lines.by_ref() {
        if line.starts_with(sign) {
            return Some(inside);
        }
        inside.push(line);
    }
    None
}

fn without_spaces(line: &str, most: usize) -> &str {
    let spaces = line.bytes().take(most).take_while(|b| *b == b' ').count();
    &line[spaces..]
}

/// The names of a list, one on each line or between commas.
fn names(lines: &[&str]) -> Vec<String> {
    let parts = lines.iter().flat_map(|line| line.split(','));
    let names = parts.map(str::trim);
    let names = names.filter(|name| !name.is_empty() && !name.starts_with('@'));
    names.map(str::to_owned).collect()
}

/// The pairs of the block `block`. Only the parts and the files of a body say their type, and only
/// what is of the request itself has lists: in the others, all of it is the value.
fn pairs(block: &str, lines: &[&str]) -> Option<Vec<Pair>> {
    let has_media = matches!(block, "body:multipart-form" | "body:file");
    let has_lists = matches!(block, "meta" | "settings");
    let mut found = Vec::new();
    let mut next = Pair::default();
    let mut lines = lines.iter().copied();
    while let Some(line) = lines.next() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((name, said)) = note(line, &mut lines) {
            match name.as_str() {
                "description" => next.description = said,
                "contentType" => next.media = said,
                _ => next.kind = name,
            }
            continue;
        }
        let (name, is_on, value) = pair(line)?;
        next.name = name;
        next.is_on = is_on;
        if let Some(inside) = value.strip_prefix("'''") {
            let (text, after) = text_until(inside, &mut lines)?;
            next.value = text.trim().to_owned();
            match media_in(after.trim()).filter(|_| has_media) {
                Some((_, media)) => next.media = media,
                None => next.value.push_str(after.trim_end()),
            }
        } else if value == "[" && has_lists {
            loop {
                let line = lines.next()?.trim();
                if line == "]" {
                    break;
                }
                next.list.extend(names(&[line]));
            }
        } else if let Some((value, media)) = media_in(value).filter(|_| has_media) {
            next.value = value;
            next.media = media;
        } else {
            next.value = value.to_owned();
        }
        found.push(std::mem::take(&mut next));
    }
    Some(found)
}

/// `name: value`, `~name: value`, which is off, and `"a: name": value`.
fn pair(line: &str) -> Option<(String, bool, &str)> {
    let off = line.strip_prefix('~');
    let rest = off.unwrap_or(line);
    let Some(quoted) = rest.strip_prefix('"') else {
        let (name, value) = rest.split_once(':')?;
        return Some((name.trim().to_owned(), off.is_none(), value.trim()));
    };
    let mut name = String::new();
    let mut letters = quoted.char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '\\' if quoted[at + 1..].starts_with('"') => {
                name.push('"');
                letters.next();
            }
            '"' => {
                let value = quoted[at + 1..].trim_start().strip_prefix(':')?;
                return Some((name, off.is_none(), value.trim()));
            }
            other => name.push(other),
        }
    }
    None
}

/// `@name` or `@name(…)`, alone in its line: something that is said of the next pair.
fn note<'a>(line: &'a str, lines: &mut impl Iterator<Item = &'a str>) -> Option<(String, String)> {
    let rest = line.strip_prefix('@')?;
    let len = rest.find(['(', ')', ' ', '\t', ':']).unwrap_or(rest.len());
    let (name, rest) = rest.split_at(len);
    if name.is_empty() {
        return None;
    }
    if rest.is_empty() {
        return Some((name.to_owned(), String::new()));
    }
    let inside = rest.strip_prefix('(')?;
    if let Some(text) = inside.strip_prefix("'''") {
        let (text, _) = text_until(text, lines)?;
        return Some((name.to_owned(), text.trim().to_owned()));
    }
    let inside = inside.strip_suffix(')')?;
    let quoted = |quote: char| inside.strip_prefix(quote)?.strip_suffix(quote);
    let said = match (quoted('\''), quoted('"')) {
        (Some(text), _) => text.to_owned(),
        (None, Some(text)) => serde_json::from_str(inside).unwrap_or_else(|_| text.to_owned()),
        (None, None) => inside.to_owned(),
    };
    Some((name.to_owned(), said))
}

/// A text of several lines that starts in `first`, and what is after what ends it.
fn text_until<'a>(
    first: &'a str,
    lines: &mut impl Iterator<Item = &'a str>,
) -> Option<(String, &'a str)> {
    if let Some((text, after)) = first.split_once("'''") {
        return Some((text.to_owned(), after));
    }
    let mut all = first.to_owned();
    loop {
        let line = lines.next()?;
        all.push('\n');
        if let Some((text, after)) = line.split_once("'''") {
            all.push_str(without_spaces(text, 4));
            return Some((all, after));
        }
        all.push_str(without_spaces(line, 4));
    }
}

/// `value @contentType(type)`, in its two parts.
fn media_in(value: &str) -> Option<(String, String)> {
    let inside = value.strip_suffix(')')?;
    let (value, media) = inside.rsplit_once("@contentType(")?;
    Some((value.trim().to_owned(), media.trim().to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_its_blocks() {
        let text = "meta {\r\n  name: One: two\r\n  tags: [\r\n    a\r\n    b-c\r\n  ]\r\n}\r\n\r\n\
            headers {\n  @description('What it is')\n  x-a: b:c\n  ~\"x: \\\"y\\\"\": 1\n  empty:\n\
            \x20 long: '''\n    one\n      two\n  '''\n}\nbody:file {\n  f: x @contentType(a/b)\n}\n\
            body:json {\n  {\n    \"a\": \"}\"\n  }\n}\ntests {\n}\nextends: base\ncolor: #fff\n\
            vars:secret [\n  a,\n  ~b\n]\n";
        let file = read(text).unwrap();
        let shown = |pair: &Pair| {
            let Pair {
                name, value, media, ..
            } = pair;
            format!("{name}={value}|{media}|{}|{}", pair.is_on, pair.description)
        };
        let headers: Vec<_> = file.pairs("headers").iter().map(shown).collect();
        assert_eq!(
            headers,
            [
                "x-a=b:c||true|What it is",
                "x: \"y\"=1||false|",
                "empty=||true|",
                "long=one\n  two||true|",
            ]
        );
        assert_eq!(shown(&file.pairs("body:file")[0]), "f=x|a/b|true|");
        assert_eq!(value(file.pairs("meta"), "name"), "One: two");
        assert_eq!(file.pairs("meta")[1].list, ["a", "b-c"]);
        assert_eq!(file.text("body:json"), "{\n  \"a\": \"}\"\n}");
        assert!(file.has("tests"));
        assert_eq!(value(&file.pairs, "extends"), "base");
        let Says::List(names) = &file.blocks.last().unwrap().says else {
            panic!("no list");
        };
        assert_eq!(names, &["a", "~b"]);
    }

    #[test]
    fn what_is_not_one_is_none() {
        for text in [
            "just text",
            "meta {",
            "meta {\n  name: x",
            "headers {\n  no value\n}",
            "vars {\n  a: '''\n    x\n}",
            "vars:secret [\n a",
            "meta { name: x }",
            "\"meta\" {\n}",
        ] {
            assert!(read(text).is_none(), "{text}");
        }
        assert!(read("").unwrap().blocks.is_empty());
        assert!(
            read("vars {}\nmeta {\n}\n")
                .unwrap()
                .pairs("vars")
                .is_empty()
        );
    }
}
