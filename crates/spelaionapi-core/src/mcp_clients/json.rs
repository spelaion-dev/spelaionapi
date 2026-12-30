//! Our entry in a JSON file: `spelaionapi`, in `mcpServers`. The file is changed as text, in one
//! place, so all the rest of it stays as it is written.

use std::ops::Range;

use serde::Serialize;
use serde_json::ser::PrettyFormatter;
use serde_json::{Map, Serializer, Value, json};

use super::{ClientFileError, Entry, Program, SERVER_NAME, with_ends_of};

const SERVERS: &str = "mcpServers";

/// An entry that is new, in the order that people write it.
#[derive(Serialize)]
struct Written {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    command: String,
    args: Vec<String>,
}

impl Written {
    fn new(program: &Program, says_type: bool) -> Self {
        Self {
            kind: says_type.then(|| "stdio".to_owned()),
            command: program.command.clone(),
            args: program.args.clone(),
        }
    }
}

pub(super) fn by_hand(program: &Program, says_type: bool) -> String {
    let entry = written(&Written::new(program, says_type), "    ", "  ");
    format!("{{\n  \"{SERVERS}\": {{\n    \"{SERVER_NAME}\": {entry}\n  }}\n}}\n")
}

pub(super) fn entry(body: &str) -> Result<Option<Entry>, ClientFileError> {
    let file = read(body)?;
    let Some(servers) = file.get(SERVERS) else {
        return Ok(None);
    };
    let servers = servers.as_object().ok_or(ClientFileError::Unexpected)?;
    Ok(servers.get(SERVER_NAME).map(|entry| Entry {
        command: entry
            .get("command")
            .and_then(Value::as_str)
            .map(str::to_owned),
        args: entry
            .get("args")
            .and_then(Value::as_array)
            .and_then(|args| {
                let args = args.iter().map(|arg| arg.as_str().map(str::to_owned));
                args.collect()
            }),
        // Each client says it in its own way.
        is_off: entry.get("disabled").and_then(Value::as_bool) == Some(true)
            || entry.get("enabled").and_then(Value::as_bool) == Some(false),
    }))
}

/// All that the file says but our entry.
pub(super) fn others(body: &str) -> Result<Map<String, Value>, ClientFileError> {
    let mut file = read(body)?;
    if let Some(Value::Object(servers)) = file.get_mut(SERVERS) {
        servers.remove(SERVER_NAME);
        if servers.is_empty() {
            file.remove(SERVERS);
        }
    }
    Ok(file)
}

pub(super) fn with_entry(
    body: &str,
    program: &Program,
    says_type: bool,
) -> Result<String, ClientFileError> {
    if body.trim().is_empty() {
        return Ok(by_hand(program, says_type));
    }
    read(body)?;
    let unexpected = || ClientFileError::Unexpected;
    let text = Text { body };
    let root = text.object(text.space(0)).ok_or_else(unexpected)?;
    let unit = match root.members.first() {
        Some(first) => text
            .indent_of(first.name.start)
            .filter(|indent| !indent.is_empty()),
        None => None,
    };
    let unit = unit.unwrap_or("  ");
    let new = Written::new(program, says_type);
    let (place, said) = match root.member(SERVERS) {
        None => text.new_member(&root, SERVERS, unit, |indent| {
            let inner = format!("{indent}{unit}");
            let entry = written(&new, &inner, unit);
            format!("{{\n{inner}\"{SERVER_NAME}\": {entry}\n{indent}}}")
        }),
        Some(servers) => {
            let servers = text.object(servers.value.start).ok_or_else(unexpected)?;
            match servers.member(SERVER_NAME) {
                None => text.new_member(&servers, SERVER_NAME, unit, |indent| {
                    written(&new, indent, unit)
                }),
                // What the person added, such as its variables, stays, and where it is.
                Some(ours) if text.object(ours.value.start).is_some() => {
                    return with_fields(body, &new, unit).ok_or_else(unexpected);
                }
                Some(ours) => {
                    let indent = text.indent_of(ours.name.start).unwrap_or_default();
                    (ours.value.clone(), written(&new, indent, unit))
                }
            }
        }
    };
    let mut changed = body.to_owned();
    changed.replace_range(place, &with_ends_of(body, said));
    Ok(changed)
}

/// `body`, whose entry of ours is an object, with what `new` says in it.
fn with_fields(body: &str, new: &Written, unit: &str) -> Option<String> {
    let fields = [
        ("type", new.kind.as_ref().map(|kind| json!(kind))),
        ("command", Some(json!(new.command))),
        ("args", Some(json!(new.args))),
    ];
    let mut changed = body.to_owned();
    for (name, value) in fields {
        let Some(value) = value else { continue };
        // Each one moves the ones after it.
        let text = Text { body: &changed };
        let root = text.object(text.space(0))?;
        let servers = text.object(root.member(SERVERS)?.value.start)?;
        let ours = text.object(servers.member(SERVER_NAME)?.value.start)?;
        let (place, said) = match ours.member(name) {
            Some(old) => {
                let indent = text.indent_of(old.name.start);
                let said = match indent {
                    Some(indent) => written(&value, indent, unit),
                    None => value.to_string(),
                };
                (old.value.clone(), said)
            }
            None => text.new_member(&ours, name, unit, |indent| written(&value, indent, unit)),
        };
        let said = with_ends_of(body, said);
        changed.replace_range(place, &said);
    }
    Some(changed)
}

fn read(body: &str) -> Result<Map<String, Value>, ClientFileError> {
    if body.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str(body) {
        Ok(Value::Object(file)) => Ok(file),
        Ok(_) => Err(ClientFileError::Unexpected),
        Err(error) => Err(ClientFileError::NotValid { line: error.line() }),
    }
}

/// In several lines, all but the first after `indent`.
fn written(value: &impl Serialize, indent: &str, unit: &str) -> String {
    let mut bytes = Vec::new();
    let format = PrettyFormatter::with_indent(unit.as_bytes());
    // Texts, and into memory: nothing of it can fail.
    let _ = value.serialize(&mut Serializer::with_formatter(&mut bytes, format));
    String::from_utf8_lossy(&bytes).replace('\n', &format!("\n{indent}"))
}

/// Where something is, in bytes.
struct Member {
    said: String,
    name: Range<usize>,
    value: Range<usize>,
}

struct Object {
    /// With its braces.
    place: Range<usize>,
    members: Vec<Member>,
}

impl Object {
    /// Of two with the same name, who reads the file takes the last one.
    fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().rev().find(|member| member.said == name)
    }
}

/// A text that is well written: `read` took it.
struct Text<'a> {
    body: &'a str,
}

impl Text<'_> {
    fn byte(&self, at: usize) -> Option<u8> {
        self.body.as_bytes().get(at).copied()
    }

    /// Where the space that is at `at` ends.
    fn space(&self, mut at: usize) -> usize {
        while matches!(self.byte(at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            at += 1;
        }
        at
    }

    /// Where the value that starts at `start` ends.
    fn end(&self, start: usize) -> Option<usize> {
        let mut depth = 0_usize;
        let mut at = start;
        loop {
            match self.byte(at)? {
                b'"' => {
                    at += 1;
                    while self.byte(at)? != b'"' {
                        at += if self.byte(at)? == b'\\' { 2 } else { 1 };
                    }
                }
                b'{' | b'[' => depth += 1,
                b'}' | b']' => depth = depth.checked_sub(1)?,
                _ => {}
            }
            at += 1;
            let is_over = match self.byte(at) {
                None | Some(b',' | b':' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r') => true,
                Some(_) => false,
            };
            if depth == 0 && is_over {
                return Some(at);
            }
        }
    }

    /// The object that starts at `start`, if it is one.
    fn object(&self, start: usize) -> Option<Object> {
        if self.byte(start)? != b'{' {
            return None;
        }
        let mut members = Vec::new();
        let mut at = self.space(start + 1);
        while self.byte(at)? != b'}' {
            let name = at..self.end(at)?;
            // Over the colon.
            let from = self.space(self.space(name.end) + 1);
            let value = from..self.end(from)?;
            at = self.space(value.end);
            if self.byte(at)? == b',' {
                at = self.space(at + 1);
            }
            members.push(Member {
                said: serde_json::from_str(&self.body[name.clone()]).ok()?,
                name,
                value,
            });
        }
        let place = start..at + 1;
        Some(Object { place, members })
    }

    /// What is before `at` in its line, if it is only space.
    fn indent_of(&self, at: usize) -> Option<&str> {
        let line = self.body[..at].rfind('\n')? + 1;
        let before = &self.body[line..at];
        before.trim().is_empty().then_some(before)
    }

    /// Where to write what puts a member in `object`, after the others, and what to write.
    /// `value` is told the space that its lines start with.
    fn new_member(
        &self,
        object: &Object,
        name: &str,
        unit: &str,
        value: impl Fn(&str) -> String,
    ) -> (Range<usize>, String) {
        let Some(last) = object.members.last() else {
            let line = self.body[..object.place.start]
                .rfind('\n')
                .map_or(0, |end| end + 1);
            let line = &self.body[line..object.place.start];
            let outer = &line[..line.len() - line.trim_start().len()];
            let indent = format!("{outer}{unit}");
            let said = format!("{{\n{indent}\"{name}\": {}\n{outer}}}", value(&indent));
            return (object.place.clone(), said);
        };
        let place = last.value.end..last.value.end;
        match self.indent_of(last.name.start) {
            Some(indent) => (place, format!(",\n{indent}\"{name}\": {}", value(indent))),
            // All of it is in one line.
            None => (place, format!(", \"{name}\": {}", value(""))),
        }
    }
}
