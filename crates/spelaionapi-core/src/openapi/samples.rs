//! An example of what a schema describes. A schema can have itself inside, and a short document
//! can describe more than fits in a computer: each example has a size, and stops there.

use std::collections::{BTreeSet, HashSet};

use indexmap::IndexSet;
use regex::RegexBuilder;
use serde_json::Number;

use super::bodies::{lines_of, says_inside};
use super::documents::{At, Documents, Lost, parsed};
use super::node::{ATTRIBUTE, Fields, Node, TEXT};
use crate::secrets::names_in;

/// What an example that the document has can take, in characters more or less.
pub(super) const LARGEST: usize = 512 * 1024;
/// What each value takes besides its text: looking at it costs too.
const EACH: usize = 32;
/// Schemas in schemas.
const DEEPEST: usize = 48;
/// Objects in objects: in one that is deeper there are only values. Large services have schemas
/// that have each other, and nobody would read what they grow to.
const DEEPEST_OBJECT: usize = 6;
/// How many times an example can be looked at to know what is a secret in it.
const MOST_LOOKS: usize = 200_000;
/// What each time costs, in characters more or less.
const LOOK: usize = 8;
/// How many of them reading a pattern costs.
const PATTERN: usize = 2_000;
/// The longest pattern that is read: a letter of it can stand for thousands.
const LONGEST_PATTERN: usize = 500;
/// The longest name of an XML that is like any other. Of a longer one, the rest is counted.
const LONGEST_NAME: usize = 64;
/// What reading a text as a JSON costs besides its letters, in looks at the document.
const PARSED: usize = 300;

/// What a schema says of what a value has inside, without the others that it is made of.
const SAYS_WHAT_IS_INSIDE: [&str; 5] = [
    "properties",
    "additionalProperties",
    "patternProperties",
    "items",
    "prefixItems",
];

/// What is written by an example of a request, and what it was made of.
pub(super) struct Samples<'a> {
    documents: &'a Documents,
    is_xml: bool,
    room: usize,
    left: usize,
    /// How many times it can still be looked at.
    looks: usize,
    /// How many objects the one that is being made is in.
    objects: usize,
    /// The schemas that an example is being made of, from the outside in.
    inside: Vec<At<'a>>,
    /// It is not whole: there was no more room.
    pub is_cut: bool,
    /// `oneOf` or `anyOf`: there is more than one shape, and this is of the first.
    pub others: BTreeSet<&'static str>,
    /// The fields that the document says that are secret, whatever they are called.
    pub secret: BTreeSet<String>,
    /// The fields that are the bytes of a file, and whether the whole of it is.
    pub files: BTreeSet<String>,
    pub is_file: bool,
    pub lost: IndexSet<Lost>,
}

impl<'a> Samples<'a> {
    /// With `room` for what it writes.
    pub fn new(documents: &'a Documents, is_xml: bool, room: usize) -> Self {
        Self {
            documents,
            is_xml,
            room,
            left: room,
            looks: MOST_LOOKS,
            objects: 0,
            inside: Vec::new(),
            is_cut: false,
            others: BTreeSet::new(),
            secret: BTreeSet::new(),
            files: BTreeSet::new(),
            is_file: false,
            lost: IndexSet::new(),
        }
    }

    /// What it has taken so far.
    pub fn taken(&self) -> usize {
        self.room - self.left + (MOST_LOOKS - self.looks) * LOOK
    }

    /// Whether there is room for `more`.
    fn take(&mut self, more: usize) -> bool {
        let has_room = self.left >= more;
        if has_room {
            self.left -= more;
        } else {
            self.is_cut = true;
            self.left = 0;
        }
        has_room
    }

    /// Where a reference ends, or nothing, which is told.
    fn follow(&mut self, at: At<'a>) -> Option<At<'a>> {
        match self.documents.follow(at) {
            Ok(at) => Some(at),
            Err(lost) => {
                self.lost.insert(lost);
                None
            }
        }
    }

    /// A value that the document has, as it is.
    pub fn copy(&mut self, node: &Node) -> Option<Node> {
        let text = match node {
            Node::Text(text) => text.len(),
            Node::Null | Node::Bool(_) | Node::Number(_) | Node::List(_) | Node::Fields(_) => 0,
        };
        if !self.take(EACH + text) {
            return None;
        }
        Some(match node {
            Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) => node.clone(),
            Node::List(list) => Node::List(list.iter().map_while(|one| self.copy(one)).collect()),
            Node::Fields(fields) => {
                let mut own = Fields::new();
                for (name, value) in fields {
                    if !self.take(name.len()) {
                        break;
                    }
                    let Some(value) = self.copy(value) else {
                        break;
                    };
                    own.insert(name.clone(), value);
                }
                Node::Fields(own)
            }
        })
    }

    /// Whether it can be looked at `times` more.
    fn look(&mut self, times: usize) -> bool {
        let left = self.looks.checked_sub(times);
        self.looks = left.unwrap_or_default();
        left.is_some()
    }

    /// Looks for the secrets of `value`, called `name`, with its `schema` beside it: the names
    /// that they have there are in `secret`. When it says no, there is too much to look at, and
    /// what is a secret is not known.
    #[must_use]
    pub fn mark(&mut self, value: &Node, schema: At<'a>, name: &str) -> bool {
        let documents = self.documents;
        let mut seen = HashSet::new();
        let mut left = vec![(value, schema, name)];
        while let Some((value, schema, name)) = left.pop() {
            if !seen.insert((std::ptr::from_ref(value), schema.id())) {
                continue;
            }
            if schema.text("format") == Some("password") {
                if !self.mark_all(value, name) {
                    return false;
                }
                continue;
            }
            let same = documents.of_the_same(schema);
            if !self.look(1 + same.len()) {
                return false;
            }
            left.extend(same.into_iter().map(|schema| (value, schema, name)));
            match value {
                Node::Null | Node::Bool(_) | Node::Number(_) => {}
                Node::Text(text) => {
                    if !self.mark_text(text, schema, name) {
                        return false;
                    }
                }
                Node::List(list) => {
                    let first = schema.list("prefixItems").take(list.len());
                    let first: Vec<At<'a>> = first.collect();
                    let rest = schema.get("items");
                    if !self.look(list.len()) {
                        return false;
                    }
                    for (at, one) in list.iter().enumerate() {
                        let schema = first.get(at).copied().or(rest);
                        left.extend(schema.map(|schema| (one, schema, name)));
                    }
                }
                Node::Fields(fields) => {
                    let known = schema.get("properties");
                    let rest = schema.get("additionalProperties");
                    if !self.look(fields.len()) {
                        return false;
                    }
                    for (name, one) in fields {
                        let own = known.and_then(|known| known.get(name)).or(rest);
                        left.extend(own.map(|schema| (one, schema, name.as_str())));
                    }
                    let mut patterns = schema.fields("patternProperties").peekable();
                    let letters = patterns
                        .peek()
                        .map(|_| fields.keys().map(String::len).sum());
                    let letters: usize = letters.unwrap_or_default();
                    for (pattern, schema) in patterns {
                        if !self.look(PATTERN + fields.len() + letters / LOOK) {
                            return false;
                        }
                        // One that cannot be read here is of any name.
                        let pattern = Some(pattern).filter(|one| one.len() <= LONGEST_PATTERN);
                        let pattern = pattern.and_then(|pattern| {
                            let pattern = RegexBuilder::new(pattern).size_limit(64 * 1024).build();
                            pattern.ok()
                        });
                        let is_of_it = |name: &str| {
                            let pattern = pattern.as_ref();
                            pattern.is_none_or(|pattern| pattern.is_match(name))
                        };
                        let of_it = fields.iter().filter(|(name, _)| is_of_it(name));
                        left.extend(of_it.map(|(name, one)| (one, schema, name.as_str())));
                    }
                }
            }
        }
        true
    }

    /// The same for the whole of a body, where a text is looked at as what it says. It has a
    /// schema, one for `each` of what is in it, or both.
    pub fn mark_body(
        &mut self,
        node: &Node,
        [schema, each]: [Option<At<'a>>; 2],
        is_yaml: bool,
    ) -> bool {
        let says = says_inside(node, is_yaml).or_else(|| lines_of(node));
        let all = says.as_ref().unwrap_or(node);
        let lines = match all {
            Node::List(lines) => lines.as_slice(),
            one => std::slice::from_ref(one),
        };
        let mut is_known = schema.is_none_or(|schema| self.mark(all, schema, ""));
        // In a text, the schema can be of each line too.
        let of_lines = schema.filter(|_| node.as_text().is_some());
        for schema in of_lines.into_iter().chain(each) {
            is_known &= lines.iter().all(|line| self.mark(line, schema, ""));
        }
        is_known
    }

    /// The same for a `text`, that can be what `schema` describes once it is written.
    fn mark_text(&mut self, text: &str, schema: At<'a>, name: &str) -> bool {
        if kind(schema) == Some("string") {
            return true;
        }
        let passwords = self.documents.passwords();
        // A list of them, written in a way of its own.
        if passwords.has(schema) {
            self.secret.insert(name.to_owned());
            return true;
        }
        let has_a_map = passwords.has_a_map(schema);
        // One that only says which other one it is (`$ref`, `allOf`) has nothing to say of the
        // text: that one is looked at too, with the same text.
        if !has_a_map && !SAYS_WHAT_IS_INSIDE.iter().any(|field| has(schema, field)) {
            return true;
        }
        if !self.look(1 + text.len() / LOOK) {
            return false;
        }
        if !text.contains(['{', '[', '<', ':', '=']) {
            return true;
        }
        // Thousands of schemas can be beside the same one, and it is read for each.
        if text.trim_start().starts_with(['{', '['])
            && self.documents.looks.look(PARSED)
            && self.documents.looks.clean(text)
            && let Ok(says @ (Node::Fields(_) | Node::List(_))) = parsed(text)
        {
            return self.mark(&says, schema, name);
        }
        if !self.documents.looks.clean(text) {
            return false;
        }
        let names = names_in(text);
        let has_one = if has_a_map {
            !names.is_empty()
        } else {
            has(schema, "properties") && names.iter().any(|name| passwords.names.contains(name))
        };
        if has_a_map {
            self.secret.extend(names);
        }
        // Whoever writes a field or a parameter knows it only by its name.
        if has_one && !name.is_empty() {
            self.secret.insert(name.to_owned());
        }
        true
    }

    /// All that is in `value`, called `name`, is a secret.
    fn mark_all(&mut self, value: &Node, name: &str) -> bool {
        let mut left = vec![(value, name)];
        while let Some((value, name)) = left.pop() {
            if !self.look(1) {
                return false;
            }
            match value {
                Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) => {
                    if !self.secret.contains(name) {
                        self.secret.insert(name.to_owned());
                    }
                }
                Node::List(list) => left.extend(list.iter().map(|one| (one, name))),
                Node::Fields(fields) => {
                    left.extend(fields.iter().map(|(name, one)| (one, name.as_str())));
                }
            }
        }
        true
    }

    /// What `schema`, of what is called `name`, says itself that one of its values is.
    pub fn written(&mut self, schema: At<'a>, name: &str) -> Option<Node> {
        let first = |field: &str| schema.list(field).next();
        let own = schema
            .get("example")
            .or_else(|| first("examples"))
            .or_else(|| schema.get("default"))
            .or_else(|| schema.get("const"))
            .or_else(|| first("enum"))?;
        let own = self.copy(own.node)?;
        if !self.mark(&own, schema, name) {
            self.is_cut = true;
            return None;
        }
        Some(own)
    }

    /// A value as `schema` says, of the field `name`. `None`: it cannot be said, or it would
    /// have itself inside.
    pub fn of(&mut self, schema: At<'a>, name: &str) -> Option<Node> {
        // Beside a `$ref`, what is said here is nearer.
        if schema.text("$ref").is_some()
            && let Some(own) = self.written(schema, name)
        {
            return Some(own);
        }
        // Before anything else: what comes to nothing is looked at too.
        if !self.take(EACH) {
            return None;
        }
        let schema = self.follow(schema)?;
        if self.inside.iter().any(|one| one.is_same(schema)) {
            return None;
        }
        if self.inside.len() >= DEEPEST {
            self.is_cut = true;
            return None;
        }
        self.inside.push(schema);
        let made = self.made(schema, name);
        self.inside.pop();
        made
    }

    fn made(&mut self, schema: At<'a>, name: &str) -> Option<Node> {
        if schema.text("format") == Some("password") {
            self.secret.insert(name.to_owned());
        }
        if is_file(schema) {
            self.files.insert(name.to_owned());
            self.is_file |= self.inside.len() == 1;
        }
        if let Some(own) = self.written(schema, name) {
            return Some(own);
        }
        let mut fields = Fields::new();
        let mut other = None;
        // All of them at once.
        for part in schema.list("allOf") {
            if self.left == 0 {
                self.is_cut = true;
                break;
            }
            match self.of(part, name) {
                Some(Node::Fields(more)) => fields.extend(more),
                Some(one) => other = other.or(Some(one)),
                None => {}
            }
        }
        for one_of in ["oneOf", "anyOf"] {
            match self.first_of(schema, one_of, name) {
                Some(Node::Fields(more)) => fields.extend(more),
                Some(one) => other = other.or(Some(one)),
                None => {}
            }
        }
        self.objects += 1;
        for (own, field) in schema.fields("properties") {
            if self.left == 0 {
                break;
            }
            self.field(own, field, &mut fields);
        }
        self.objects -= 1;
        if !fields.is_empty() {
            return Some(Node::Fields(fields));
        }
        other.or_else(|| self.of_type(schema, name))
    }

    /// The first of the shapes `one_of` that can be made, with the name by which it is told.
    fn first_of(&mut self, schema: At<'a>, one_of: &'static str, name: &str) -> Option<Node> {
        let mut found = None;
        let mut shapes = 0;
        for shape in schema.list(one_of) {
            // No more than it takes to know both: there can be thousands of them.
            if shapes > 1 && (found.is_some() || self.left == 0) {
                self.is_cut |= found.is_none();
                break;
            }
            if shape.text("type") == Some("null") {
                self.take(LOOK);
                continue;
            }
            shapes += 1;
            if found.is_none() {
                found = self.of(shape, name).map(|made| (shape, made));
            }
        }
        if shapes > 1 {
            self.others.insert(one_of);
        }
        let (shape, mut made) = found?;
        let told_by = schema.get("discriminator");
        let field = told_by.and_then(|told| told.text("propertyName"));
        if let (Some(field), Node::Fields(fields), Some(reference)) =
            (field, &mut made, shape.text("$ref"))
        {
            let mapping = told_by.into_iter().flat_map(|told| told.fields("mapping"));
            let mut mapping = mapping.filter_map(|(value, to)| Some((value, to.as_text()?)));
            let own = reference.rsplit('/').next().unwrap_or(reference);
            let value = mapping
                .find(|(_, to)| *to == reference || *to == own)
                .map_or(own, |(value, _)| value);
            if self.take(field.len() + value.len()) {
                fields.insert(field.to_owned(), Node::text(value));
            }
        }
        Some(made)
    }

    /// The field `own` of an object, unless it is only in the answers.
    fn field(&mut self, own: &str, says: At<'a>, fields: &mut Fields) {
        // Before anything else: one that is left out is looked at too.
        if !self.take(own.len()) {
            return;
        }
        let Some(schema) = self.follow(says) else {
            return;
        };
        if schema.is_true("readOnly") || says.is_true("readOnly") {
            return;
        }
        if self.objects > DEEPEST_OBJECT && has_others(schema) {
            self.is_cut = true;
            return;
        }
        // Before what it has, which can take all the room.
        if self.is_xml && !self.take(self.long_names(schema)) {
            return;
        }
        let Some(value) = self.of(says, own) else {
            return;
        };
        if !self.is_xml {
            fields.insert(own.to_owned(), value);
            return;
        }
        let xml = schema.get("xml");
        // Each one of a list has a name too.
        let items = matches!(value, Node::List(_)).then(|| schema.get("items"));
        let items = items.flatten().and_then(|items| self.follow(items));
        let of_each = items.and_then(|items| items.get("xml"));
        let called = |xml: Option<At<'a>>, own: &str| {
            let name = xml.and_then(|xml| xml.text("name")).unwrap_or(own);
            match xml.and_then(|xml| xml.text("prefix")) {
                Some(prefix) => format!("{prefix}:{name}"),
                None => name.to_owned(),
            }
        };
        // Since 3.2 it says which node it is, instead of two of them.
        let node = xml.and_then(|xml| xml.text("nodeType"));
        let is = |node_type: &str, before: &str| match node {
            Some(node) => node == node_type,
            None => xml.is_some_and(|xml| xml.is_true(before)),
        };
        if matches!(value, Node::List(_)) {
            let each = called(of_each, own);
            if is("element", "wrapped") {
                let inside = Fields::from_iter([(each, value)]);
                fields.insert(called(xml, own), Node::Fields(inside));
            } else {
                fields.insert(each, value);
            }
        } else if is("attribute", "attribute") {
            fields.insert(format!("{ATTRIBUTE}{}", called(xml, own)), value);
        } else {
            match (node, value) {
                (Some("text" | "cdata"), value) => {
                    fields.insert(format!("{TEXT}{own}"), value);
                }
                // What it has is where it would be.
                (Some("none"), Node::Fields(inside)) => fields.extend(inside),
                (_, value) => {
                    fields.insert(called(xml, own), value);
                }
            }
        }
    }

    /// The letters that the names of a field of this `schema`, and of each one in it, have of
    /// more: thousands of fields can have the same ones.
    fn long_names(&self, schema: At<'a>) -> usize {
        let items = schema.get("items");
        let items = items.and_then(|items| self.documents.follow(items).ok());
        let names = [Some(schema), items].into_iter().flatten();
        let names = names.filter_map(|schema| schema.get("xml"));
        let names = names.flat_map(|xml| [xml.text("name"), xml.text("prefix")]);
        let more = |name: &str| name.len().saturating_sub(LONGEST_NAME);
        names.flatten().map(more).sum()
    }

    fn of_type(&mut self, schema: At<'a>, name: &str) -> Option<Node> {
        Some(match kind(schema)? {
            "object" => Node::Fields(Fields::new()),
            "array" => {
                let mut first = schema.list("prefixItems").peekable();
                let list = if first.peek().is_none() {
                    let items = schema.get("items");
                    let one = items.and_then(|items| self.of(items, name));
                    one.into_iter().collect()
                } else {
                    first.map_while(|one| self.of(one, name)).collect()
                };
                Node::List(list)
            }
            "string" => Node::text(example_text(schema.text("format").unwrap_or_default())),
            "integer" | "number" => Node::Number(least(schema)),
            "boolean" => Node::Bool(true),
            _ => return None,
        })
    }
}

fn has(schema: At<'_>, field: &str) -> bool {
    schema.get(field).is_some()
}

/// What the example `example` has: since 3.2 its data, and what they are once they are written.
/// The second one goes first when `is_text`. With it, whether it is what is written.
pub(super) fn said_by(example: At<'_>, is_text: bool) -> Option<(&Node, bool)> {
    let said = |field: &str| Some((example.get(field)?.node, field == "serializedValue"));
    let (first, second) = if is_text {
        ("serializedValue", "dataValue")
    } else {
        ("dataValue", "serializedValue")
    };
    said("value")
        .or_else(|| said(first))
        .or_else(|| said(second))
}

/// The type of `schema`, said or not. A list of them can say that there may be nothing.
pub(super) fn kind(schema: At<'_>) -> Option<&str> {
    let first = || {
        // There are seven of them, and a list has each one once.
        let all = schema.list("type").take(7);
        let mut all = all.filter_map(|one| one.node.as_text());
        all.find(|kind| *kind != "null")
    };
    let has = |field: &str| has(schema, field);
    schema.text("type").or_else(first).or_else(|| {
        if has("properties") || has("additionalProperties") {
            Some("object")
        } else if has("items") || has("prefixItems") {
            Some("array")
        } else if has("format") || has("pattern") || has("minLength") || has("maxLength") {
            Some("string")
        } else {
            None
        }
    })
}

/// Whether what `schema` describes is made of others.
fn has_others(schema: At<'_>) -> bool {
    let all = [
        "properties",
        "items",
        "prefixItems",
        "allOf",
        "oneOf",
        "anyOf",
    ];
    all.iter().any(|field| schema.get(field).is_some())
}

/// Whether `schema` is of the bytes of a file.
fn is_file(schema: At<'_>) -> bool {
    let is_text = kind(schema).is_none_or(|kind| kind == "string");
    is_text
        && (schema.text("format") == Some("binary")
            || schema.get("contentMediaType").is_some() && schema.get("contentEncoding").is_none())
}

fn example_text(format: &str) -> &'static str {
    match format {
        "date-time" => "2026-01-01T00:00:00Z",
        "date" => "2026-01-01",
        "time" => "00:00:00Z",
        "duration" => "P1D",
        "email" | "idn-email" => "user@example.com",
        "hostname" | "idn-hostname" => "example.com",
        "ipv4" => "192.0.2.1",
        "ipv6" => "2001:db8::1",
        "uri" | "url" | "iri" => "https://example.com",
        "uri-reference" | "iri-reference" => "/example",
        "uuid" => "00000000-0000-0000-0000-000000000000",
        "byte" => "ZXhhbXBsZQ==",
        _ => "string",
    }
}

/// The least number that `schema` takes, or 0 when it takes it.
fn least(schema: At<'_>) -> Number {
    let number = |field: &str| match schema.get(field)?.node {
        Node::Number(number) => Some(number.clone()),
        Node::Null | Node::Bool(_) | Node::Text(_) | Node::List(_) | Node::Fields(_) => None,
    };
    let after = |number: &Number| match number.as_i64() {
        Some(whole) => whole.saturating_add(1).into(),
        None => {
            let next = number.as_f64().unwrap_or_default().floor() + 1.0;
            Number::from_f64(next).unwrap_or_else(|| 0.into())
        }
    };
    let is_over_0 = |number: &Number| number.as_f64().is_some_and(|number| number > 0.0);
    let is_not_under_0 = |number: &Number| number.as_f64().is_some_and(|number| number >= 0.0);
    let is_less_than_0 = |number: &Number| number.as_f64().is_some_and(|number| number < 0.0);
    let minimum = number("minimum");
    // In OpenAPI 3.0 it is a yes or a no about the `minimum`, and in 3.1 another number.
    let excluded = if schema.is_true("exclusiveMinimum") {
        minimum.clone()
    } else {
        number("exclusiveMinimum")
    };
    if let Some(excluded) = excluded.filter(is_not_under_0) {
        return after(&excluded);
    }
    if let Some(minimum) = minimum.filter(is_over_0) {
        return minimum;
    }
    number("maximum")
        .filter(is_less_than_0)
        .unwrap_or_else(|| 0.into())
}

#[cfg(test)]
mod tests {
    use super::super::documents::parsed;
    use super::super::node::as_json;
    use super::*;

    /// An example of the schema `Whole` of `schemas`, on one line.
    fn sample(schemas: &str) -> (String, Documents) {
        let node = parsed(schemas).unwrap_or_else(|error| panic!("{error}"));
        let documents = Documents::new(node, None, &[]);
        let whole = documents.first().get("Whole").unwrap();
        let made = Samples::new(&documents, false, LARGEST).of(whole, "");
        let made = made.unwrap_or(Node::Null);
        let text = as_json(&made, &mut |_, _| None);
        let line = text.split('\n').map(str::trim).collect::<Vec<_>>();
        (line.join(" "), documents)
    }

    #[track_caller]
    fn gives(schemas: &str, expected: &str) {
        assert_eq!(sample(schemas).0, expected);
    }

    #[test]
    fn each_type_has_an_example() {
        gives(
            "Whole: { type: object, properties: { name: { type: string }, born: { type: string, format: date }, age: { type: integer, minimum: 18 }, more: { type: number, exclusiveMinimum: 2 }, old: { type: integer, minimum: 0, exclusiveMinimum: true }, is: { type: boolean }, tags: { type: array, items: { type: [string, 'null'] } }, pair: { prefixItems: [{ type: integer }, { type: string }] }, id: { type: string, readOnly: true }, any: {}, map: { type: object, additionalProperties: true } } }",
            r#"{ "name": "string", "born": "2026-01-01", "age": 18, "more": 3, "old": 1, "is": true, "tags": [ "string" ], "pair": [ 0, "string" ], "map": {} }"#,
        );
    }

    #[test]
    fn what_the_document_says_goes_first() {
        gives(
            "Whole: { properties: { a: { type: string, example: x, default: y }, b: { type: string, examples: [z] }, c: { enum: [one, two] }, d: { const: 4 }, e: { $ref: '#/E', default: near }, f: { $ref: '#/E' } } }\nE: { type: string, example: far }",
            r#"{ "a": "x", "b": "z", "c": "one", "d": 4, "e": "near", "f": "far" }"#,
        );
    }

    #[test]
    fn all_of_is_together_and_one_of_is_the_first() {
        gives(
            "Whole: { allOf: [{ $ref: '#/Base' }, { properties: { b: { type: integer } } }], properties: { c: { type: boolean } } }\nBase: { properties: { a: { type: string } } }",
            r#"{ "a": "string", "b": 0, "c": true }"#,
        );
        gives(
            "Whole: { oneOf: [{ type: 'null' }, { $ref: '#/Cat' }, { $ref: '#/Dog' }], discriminator: { propertyName: kind, mapping: { dog: '#/Dog', cat: '#/Cat' } } }\nCat: { properties: { kind: { type: string }, claws: { type: integer } } }\nDog: { properties: { kind: { type: string } } }",
            r#"{ "kind": "cat", "claws": 0 }"#,
        );
        gives(
            "Whole: { anyOf: [{ $ref: '#/Gone' }, { type: integer }], description: x }",
            "0",
        );
        gives(
            "Whole: { properties: { a: { oneOf: [{ $ref: '#/Dog' }], discriminator: { propertyName: kind } } } }\nDog: { properties: { name: { type: string } } }",
            r#"{ "a": { "name": "string", "kind": "Dog" } }"#,
        );
    }

    #[test]
    fn what_has_itself_inside_stops() {
        gives(
            "Whole: { properties: { name: { type: string }, parent: { $ref: '#/Whole' }, children: { type: array, items: { $ref: '#/Whole' } }, all: { allOf: [{ $ref: '#/Whole' }] } } }",
            r#"{ "name": "string", "children": [] }"#,
        );
    }

    /// Each schema has ten of the next one: ten thousand million values.
    #[test]
    fn what_grows_without_end_is_cut() {
        for kind in ["properties", "allOf", "oneOf"] {
            let mut text = String::new();
            for n in 0..10 {
                let own = if n == 0 {
                    "Whole".to_owned()
                } else {
                    format!("S{n}")
                };
                let next = |m: usize| match kind {
                    "properties" => format!("p{m}: {{ $ref: '#/S{}' }}", n + 1),
                    // None of them can be made, so all are looked at.
                    _ => format!("{{ $ref: '#/S{}' }}", n + 1),
                };
                let ten = (0..10).map(next).collect::<Vec<_>>().join(", ");
                let (from, to) = if kind == "properties" {
                    ("{", "}")
                } else {
                    ("[", "]")
                };
                text.push_str(&format!("{own}: {{ {kind}: {from} {ten} {to} }}\n"));
            }
            text.push_str("S10: {}\n");
            let node = parsed(&text).unwrap_or_else(|error| panic!("{error}"));
            let documents = Documents::new(node, None, &[]);
            let mut samples = Samples::new(&documents, false, LARGEST);
            let started = cpu_time::ThreadTime::now();
            let _ = samples.of(documents.first().get("Whole").unwrap(), "");
            assert!(samples.is_cut, "{kind}");
            assert!(started.elapsed().as_secs() < 5, "{kind}");
        }
    }

    /// Each one has the next, and all of them have the ones that are not their own.
    #[test]
    fn schemas_that_have_each_other_have_an_example_that_can_be_read() {
        let mut text = String::new();
        for n in 0..30 {
            let own = if n == 0 {
                "Whole".to_owned()
            } else {
                format!("S{n}")
            };
            text.push_str(&format!(
                "{own}: {{ properties: {{ next: {{ $ref: '#/S{}' }}, name: {{ type: string }} }} }}\n",
                n + 1
            ));
        }
        let (made, _) = sample(&text);
        assert_eq!(made.matches("\"next\"").count(), DEEPEST_OBJECT);
        assert_eq!(made.matches("\"name\"").count(), DEEPEST_OBJECT + 1);
    }

    /// Thousands of things of which nothing is made, in a schema that a thousand fields have.
    #[test]
    fn what_comes_to_nothing_is_looked_at_too() {
        let all = |one: &str, n: usize| vec![one; n].join(",");
        let each = |says: &dyn Fn(usize) -> String, n: usize| {
            let all: Vec<String> = (0..n).map(|n| format!(r#""a{n}": {}"#, says(n))).collect();
            all.join(",")
        };
        let own = r##"{ "$ref": "#/S" }"##;
        let gone = r##"{ "$ref": "#/gone" }"##;
        for (what, says, fields) in [
            (
                "shapes that are not needed",
                format!(r#""oneOf": [{}]"#, all(r#"{ "type": "string" }"#, 120_000)),
                1_000,
            ),
            (
                "shapes that are nothing",
                format!(r#""oneOf": [{}]"#, all(r#"{ "type": "null" }"#, 120_000)),
                1_000,
            ),
            (
                "fields of the answers",
                format!(
                    r#""properties": {{ {} }}"#,
                    each(&|_| r#"{ "readOnly": true }"#.to_owned(), 120_000)
                ),
                1_000,
            ),
            (
                "parts that are not there",
                format!(r#""allOf": [{}]"#, all(gone, 10_000)),
                1_000,
            ),
            (
                "parts that have themselves",
                format!(r#""allOf": [{}]"#, all(own, 10_000)),
                1_000,
            ),
            (
                "types that are nothing",
                format!(r#""type": [{}, "string"]"#, all(r#""null""#, 500_000)),
                1_000,
            ),
            (
                "items that are not needed",
                format!(
                    r#""type": "array", "prefixItems": [{gone}, {}]"#,
                    all("{}", 1_000_000)
                ),
                1_000,
            ),
            (
                "fields that are not there, each its own",
                format!(
                    r#""properties": {{ {} }}"#,
                    each(&|n| format!(r##"{{ "$ref": "#/gone/{n}" }}"##), 60_000)
                ),
                1,
            ),
        ] {
            let fields: Vec<String> = (0..fields).map(|n| format!(r#""p{n}": {own}"#)).collect();
            let text = format!(
                r#"{{ "Whole": {{ "properties": {{ {} }} }}, "S": {{ {says} }} }}"#,
                fields.join(",")
            );
            let documents = Documents::new(parsed(&text).unwrap(), None, &[]);
            let mut samples = Samples::new(&documents, false, LARGEST);
            let started = cpu_time::ThreadTime::now();
            let _ = samples.of(documents.first().get("Whole").unwrap(), "");
            let took = started.elapsed();
            assert!(took.as_secs() < 5, "{what}: {took:?}");
        }
    }

    /// Schemas in schemas, each with thousands more after the next one.
    #[test]
    fn nothing_more_is_looked_at_when_there_is_no_more_room() {
        for kind in ["allOf", "oneOf"] {
            let more = vec!["{}"; 50_000].join(",");
            let one = |n: usize| {
                let next = n + 1;
                format!(r##""S{n}": {{ "{kind}": [{{ "$ref": "#/S{next}" }}, {more}] }}"##)
            };
            let all: Vec<String> = (0..30).map(one).collect();
            let text = format!(r#"{{ {}, "S30": {{}} }}"#, all.join(","));
            let documents = Documents::new(parsed(&text).unwrap(), None, &[]);
            let first = documents.first().get("S0").unwrap();
            let started = cpu_time::ThreadTime::now();
            for _ in 0..200 {
                let mut samples = Samples::new(&documents, false, 1_000);
                let _ = samples.of(first, "");
                assert!(samples.is_cut, "{kind}");
            }
            let took = started.elapsed();
            assert!(took.as_secs() < 5, "{kind}: {took:?}");
        }
    }

    /// The same in an example that is looked at beside its schema.
    #[test]
    fn what_has_no_secret_is_looked_at_too() {
        let look = |schema: &str, value: &Node, times: usize| {
            let text = format!(r#"{{ "Whole": {{ {schema} }} }}"#);
            let documents = Documents::new(parsed(&text).unwrap(), None, &[]);
            documents.passwords();
            let whole = documents.first().get("Whole").unwrap();
            let started = cpu_time::ThreadTime::now();
            let all = (0..times)
                .all(|_| Samples::new(&documents, false, LARGEST).mark(value, whole, "a"));
            let took = started.elapsed();
            assert!(took.as_secs() < 5, "{took:?}");
            all
        };
        // A long text that each one of thousands of schemas could say something of.
        let many = |n: usize| vec!["{}"; n].join(",");
        let long = Node::text("a".repeat(20_000));
        let lists = vec![r#"{ "items": {} }"#; 10_000].join(",");
        assert!(!look(&format!(r#""allOf": [{lists}]"#), &long, 1));
        // A list with less than what its schema says that is in it.
        let first = format!(r#""prefixItems": [{}]"#, many(200_000));
        assert!(look(&first, &Node::List(Vec::new()), 20_000));
    }

    /// The bytes of a file, in a field whose schema is only the name of another one.
    #[test]
    fn what_is_shared_is_looked_at_once() {
        let looked = |schema: &str, text: &str| {
            let own = format!(
                r##"{{ "Whole": {schema}, "File": {{ "type": "string", "format": "byte" }}, "User": {{ "properties": {{ "word": {{ "format": "password" }} }} }}, "Map": {{ "additionalProperties": {{ "format": "password" }} }} }}"##
            );
            let documents = Documents::new(parsed(&own).unwrap(), None, &[]);
            let mut samples = Samples::new(&documents, false, LARGEST);
            let whole = documents.first().get("Whole").unwrap();
            assert!(samples.mark(&Node::text(text), whole, "a"));
            (samples.taken(), samples.secret)
        };
        let long = "a".repeat(100_000);
        for schema in [
            r##"{ "$ref": "#/File" }"##,
            r##"{ "allOf": [{ "$ref": "#/File" }], "description": "x" }"##,
        ] {
            let (taken, _) = looked(schema, &long);
            assert!(taken < 1_000, "{schema}: {taken}");
        }
        // What the other one says is known all the same.
        for (to, text, secret) in [
            ("User", r#"{ "word": "x", "b": 1 }"#, "word"),
            ("User", "word=x", "a"),
            ("Map", r#"{ "b": "x" }"#, "b"),
            ("Map", "b=x", "b"),
        ] {
            for schema in [
                format!(r##"{{ "$ref": "#/{to}" }}"##),
                format!(r##"{{ "allOf": [{{ "$ref": "#/{to}" }}] }}"##),
            ] {
                let (_, found) = looked(&schema, text);
                assert!(found.contains(secret), "{schema} {text}: {found:?}");
            }
        }
    }

    /// A pattern that is too long to read is of any name, as one that cannot be read.
    #[test]
    fn a_pattern_that_is_not_read_is_of_any_name() {
        for (letters, is_one) in [(LONGEST_PATTERN, false), (LONGEST_PATTERN + 1, true)] {
            let pattern = "b".repeat(letters);
            let text = format!(
                r#"{{ "Whole": {{ "patternProperties": {{ "{pattern}": {{ "format": "password" }} }} }} }}"#
            );
            let documents = Documents::new(parsed(&text).unwrap(), None, &[]);
            let mut samples = Samples::new(&documents, false, LARGEST);
            let value = parsed(&format!(r#"{{ "a": "x", "{}": 1 }}"#, "c".repeat(80_000))).unwrap();
            assert!(samples.mark(&value, documents.first().get("Whole").unwrap(), ""));
            assert_eq!(samples.secret.contains("a"), is_one, "{letters}");
            // The names are read with each one.
            assert!(samples.taken() >= 80_000, "{}", samples.taken());
        }
    }

    /// It is told that there are more, also when the first one is cut.
    #[test]
    fn the_first_shape_is_made_and_the_others_are_told() {
        for (shapes, others) in [
            ("{ type: 'null' }, { type: string }", false),
            ("{ type: string }, { type: 'null' }", false),
            (
                "{ type: string }, { type: 'null' }, { type: integer }",
                true,
            ),
            ("{ $ref: '#/Gone' }, { type: string }", true),
            ("{ $ref: '#/Long' }, { type: string }", true),
        ] {
            let long = "x".repeat(LARGEST);
            let text = format!(
                "Whole: {{ oneOf: [{shapes}] }}\nLong: {{ properties: {{ a: {{ type: string }}, b: {{ example: {long} }} }} }}"
            );
            let documents = Documents::new(parsed(&text).unwrap(), None, &[]);
            let mut samples = Samples::new(&documents, false, LARGEST);
            let made = samples.of(documents.first().get("Whole").unwrap(), "");
            assert!(made.is_some(), "{shapes}");
            assert_eq!(samples.others.contains("oneOf"), others, "{shapes}");
            assert_eq!(samples.is_cut, shapes.contains("Long"), "{shapes}");
        }
    }

    #[test]
    fn a_long_example_is_cut_where_there_is_no_more_room() {
        let long = "x".repeat(LARGEST / 3);
        let text = format!("Whole: {{ example: [{long}, {long}, {long}, {long}] }}");
        let documents = Documents::new(parsed(&text).unwrap(), None, &[]);
        let mut samples = Samples::new(&documents, false, LARGEST);
        let made = samples.of(documents.first().get("Whole").unwrap(), "");
        assert!(samples.is_cut);
        assert!(matches!(made, Some(Node::List(list)) if list.len() == 2));
    }
}
