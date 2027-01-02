//! The body of a request: the first of the types that the document has, with its example or one
//! made of its schema. A file is never named by the document: the person chooses it.

use super::documents::{At, parsed};
use super::node::{Fields, Node, as_json, as_xml, names_in_xml, on_one_line};
use super::reader::{Reader, TooMuch, is_worth};
use super::samples::{LARGEST, Samples, said_by};
use crate::collections::{Body, Content, Part, Request, with_lf};
use crate::postman::{What, for_people};
use crate::secrets::Said;

/// What a file that has to be chosen is called.
const CHOOSE: &str = "choose-a-file";

/// How a type of body is written here, the one that is chosen first before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Json,
    Form,
    Multipart,
    Xml,
    /// A JSON on each line.
    Lines,
    Text,
    File,
    /// Parts with no name, which have no place here.
    Parts,
}

impl Kind {
    pub fn of(media: &str) -> Self {
        let media = essence(media);
        match media.as_str() {
            "application/json" | "text/json" | "*/*" | "application/*" => Self::Json,
            "application/x-www-form-urlencoded" => Self::Form,
            "multipart/form-data" => Self::Multipart,
            "application/xml" | "text/xml" => Self::Xml,
            "application/jsonl"
            | "application/jsonlines"
            | "application/ndjson"
            | "application/x-jsonlines"
            | "application/x-ndjson" => Self::Lines,
            _ if media.ends_with("+json") => Self::Json,
            _ if media.starts_with("multipart/") => Self::Parts,
            _ if media.starts_with("image/") => Self::File,
            _ if media.ends_with("+xml") => Self::Xml,
            _ if media.starts_with("text/") => Self::Text,
            _ => Self::File,
        }
    }

    /// The type that goes with a body of this kind when nothing else says it.
    const fn own_type(self) -> Option<&'static str> {
        match self {
            Self::Json => Some("application/json"),
            Self::Form => Some("application/x-www-form-urlencoded"),
            Self::Multipart => Some("multipart/form-data"),
            Self::Xml => Some("application/xml"),
            Self::Lines | Self::Text | Self::File | Self::Parts => None,
        }
    }
}

/// The type alone, without its parameters.
fn essence(media: &str) -> String {
    let own = media.split(';').next().unwrap_or(media);
    own.trim().to_lowercase()
}

impl<'a> Reader<'a> {
    pub fn body(
        &mut self,
        request: &mut Request,
        says: At<'a>,
        place: &[String],
    ) -> Result<(), TooMuch> {
        let Some(says) = says.get("requestBody") else {
            return Ok(());
        };
        let Some(says) = self.follow(says, place)? else {
            return Ok(());
        };
        let all: Vec<(&str, At<'a>)> = says.fields("content").collect();
        // The first one of the kind that is written best here.
        let Some((media, chosen)) = all.iter().min_by_key(|(media, _)| Kind::of(media)) else {
            return Ok(());
        };
        for (other, _) in all.iter().filter(|(other, _)| other != media) {
            self.leave_other(place, other)?;
        }
        let kind = Kind::of(media);
        // It can be a reference too, since 3.2.
        let chosen = &self.follow(*chosen, place)?.unwrap_or(*chosen);
        let is_xml = kind == Kind::Xml;
        let mut own = Samples::new(self.documents, is_xml, LARGEST);
        let written = self.example(*chosen, kind, &mut own, place)?;
        let mut written = self.of_kind(kind, written, place)?;
        let schema = chosen.get("schema");
        // It also says which fields are a file or a secret, when there is an example.
        let mut samples = Samples::new(self.documents, is_xml, self.room());
        let mut made = schema.and_then(|schema| samples.of(schema, ""));
        // What each one of a stream is.
        let each = chosen.get("itemSchema");
        let is_a_text =
            |made: &Option<Node>| made.as_ref().is_some_and(|it| it.as_text().is_some());
        let mut is_text = is_a_text(&made);
        if let Some(each) = each.filter(|_| schema.is_none()) {
            if kind == Kind::Lines {
                let one = samples.of(each, "");
                is_text = is_a_text(&one);
                // Its example can be a text too, with the JSON of the line.
                let one = self.of_kind(Kind::Json, one, place)?;
                made = one.map(|one| Node::List(vec![one]));
            } else if written.is_none() {
                self.leave_part(place, "itemSchema")?;
            }
        }
        let is_yaml = is_yaml(media);
        let mut is_written = false;
        if let Some(node) = &written
            && !own.mark_body(node, [schema, each], is_yaml)
        {
            own.is_cut = true;
            written = None;
        }
        let node = match written {
            Some(node) => {
                is_written = true;
                samples.secret.append(&mut own.secret);
                Some(node)
            }
            None => {
                // The one that a schema has is written in as many ways, and what it has inside is
                // known only once it is read.
                let made = self.of_kind(kind, made, place)?;
                let is_known = match &made {
                    Some(node) if is_text || each.is_some() => {
                        samples.mark_body(node, [schema, each], is_yaml)
                    }
                    Some(_) | None => true,
                };
                samples.is_cut |= !is_known;
                made.filter(|_| is_known)
            }
        };
        self.spend(own.taken() + samples.taken())?;
        if own.is_cut || (!is_written && samples.is_cut) {
            self.leave_out(place, What::BodyCut)?;
        }
        if !is_written {
            for other in &samples.others {
                self.leave_other(place, other)?;
            }
        }
        for lost in std::mem::take(&mut samples.lost) {
            self.lose(place, lost)?;
        }
        let root = root(
            schema,
            self.documents.follow(schema.unwrap_or(*chosen)).ok(),
        );
        let mut names = samples.secret.clone();
        if names.contains("") && is_xml {
            names.insert(root.clone());
        }
        let names = self.also(names);
        let mut needs_type = kind.own_type().is_none_or(|own| own != essence(media));
        request.body = Some(match kind {
            Kind::Json => Body::Json(self.json(node, &samples)?),
            Kind::Xml => Body::Xml(self.xml(&root, node, &samples, place)?),
            Kind::Form => Body::Form {
                fields: self.form(
                    as_fields(node),
                    &samples.secret,
                    chosen.get("encoding"),
                    schema,
                    place,
                )?,
            },
            Kind::Multipart => Body::Multipart {
                parts: self.parts(as_fields(node), *chosen, &samples, place)?,
            },
            Kind::Lines => Body::Text(self.lines(node, &samples, place)?),
            Kind::Text => Body::Text(self.text(node, &samples, is_yaml, place)?),
            Kind::Parts => {
                self.leave_part(place, &essence(media))?;
                self.leave_out(place, What::File(CHOOSE.to_owned()))?;
                Body::File {
                    file: CHOOSE.to_owned(),
                }
            }
            Kind::File => match node {
                // Lines of JSON, a YAML: something that is written.
                Some(node) if !samples.is_file => {
                    Body::Text(self.text(Some(node), &samples, is_yaml, place)?)
                }
                Some(_) | None => {
                    self.leave_out(place, What::File(CHOOSE.to_owned()))?;
                    Body::File {
                        file: CHOOSE.to_owned(),
                    }
                }
            },
        });
        self.no_longer(&names);
        if essence(media) == "text/plain" {
            needs_type = false;
        }
        if needs_type {
            self.content_type(request, media, place)?;
        }
        Ok(())
    }

    /// The example `node` as a body of this `kind` is read. `None`: it is no such thing, which is
    /// told.
    pub fn of_kind(
        &mut self,
        kind: Kind,
        node: Option<Node>,
        place: &[String],
    ) -> Result<Option<Node>, TooMuch> {
        let is_form = match kind {
            Kind::Form | Kind::Multipart => true,
            Kind::Json => false,
            Kind::Xml | Kind::Lines | Kind::Text | Kind::File | Kind::Parts => return Ok(node),
        };
        let node = match node {
            // Many write the example of a JSON as a text that has it.
            Some(Node::Text(text)) if text.trim_start().starts_with(['{', '[']) => {
                Some(parsed(&text).unwrap_or(Node::Text(text)))
            }
            Some(Node::Text(text)) if kind == Kind::Form && text.contains('=') => {
                Some(Node::Fields(of_a_form(&text)))
            }
            node => node,
        };
        match node {
            Some(Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) | Node::List(_))
                if is_form =>
            {
                self.leave_part(place, "example")?;
                Ok(None)
            }
            node => Ok(node),
        }
    }

    /// The example that the document has of a body, or the first of them.
    pub fn example(
        &mut self,
        media: At<'a>,
        kind: Kind,
        samples: &mut Samples<'a>,
        place: &[String],
    ) -> Result<Option<Node>, TooMuch> {
        if let Some(own) = media.get("example") {
            return Ok(samples.copy(own.node));
        }
        let mut found = None;
        for (name, example) in media.fields("examples") {
            if found.is_some() {
                self.leave_other(place, name)?;
                continue;
            }
            let Some(example) = self.follow(example, place)? else {
                continue;
            };
            // Of what is written as people see it, what the document wrote is nearer.
            let is_text = match kind {
                Kind::Json | Kind::Form | Kind::Multipart | Kind::Lines => false,
                Kind::Xml | Kind::Text | Kind::File | Kind::Parts => true,
            };
            match (said_by(example, is_text), example.text("externalValue")) {
                // Its parts cannot be told from what is between them.
                (Some((_, true)), _) if kind == Kind::Multipart => {
                    self.leave_other(place, name)?;
                }
                (Some((value, is_written)), _) => {
                    found = match samples.copy(value) {
                        Some(Node::Text(text)) if is_written && kind == Kind::Json => {
                            Some(serde_json::from_str(&text).unwrap_or(Node::Text(text)))
                        }
                        found => found,
                    };
                }
                (None, Some(elsewhere)) => {
                    let elsewhere = self.shown(elsewhere);
                    self.leave_out(place, What::Elsewhere(elsewhere))?;
                }
                (None, None) => {}
            }
        }
        Ok(found)
    }

    fn json(&mut self, node: Option<Node>, samples: &Samples<'a>) -> Result<Content, TooMuch> {
        let Some(node) = node else {
            return Ok(text_of(String::new(), true));
        };
        let said = &self.taken_out.said;
        let node = passwords_as_texts(node, said.contains(""), said);
        let text = as_json(&node, &mut self.instead_in(&samples.secret));
        self.made(&text)
    }

    fn xml(
        &mut self,
        name: &str,
        node: Option<Node>,
        samples: &Samples<'a>,
        place: &[String],
    ) -> Result<Content, TooMuch> {
        match node {
            Some(Node::Text(text)) if text.trim_start().starts_with('<') => {
                // Nothing says which of its names it would be.
                if samples.secret.contains("") {
                    return Ok(text_of(self.secret(""), true));
                }
                self.given(&text, place)
            }
            Some(node) => {
                self.can_write(names_in_xml(name, &node))?;
                let text = as_xml(name, &node, &mut self.instead_in(&samples.secret));
                self.made(&text)
            }
            None => Ok(text_of(String::new(), true)),
        }
    }

    /// Each one of a list on a line of its own.
    fn lines(
        &mut self,
        node: Option<Node>,
        samples: &Samples<'a>,
        place: &[String],
    ) -> Result<Content, TooMuch> {
        let all = match node {
            Some(Node::List(all)) => all,
            Some(Node::Text(_)) | None => return self.text(node, samples, false, place),
            Some(one) => vec![one],
        };
        let mut text = String::new();
        for one in all {
            let said = &self.taken_out.said;
            let one = passwords_as_texts(one, said.contains(""), said);
            let json = as_json(&one, &mut self.instead_in(&samples.secret));
            text.push_str(&on_one_line(&json));
            text.push('\n');
        }
        self.made(&text)
    }

    fn text(
        &mut self,
        node: Option<Node>,
        samples: &Samples<'a>,
        is_yaml: bool,
        place: &[String],
    ) -> Result<Content, TooMuch> {
        let node = match node {
            Some(node @ (Node::Fields(_) | Node::List(_))) => {
                return self.json(Some(node), samples);
            }
            Some(node) => node,
            None => return Ok(text_of(String::new(), true)),
        };
        let text = node.plain();
        if samples.secret.contains("") && is_worth(&text) {
            return Ok(text_of(self.secret(""), true));
        }
        // A value can be in the lines after its name: with a secret, it is written as the JSON
        // that says the same, which is a YAML too.
        if is_yaml
            && let Some(says) = says_inside(&node, true)
            && self.has_secret("", &says, true)
        {
            return self.json(Some(says), samples);
        }
        self.given(&text, place)
    }

    /// `text`, which the document has as it is, with a variable for each secret in it.
    fn given(&mut self, text: &str, place: &[String]) -> Result<Content, TooMuch> {
        self.spend(text.len())?;
        self.clean(text)?;
        let text = with_lf(text);
        let now = self.taken_out.text(&mut self.names, &text);
        if !text.contains("{{") {
            return Ok(text_of(now, true));
        }
        // What the document wrote so is sent so. With a secret there too, one of the two would
        // be sent as what it is not.
        if now == text {
            return Ok(text_of(text, false));
        }
        self.leave_out(place, What::Braces)?;
        Ok(text_of(String::new(), true))
    }

    /// The same of what was written here, where each variable is one of ours.
    fn made(&mut self, text: &str) -> Result<Content, TooMuch> {
        self.spend(text.len())?;
        self.clean(text)?;
        Ok(text_of(self.taken_out.text(&mut self.names, text), true))
    }

    fn parts(
        &mut self,
        fields: Fields,
        media: At<'a>,
        samples: &Samples<'a>,
        place: &[String],
    ) -> Result<Vec<Part>, TooMuch> {
        let mut values = Fields::new();
        let mut files = Vec::new();
        for (name, value) in fields {
            if samples.files.contains(&name) {
                files.push(name);
            } else {
                values.insert(name, value);
            }
        }
        let mut parts = Vec::new();
        for row in self.form(values, &samples.secret, None, None, place)? {
            parts.push(self.part(row, media)?);
        }
        for name in files {
            // Its name is looked at as any other.
            let row = self.form(
                Fields::from_iter([(name, Node::Null)]),
                &samples.secret,
                None,
                None,
                place,
            )?;
            for row in row {
                self.leave_out(place, What::File(CHOOSE.to_owned()))?;
                parts.push(Part {
                    value: None,
                    file: Some(CHOOSE.to_owned()),
                    ..self.part(row, media)?
                });
            }
        }
        Ok(parts)
    }

    /// The part `row` of a body, with the type that `media` says that it has.
    fn part(&mut self, row: crate::collections::Row, media: At<'a>) -> Result<Part, TooMuch> {
        let own = media.get("encoding").and_then(|all| all.get(&row.name));
        let own = own.and_then(|own| own.text("contentType"));
        // It is kept in each request that has it.
        self.keep(own.map_or(0, str::len))?;
        let is_one =
            |own: &&str| !own.contains([',', '*', '{', '\n', '\r']) && for_people(own) == **own;
        Ok(Part {
            content_type: own.filter(is_one).map(|own| own.trim().to_owned()),
            name: row.name,
            value: row.value,
            file: None,
            enabled: row.enabled,
            description: row.description,
        })
    }
}

fn text_of(text: String, variables: bool) -> Content {
    Content::Text { text, variables }
}

/// `node`, which `is_one` of the `passwords` or not, with a text in each field that is one: a YAML
/// with no quotes has a number there.
fn passwords_as_texts(node: Node, is_one: bool, passwords: &Said) -> Node {
    match node {
        Node::Number(number) if is_one => Node::Text(number.to_string()),
        Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) => node,
        Node::List(list) => {
            let one = |node| passwords_as_texts(node, is_one, passwords);
            Node::List(list.into_iter().map(one).collect())
        }
        Node::Fields(fields) => {
            let one = |(name, node): (String, Node)| {
                let node = passwords_as_texts(node, passwords.contains(&name), passwords);
                (name, node)
            };
            Node::Fields(fields.into_iter().map(one).collect())
        }
    }
}

fn is_yaml(media: &str) -> bool {
    let media = essence(media);
    media.ends_with("yaml") || media.ends_with("yml")
}

/// What the text `node` says, when it is a JSON or a YAML with something inside.
pub(super) fn says_inside(node: &Node, is_yaml: bool) -> Option<Node> {
    let text = node.as_text()?;
    let can_be = is_yaml || text.trim_start().starts_with(['{', '[']);
    let says = can_be.then(|| parsed(text).ok()).flatten()?;
    matches!(says, Node::Fields(_) | Node::List(_)).then_some(says)
}

/// What each line of the text `node` says, when all of them are a JSON.
pub(super) fn lines_of(node: &Node) -> Option<Node> {
    let lines = node
        .as_text()?
        .lines()
        .filter(|line| !line.trim().is_empty());
    let lines = lines.map(|line| serde_json::from_str(line).ok());
    lines.collect::<Option<Vec<Node>>>().map(Node::List)
}

/// The fields of a form that is written as it is sent.
pub(super) fn of_a_form(text: &str) -> Fields {
    let mut fields = Fields::new();
    for (name, value) in url::form_urlencoded::parse(text.trim().as_bytes()) {
        let value = Node::Text(value.into_owned());
        match fields.entry(name.into_owned()) {
            indexmap::map::Entry::Vacant(free) => {
                free.insert(value);
            }
            indexmap::map::Entry::Occupied(mut there) => match there.get_mut() {
                Node::List(all) => all.push(value),
                first => {
                    let one = std::mem::replace(first, Node::Null);
                    *first = Node::List(vec![one, value]);
                }
            },
        }
    }
    fields
}

pub(super) fn as_fields(node: Option<Node>) -> Fields {
    match node {
        Some(Node::Fields(fields)) => fields,
        Some(Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) | Node::List(_))
        | None => Fields::new(),
    }
}

/// What the first element of an XML is called: what its schema says, or the name that the
/// schema has.
fn root(schema: Option<At<'_>>, ends: Option<At<'_>>) -> String {
    let named = ends.and_then(|ends| ends.get("xml")?.text("name"));
    let reference = schema.and_then(|schema| schema.text("$ref"));
    let last = reference.and_then(|reference| reference.rsplit('/').next());
    named.or(last).unwrap_or("root").to_owned()
}
