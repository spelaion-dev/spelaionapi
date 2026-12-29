//! XPath 1.0 over a body of XML, with `uppsala`. It reads nothing but the body: no file and no
//! address that the XML names.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use uppsala::dom::{NodeId, NodeKind};
use uppsala::{Document, Parser, XPathEvaluator, XPathValue, XmlError};

use super::xpath::{Checked, Parts, Prefix, check};
use super::{NotFound, PathProblem, Watch};

/// How many nodes a path can look at before it is asked again whether to stop: the library does
/// not stop by itself. Each time it starts from the beginning with more, so the ones before add a
/// tenth to it.
const LOOKS: [usize; 4] = [1_000_000, 10_000_000, 100_000_000, 1_000_000_000];

/// What the library says when it has looked at as many as it was let.
pub(super) const SPENT: &str = "node visit budget";

/// What every document has, without saying it.
const XML: &str = "http://www.w3.org/XML/1998/namespace";

static DECLARED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\sxmlns:([\w.-]+)\s*=\s*(?:"([^"<]*)"|'([^'<]*)')"#)
        .expect("a regular expression")
});

static ATTRIBUTES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\s([\w.:-]+)\s*=\s*(?:"[^"]*"|'[^']*')"#).expect("a regular expression")
});

#[derive(Debug, Clone)]
pub(super) struct XmlPath {
    text: String,
    prefixes: Vec<Prefix>,
    /// The library does not take these whole.
    parts: Option<Parts>,
}

/// Something that a path found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Piece {
    /// An element, a comment, an instruction or the whole document: where it is in the text.
    Markup(Range<usize>),
    /// What an attribute or a text says, or what an expression is worth.
    Text(String),
}

/// What the first `xmlns:prefix` of the text says.
fn namespace(text: &str, prefix: &str) -> Option<String> {
    if prefix == "xml" {
        return Some(XML.to_owned());
    }
    let mut declared = DECLARED.captures_iter(text);
    let found = declared.find(|found| &found[1] == prefix)?;
    let value = found.get(2).or_else(|| found.get(3))?;
    Some(value.as_str().replace("&amp;", "&"))
}

fn read(text: &str) -> Result<Document<'_>, NotFound> {
    Parser::new().parse(text).map_err(|error| match error {
        // It is well written, and goes past a limit of the library.
        XmlError::Parse(error) if error.message.contains("maximum depth") => NotFound::TooDeep,
        XmlError::WellFormedness(_)
        | XmlError::Namespace(_)
        | XmlError::XPath(_)
        | XmlError::Validation(_)
        | XmlError::UnexpectedEof
        | XmlError::Parse(_) => NotFound::Malformed,
    })
}

impl XmlPath {
    pub fn read(text: &str) -> Result<Self, PathProblem> {
        let Checked {
            text,
            prefixes,
            parts,
        } = check(text)?;
        Ok(Self {
            text,
            prefixes,
            parts,
        })
    }

    pub fn find(&self, text: &str, watch: &Watch) -> Result<Vec<Piece>, NotFound> {
        let mut evaluator = XPathEvaluator::new();
        for (prefix, at) in &self.prefixes {
            let namespace = namespace(text, prefix).ok_or_else(|| NotFound::Prefix {
                name: prefix.clone(),
                at: *at,
            })?;
            evaluator.add_namespace(prefix.as_str(), namespace);
        }
        let mut document = read(text)?;
        watch.now()?;
        document.prepare_xpath();
        let mut run = Run {
            document: &document,
            evaluator,
            watch,
        };
        let root = document.root();
        let value = match &self.parts {
            None => run.value(&self.text, root)?,
            Some(parts) => XPathValue::NodeSet(run.parts(&self.text, parts, root)?),
        };
        Ok(pieces(&document, &value))
    }
}

struct Run<'a, 'text> {
    document: &'a Document<'text>,
    evaluator: XPathEvaluator,
    watch: &'a Watch,
}

impl Run<'_, '_> {
    fn value(&mut self, path: &str, from: NodeId) -> Result<XPathValue, NotFound> {
        for most in LOOKS {
            self.watch.now()?;
            let evaluator = std::mem::take(&mut self.evaluator);
            self.evaluator = evaluator.with_max_node_visits(most);
            match self.evaluator.evaluate(self.document, from, path) {
                Ok(value) => return Ok(value),
                Err(XmlError::XPath(error)) if error.message.contains(SPENT) => {}
                Err(XmlError::XPath(error)) => return Err(not_run(error.message)),
                Err(error) => return Err(not_run(error.to_string())),
            }
        }
        Err(NotFound::TooMany)
    }

    fn parts(&mut self, path: &str, parts: &Parts, root: NodeId) -> Result<Vec<NodeId>, NotFound> {
        let nodes = |value| match value {
            XPathValue::NodeSet(nodes) => Ok(nodes),
            _ => Err(not_run("only nodes have others inside".to_owned())),
        };
        let mut found = nodes(self.value(&path[parts.from.clone()], root)?)?;
        for predicate in &parts.predicates {
            found = self.chosen(found, path[predicate.clone()].trim())?;
        }
        let Some(steps) = &parts.steps else {
            return Ok(found);
        };
        let steps = format!(".{}", &path[steps.clone()]);
        let mut inside = Vec::new();
        for node in found {
            inside.extend(nodes(self.value(&steps, node)?)?);
        }
        // One can be inside several. They are numbered as they come in the text, and the
        // attributes after all of them.
        inside.sort_by_cached_key(|id| match self.document.node_kind(*id) {
            Some(NodeKind::Attribute(..)) => {
                let element = self.document.parent(*id).unwrap_or(root);
                (element.index(), id.index())
            }
            _ => (id.index(), 0),
        });
        inside.dedup();
        Ok(inside)
    }

    /// The nodes that a predicate leaves of a list.
    fn chosen(&mut self, nodes: Vec<NodeId>, predicate: &str) -> Result<Vec<NodeId>, NotFound> {
        if predicate == "last()" {
            return Ok(nodes.last().copied().into_iter().collect());
        }
        if let Ok(position) = predicate.parse::<usize>() {
            let index = position.checked_sub(1);
            let node = index.and_then(|index| nodes.get(index));
            return Ok(node.copied().into_iter().collect());
        }
        // The library does not take which one of the list it is asked for.
        if predicate.contains("position") || predicate.contains("last") {
            return Err(not_run(format!("[{predicate}] after a bracket")));
        }
        let mut chosen = Vec::new();
        for (at, node) in nodes.into_iter().enumerate() {
            let is_chosen = match self.value(predicate, node)? {
                XPathValue::Number(number) => number == (at + 1) as f64,
                XPathValue::NodeSet(nodes) => !nodes.is_empty(),
                XPathValue::Boolean(is_true) => is_true,
                XPathValue::String(text) => !text.is_empty(),
            };
            if is_chosen {
                chosen.push(node);
            }
        }
        Ok(chosen)
    }
}

fn not_run(detail: String) -> NotFound {
    NotFound::NotRun { detail }
}

fn pieces(document: &Document<'_>, value: &XPathValue) -> Vec<Piece> {
    let XPathValue::NodeSet(nodes) = value else {
        return vec![Piece::Text(value.to_string_value(document))];
    };
    let piece = |id: &NodeId| {
        let text = || Piece::Text(XPathValue::NodeSet(vec![*id]).to_string_value(document));
        match document.node_kind(*id) {
            Some(
                NodeKind::Document
                | NodeKind::Element(_)
                | NodeKind::Comment(_)
                | NodeKind::ProcessingInstruction(_),
            ) => document.node_range(*id).map_or_else(text, Piece::Markup),
            Some(NodeKind::Text(_) | NodeKind::CData(_) | NodeKind::Attribute(..)) | None => text(),
        }
    };
    nodes.iter().map(piece).collect()
}

/// What an element says: its text and that of everything inside it. What cannot be read apart from
/// the rest is as it came.
pub(super) fn text_of(markup: &str) -> Cow<'_, str> {
    // Out of its document, a prefix may be one that nothing declares.
    let parser = Parser::with_namespace_aware(false);
    match parser.parse(markup) {
        Ok(document) => {
            let root = XPathValue::NodeSet(vec![document.root()]);
            Cow::Owned(root.to_string_value(&document))
        }
        Err(_) => Cow::Borrowed(markup),
    }
}

/// The way from the root to what is at `offset` of the text: `/shop`, `/item[2]`, `/@id`. Together
/// they are a path that finds it.
pub(super) fn steps_to(text: &str, offset: usize) -> Result<Option<Vec<String>>, NotFound> {
    let document = read(text)?;
    let has = |id: &NodeId| {
        document
            .node_range(*id)
            .is_some_and(|it| it.contains(&offset))
    };
    let mut steps = Vec::new();
    let mut inside = document.root();
    // Each one is inside the one before: this ends.
    loop {
        let children = document.children(inside);
        let elements = children
            .iter()
            .filter(|id| document.element(**id).is_some());
        let Some(child) = elements.copied().find(has) else {
            break;
        };
        let test = test_of(&document, text, child);
        let is_like = |id: &NodeId| test_of(&document, text, *id) == test;
        let alike: Vec<NodeId> = children.into_iter().filter(is_like).collect();
        let test = test.unwrap_or_default();
        steps.push(match alike.iter().position(|id| *id == child) {
            Some(at) if alike.len() > 1 => format!("/{test}[{}]", at + 1),
            Some(_) | None => format!("/{test}"),
        });
        inside = child;
    }
    if steps.is_empty() {
        return Ok(None);
    }
    steps.extend(attribute_at(&document, text, inside, offset));
    Ok(Some(steps))
}

/// How an element is asked for by its name. One whose namespace has no prefix, or another one here
/// than at the start of the text, is asked for by its name alone.
fn test_of(document: &Document<'_>, text: &str, id: NodeId) -> Option<String> {
    let name = &document.element(id)?.name;
    let local = &name.local_name;
    let Some(uri) = &name.namespace_uri else {
        return Some(local.to_string());
    };
    let prefix = name.prefix.as_deref().filter(|prefix| !prefix.is_empty());
    Some(match prefix {
        Some(prefix) if namespace(text, prefix).as_deref() == Some(uri) => {
            format!("{prefix}:{local}")
        }
        Some(_) | None => format!("*[local-name()='{local}']"),
    })
}

/// The attribute that is at `offset`, in the start of the element that has it.
fn attribute_at(document: &Document<'_>, text: &str, id: NodeId, offset: usize) -> Option<String> {
    let range = document.node_range(id)?;
    let children = document.children(id);
    let inside = children
        .first()
        .and_then(|first| document.node_range(*first));
    let end = inside.map_or(range.end, |inside| inside.start);
    let tag = text.get(range.start..end)?;
    let at = offset.checked_sub(range.start)?;
    let mut attributes = ATTRIBUTES.captures_iter(tag);
    let found = attributes.find(|found| found.get(0).is_some_and(|it| it.range().contains(&at)))?;
    let name = &found[1];
    // Where a namespace is said is no attribute.
    (name != "xmlns" && !name.starts_with("xmlns:")).then(|| format!("/@{name}"))
}
