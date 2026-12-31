//! What a JSON or a YAML says, with its fields in the order in which they are written: the body
//! of a request is read by people, and the name of something comes before the rest of it.

use std::fmt;

use indexmap::IndexMap;
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Number;

pub(crate) type Fields = IndexMap<String, Node>;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Node {
    Null,
    Bool(bool),
    Number(Number),
    Text(String),
    List(Vec<Node>),
    Fields(Fields),
}

impl Node {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    pub fn get(&self, field: &str) -> Option<&Self> {
        match self {
            Self::Fields(fields) => fields.get(field),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::Text(_) | Self::List(_) => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::List(_) | Self::Fields(_) => None,
        }
    }

    /// What it is written as where there are only texts: a parameter, or a field of a form.
    pub fn plain(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(is) => is.to_string(),
            Self::Number(number) => number.to_string(),
            Self::Text(text) => text.clone(),
            Self::List(_) | Self::Fields(_) => as_json(self, &mut |_, _| None),
        }
    }
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        from.deserialize_any(Reads)
    }
}

struct Reads;

impl<'de> Visitor<'de> for Reads {
    type Value = Node;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a value")
    }

    fn visit_unit<E>(self) -> Result<Node, E> {
        Ok(Node::Null)
    }

    fn visit_none<E>(self) -> Result<Node, E> {
        Ok(Node::Null)
    }

    fn visit_some<D: Deserializer<'de>>(self, from: D) -> Result<Node, D::Error> {
        Node::deserialize(from)
    }

    fn visit_bool<E>(self, is: bool) -> Result<Node, E> {
        Ok(Node::Bool(is))
    }

    fn visit_i64<E>(self, number: i64) -> Result<Node, E> {
        Ok(Node::Number(number.into()))
    }

    fn visit_u64<E>(self, number: u64) -> Result<Node, E> {
        Ok(Node::Number(number.into()))
    }

    fn visit_f64<E>(self, number: f64) -> Result<Node, E> {
        // Neither an infinity nor what is no number can be written in a JSON.
        Ok(Number::from_f64(number).map_or(Node::Null, Node::Number))
    }

    fn visit_str<E>(self, text: &str) -> Result<Node, E> {
        Ok(Node::text(text))
    }

    fn visit_string<E>(self, text: String) -> Result<Node, E> {
        Ok(Node::Text(text))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut from: A) -> Result<Node, A::Error> {
        let mut list = Vec::new();
        while let Some(one) = from.next_element()? {
            list.push(one);
        }
        // There can be a million of them, each with room for more than it has.
        list.shrink_to_fit();
        Ok(Node::List(list))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut from: A) -> Result<Node, A::Error> {
        let mut fields = Fields::new();
        while let Some((name, value)) = from.next_entry::<String, Node>()? {
            fields.insert(name, value);
        }
        fields.shrink_to_fit();
        Ok(Node::Fields(fields))
    }
}

/// `node` as a JSON for people. `instead` is asked for each text that a field has, by the name of
/// the field, and says the variable that is written there: what a text has of its own is never
/// one, as `{{` is written in another way that says the same.
pub(super) fn as_json(
    node: &Node,
    instead: &mut dyn FnMut(&str, &str) -> Option<String>,
) -> String {
    let mut written = String::new();
    write_json(node, "", 0, instead, &mut written);
    written
}

fn write_json(
    node: &Node,
    name: &str,
    inside: usize,
    instead: &mut dyn FnMut(&str, &str) -> Option<String>,
    to: &mut String,
) {
    let line = |inside: usize, to: &mut String| {
        to.push('\n');
        to.extend(std::iter::repeat_n("  ", inside));
    };
    match node {
        Node::Null => to.push_str("null"),
        Node::Bool(is) => to.push_str(if *is { "true" } else { "false" }),
        Node::Number(number) => to.push_str(&number.to_string()),
        Node::Text(text) => match instead(name, text) {
            Some(variable) => {
                to.push('"');
                to.push_str(&variable);
                to.push('"');
            }
            None => to.push_str(&quoted(text)),
        },
        Node::List(list) if list.is_empty() => to.push_str("[]"),
        Node::List(list) => {
            to.push('[');
            for (at, one) in list.iter().enumerate() {
                if at > 0 {
                    to.push(',');
                }
                line(inside + 1, to);
                write_json(one, name, inside + 1, instead, to);
            }
            line(inside, to);
            to.push(']');
        }
        Node::Fields(fields) if fields.is_empty() => to.push_str("{}"),
        Node::Fields(fields) => {
            to.push('{');
            for (at, (name, value)) in fields.iter().enumerate() {
                if at > 0 {
                    to.push(',');
                }
                line(inside + 1, to);
                to.push_str(&quoted(name));
                to.push_str(": ");
                write_json(value, name, inside + 1, instead, to);
            }
            line(inside, to);
            to.push('}');
        }
    }
}

/// The same JSON on one line: no text of a JSON has a line break of its own.
pub(super) fn on_one_line(json: &str) -> String {
    json.split('\n').map(str::trim_start).collect()
}

/// `text` as a string of a JSON, where no two braces are together.
fn quoted(text: &str) -> String {
    let written = serde_json::Value::from(text).to_string();
    written.replace("{{", "{\\u007b")
}

/// What starts the name of a field that is an attribute in an XML.
pub(super) const ATTRIBUTE: char = '@';
/// What starts the name of one that is the text of its element, beside its attributes.
pub(super) const TEXT: char = '#';

/// `node` as the element `name` of an XML, for people, with `instead` as in a JSON.
pub(super) fn as_xml(
    name: &str,
    node: &Node,
    instead: &mut dyn FnMut(&str, &str) -> Option<String>,
) -> String {
    let mut written = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n".to_owned();
    write_xml(name, node, 0, instead, &mut written);
    written
}

/// The letters of all the names in the XML of `node`: each one of a list has the name of the list,
/// which is only once in `node`.
pub(super) fn names_in_xml(name: &str, node: &Node) -> usize {
    let mut all: usize = 0;
    let mut left = vec![(name, node)];
    while let Some((name, node)) = left.pop() {
        match node {
            Node::List(list) => left.extend(list.iter().map(|one| (name, one))),
            Node::Fields(fields) => {
                all = all.saturating_add(2 * name.len());
                left.extend(fields.iter().map(|(name, one)| (name.as_str(), one)));
            }
            Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) => {
                all = all.saturating_add(2 * name.len());
            }
        }
    }
    all
}

fn write_xml(
    name: &str,
    node: &Node,
    inside: usize,
    instead: &mut dyn FnMut(&str, &str) -> Option<String>,
    to: &mut String,
) {
    if let Node::List(list) = node {
        for one in list {
            write_xml(name, one, inside, instead, to);
        }
        return;
    }
    let element = as_element(name);
    let mut worth = |name: &str, node: &Node| {
        let text = node.plain();
        instead(name, &text).unwrap_or_else(|| escaped(&text))
    };
    to.extend(std::iter::repeat_n("  ", inside));
    to.push('<');
    to.push_str(&element);
    let Node::Fields(fields) = node else {
        let value = worth(name, node);
        to.push_str(&format!(">{value}</{element}>\n"));
        return;
    };
    let mut children = Vec::new();
    for (name, value) in fields {
        match name.strip_prefix(ATTRIBUTE) {
            Some(name) => {
                let value = worth(name, value);
                to.push_str(&format!(" {}=\"{value}\"", as_element(name)));
            }
            None => children.push((name, value)),
        }
    }
    if children.is_empty() {
        to.push_str("/>\n");
        return;
    }
    if let [(name, value)] = children.as_slice()
        && let Some(name) = name.strip_prefix(TEXT)
    {
        let value = worth(name, value);
        to.push_str(&format!(">{value}</{element}>\n"));
        return;
    }
    to.push_str(">\n");
    for (name, value) in children {
        match name.strip_prefix(TEXT) {
            Some(name) => {
                let text = value.plain();
                let text = instead(name, &text).unwrap_or_else(|| escaped(&text));
                to.extend(std::iter::repeat_n("  ", inside + 1));
                to.push_str(&text);
                to.push('\n');
            }
            None => write_xml(name, value, inside + 1, instead, to),
        }
    }
    to.extend(std::iter::repeat_n("  ", inside));
    to.push_str(&format!("</{element}>\n"));
}

/// `name` as an XML can have it.
fn as_element(name: &str) -> String {
    let is_of_one = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':');
    let own: String = name
        .chars()
        .map(|c| if is_of_one(c) { c } else { '_' })
        .collect();
    if own.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        own
    } else {
        format!("_{own}")
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace("{{", "{&#123;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Node {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_body_is_written_in_the_order_in_which_it_was_read() {
        let text = "{\n  \"name\": \"Ana\",\n  \"at\": [\n    1,\n    2.5,\n    {}\n  ],\n  \"b\": null\n}";
        assert_eq!(as_json(&read(text), &mut |_, _| None), text);
        let yaml: Node = crate::importing::yaml::read("z: 1\na: [x]\n200: true\n").unwrap();
        let written = as_json(&yaml, &mut |_, _| None);
        assert_eq!(read(&written), read(r#"{"z":1,"a":["x"],"200":true}"#));
        assert!(written.find("\"z\"") < written.find("\"a\""));
    }

    /// Whatever a text says, no variable of the person's is sent because of it.
    #[test]
    fn what_a_text_says_is_never_a_variable() {
        let node = read(r#"{"a {{b}}": "{{token}} {{{x}}} {{{{"}"#);
        let written = as_json(&node, &mut |_, _| None);
        assert!(!written.contains("{{"), "{written}");
        assert_eq!(read(&written), node);
        let written = as_xml("a", &node, &mut |_, _| None);
        assert!(!written.contains("{{"), "{written}");
    }

    /// What is counted before it is written is what is written.
    #[test]
    fn what_is_written_is_known_before() {
        let node = read(
            r#"{"names": [["x", "y"], {"aaa": 1}, []], "b": {}, "cc": [{"d": [null, true]}]}"#,
        );
        let written = as_xml("root", &node, &mut |_, _| Some(String::new()));
        let written = written.split_once('\n').unwrap().1;
        let letters = written.chars().filter(|c| c.is_alphabetic()).count();
        // One that is empty is closed where it starts.
        assert_eq!(names_in_xml("root", &node), letters + "b".len());
    }

    /// There can be a million of them.
    #[test]
    fn what_is_read_has_no_room_for_more() {
        let Node::Fields(fields) = read(r#"{"a": [1]}"#) else {
            panic!("it is an object");
        };
        assert_eq!(fields.capacity(), 1);
        let Some(Node::List(list)) = fields.get("a") else {
            panic!("it is a list");
        };
        assert_eq!(list.capacity(), 1);
    }

    #[test]
    fn a_field_is_given_its_variable_wherever_it_is() {
        let node = read(r#"{"pass": "x", "many": {"pass": ["y", 1]}}"#);
        let mut ask = |name: &str, _: &str| (name == "pass").then(|| "{{mine}}".to_owned());
        let written = as_json(&node, &mut ask);
        assert_eq!(written.matches("\"{{mine}}\"").count(), 2, "{written}");
    }

    #[test]
    fn an_xml_has_its_elements_and_its_attributes() {
        let node = read(r#"{"@id": 1, "name": "A & <b>", "photo url": ["x", "y"], "none": {}}"#);
        assert_eq!(
            as_xml("pet", &node, &mut |_, _| None),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<pet id=\"1\">\n  <name>A &amp; &lt;b&gt;</name>\n  <photo_url>x</photo_url>\n  <photo_url>y</photo_url>\n  <none/>\n</pet>\n"
        );
    }
}
