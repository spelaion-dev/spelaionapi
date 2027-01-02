//! What a request sends in its address and in its headers. A parameter has the value that the
//! document gives as an example, or none: nothing is made up. One that is not required is there,
//! and is not sent.

use std::collections::{BTreeSet, HashSet, VecDeque};

use indexmap::IndexMap;

use super::bodies::{Kind, as_fields, of_a_form};
use super::documents::{At, decoded};
use super::node::{Fields, Node};
use super::reader::{Reader, Says, TooMuch, has_secret};
use super::samples::{LARGEST, Samples, kind, said_by};
use crate::collections::{Request, Row, is_variable_name};
use crate::postman::What;
use crate::secrets::Said;

/// The headers that a parameter cannot say, as OpenAPI has it: the body and who sends it do.
const NOT_A_PARAMETER: [&str; 3] = ["accept", "content-type", "authorization"];

/// A path as an address here has it, and its query, which some documents write there.
pub(super) struct Path {
    pub url: String,
    pub query: Option<String>,
    pub has_fragment: bool,
    /// The names in it, each as the document has it, with what it is called here.
    pub names: indexmap::IndexMap<String, String>,
}

impl Path {
    pub fn read(path: &str) -> Self {
        let (path, fragment) = path.split_once('#').unwrap_or((path, ""));
        let (path, query) = match path.split_once('?') {
            Some((path, query)) => (path, Some(query.to_owned())),
            None => (path, None),
        };
        let mut read = Self {
            url: "/".to_owned(),
            query,
            has_fragment: !fragment.is_empty(),
            names: indexmap::IndexMap::new(),
        };
        let mut taken = Taken::default();
        let mut rest = path.trim_start_matches('/');
        while let Some(at) = rest.find(['{', '}']) {
            read.url.push_str(&rest[..at]);
            let after = &rest[at + 1..];
            let is_open = rest[at..].starts_with('{');
            // Only up to what cannot be in a name: there can be thousands of braces that never close.
            let name = after
                .find(['{', '}', '/'])
                .filter(|end| is_open && *end > 0 && after[*end..].starts_with('}'))
                .map(|end| (&after[..end], &after[end + 1..]));
            // A brace that is no name's is sent as one.
            let Some((name, after)) = name else {
                read.url.push_str(if is_open { "%7B" } else { "%7D" });
                rest = after;
                continue;
            };
            let own = read.names.entry(name.to_owned());
            let own = own.or_insert_with(|| taken.new_one(name));
            read.url.push_str(&format!("{{{own}}}"));
            rest = after;
        }
        read.url.push_str(rest);
        read
    }
}

/// The names that a path has here already. Thousands of the document can be the same one here
/// (`{é}` and `{ñ}` are `_`), so none is looked for twice.
#[derive(Default)]
struct Taken {
    names: std::collections::HashSet<String>,
    /// The last number that was tried after each one: those before it are taken.
    tried: std::collections::HashMap<String, usize>,
}

impl Taken {
    /// What the name `name` of the document, which was not seen yet, is called here.
    fn new_one(&mut self, name: &str) -> String {
        let one = |c: char| {
            let stays = c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
            if stays { c } else { '_' }
        };
        let base: String = name.chars().map(one).collect();
        let mut own = base.clone();
        while !is_variable_name(&own) || self.names.contains(&own) {
            let tried = self.tried.entry(base.clone()).or_insert(1);
            *tried += 1;
            own = format!("{base}_{tried}");
        }
        self.names.insert(own.clone());
        own
    }
}

/// How the values of a list or of an object are written.
struct Style {
    /// Each one in a row of its own.
    explodes: bool,
    between: &'static str,
    /// `name[field]`.
    is_deep: bool,
}

impl Style {
    fn of(says: At<'_>, is_in_query: bool) -> Self {
        let style = says.text("style").unwrap_or("form");
        let explode = says
            .get("explode")
            .map(|says| says.node == &Node::Bool(true));
        Self {
            explodes: is_in_query && explode.unwrap_or(style == "form"),
            between: match style {
                "spaceDelimited" => " ",
                "pipeDelimited" => "|",
                _ => ",",
            },
            is_deep: style == "deepObject",
        }
    }

    /// The letters of `name` in the rows of `value`: each one has it.
    fn names_in(&self, name: &str, value: &Node) -> usize {
        let rows = match value {
            Node::List(list) if self.explodes => list.len(),
            Node::Fields(fields) if self.is_deep => fields.len(),
            Node::Null
            | Node::Bool(_)
            | Node::Number(_)
            | Node::Text(_)
            | Node::List(_)
            | Node::Fields(_) => 1,
        };
        name.len().saturating_mul(rows)
    }

    /// The rows of `value`, called `name`, each with whether there is a secret in it that its own
    /// name does not say, with the fields that are `passwords`.
    fn rows(&self, name: &str, value: &Node, passwords: &Said) -> Vec<Written> {
        // What is written as a JSON still says what each thing in it is called.
        let row = |name: String, value: &Node| Written {
            value: value.plain(),
            is_secret: has_secret(&name, value, passwords, false),
            name,
        };
        // What is together does not.
        let together = |all: Vec<String>| Written {
            name: name.to_owned(),
            value: all.join(self.between),
            is_secret: has_secret(name, value, passwords, true),
        };
        match value {
            Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) => {
                vec![row(name.to_owned(), value)]
            }
            Node::List(list) if self.explodes => {
                let each = list.iter();
                each.map(|value| row(name.to_owned(), value)).collect()
            }
            Node::List(list) => vec![together(list.iter().map(Node::plain).collect())],
            Node::Fields(fields) if self.is_deep => {
                let one = |(field, value): (&String, &Node)| {
                    let mut row = row(format!("{name}[{field}]"), value);
                    row.is_secret |= has_secret(field, value, passwords, true);
                    row
                };
                fields.iter().map(one).collect()
            }
            Node::Fields(fields) if self.explodes => {
                let each = fields.iter();
                each.map(|(field, value)| row(field.clone(), value))
                    .collect()
            }
            Node::Fields(fields) => {
                let all = fields.iter();
                let all = all.flat_map(|(field, value)| [field.clone(), value.plain()]);
                vec![together(all.collect())]
            }
        }
    }
}

/// A row of a value, as it is sent.
struct Written {
    name: String,
    value: String,
    is_secret: bool,
}

impl<'a> Reader<'a> {
    /// The parameters of an operation, with those of its path that it does not say again.
    fn parameters_of(
        &mut self,
        [item, says]: [At<'a>; 2],
        place: &[String],
    ) -> Result<Vec<At<'a>>, TooMuch> {
        let mut found: IndexMap<(&str, &str), At<'a>> = IndexMap::new();
        for one in item.list("parameters").chain(says.list("parameters")) {
            let Some(one) = self.follow(one, place)? else {
                continue;
            };
            let name = one.text("name").unwrap_or_default();
            found.insert((one.text("in").unwrap_or_default(), name), one);
        }
        Ok(found.into_values().collect())
    }

    /// Writes in `request` what the address and the headers of an operation have.
    pub fn parameters(
        &mut self,
        request: &mut Request,
        path: &Path,
        of: [At<'a>; 2],
        place: &[String],
    ) -> Result<(), TooMuch> {
        for own in path.names.values() {
            self.spend(own.len())?;
            request.path.insert(own.clone(), String::new());
        }
        if path.has_fragment {
            self.leave_out(place, What::Fragment)?;
        }
        for (name, value) in
            url::form_urlencoded::parse(path.query.as_deref().unwrap_or_default().as_bytes())
        {
            let says = Says {
                name: &name,
                value: &value,
                is_secret: false,
                enabled: true,
                about: None,
            };
            let row = self.row(says, place)?;
            request.query.extend(row);
        }
        for one in self.parameters_of(of, place)? {
            let name = one.text("name").unwrap_or_default();
            match one.text("in").unwrap_or_default() {
                "path" => {
                    let Some(own) = path.names.get(name) else {
                        self.leave_part(place, &format!("path: {name}"))?;
                        continue;
                    };
                    let (value, is_secret, names) = self.value_of(one, place)?;
                    let names = self.also(names);
                    let style = Style::of(one, false);
                    let rows = match value {
                        Some(value) => self.written(&style, name, &value)?,
                        None => Vec::new(),
                    };
                    let row = rows.into_iter().next();
                    let is_secret = is_secret || row.as_ref().is_some_and(|row| row.is_secret);
                    let value = row.map(|row| row.value).unwrap_or_default();
                    let value = self.value(name, &value, is_secret, place)?;
                    self.no_longer(&names);
                    self.spend(value.len())?;
                    request.path.insert(own.clone(), value);
                }
                "query" => {
                    let rows = self.rows_of(one, true, place)?;
                    request.query.extend(rows);
                }
                "querystring" => {
                    let rows = self.whole_query(one, place)?;
                    request.query.extend(rows);
                }
                "header" if NOT_A_PARAMETER.contains(&name.to_lowercase().as_str()) => {}
                "header" => {
                    let rows = self.rows_of(one, false, place)?;
                    request.headers.extend(rows);
                }
                other => self.leave_part(place, &format!("{other}: {name}"))?,
            }
        }
        Ok(())
    }

    /// The rows of `value`, called `name`, as `style` writes them.
    fn written(&self, style: &Style, name: &str, value: &Node) -> Result<Vec<Written>, TooMuch> {
        self.can_write(style.names_in(name, value))?;
        Ok(style.rows(name, value, &self.taken_out.said))
    }

    fn rows_of(
        &mut self,
        one: At<'a>,
        is_in_query: bool,
        place: &[String],
    ) -> Result<Vec<Row>, TooMuch> {
        let name = one.text("name").unwrap_or_default();
        let is_required = one.is_true("required");
        let (value, is_secret, names) = self.value_of(one, place)?;
        let names = self.also(names);
        let rows = match &value {
            Some(value) => self.written(&Style::of(one, is_in_query), name, value)?,
            None => Vec::new(),
        };
        let mut rows = rows.into_iter();
        // One with no value is there too.
        let first = rows.next().unwrap_or_else(|| Written {
            name: name.to_owned(),
            value: String::new(),
            is_secret: false,
        });
        let mut made = Vec::new();
        for row in std::iter::once(first).chain(rows) {
            let says = Says {
                name: &row.name,
                value: &row.value,
                is_secret: is_secret || row.is_secret,
                enabled: is_required,
                about: one.text("description"),
            };
            made.extend(if is_in_query {
                self.row(says, place)?
            } else {
                self.header(says, place)?
            });
        }
        if let [only] = made.as_mut_slice() {
            self.ask_for(only, is_secret);
        }
        self.no_longer(&names);
        Ok(made)
    }

    /// What has to be said, and is a secret, is asked for.
    fn ask_for(&mut self, row: &mut Row, is_secret: bool) {
        if row.enabled
            && row.value.as_deref() == Some("")
            && let Some(variable) = self.instead(&row.name, "…", is_secret)
        {
            row.value = Some(variable);
        }
    }

    /// The rows of the parameter `one`, which is the whole query. Only one that is a form has
    /// rows: any other has no place here.
    fn whole_query(&mut self, one: At<'a>, place: &[String]) -> Result<Vec<Row>, TooMuch> {
        let Some((media, says)) = one.fields("content").next() else {
            let name = one.text("name").unwrap_or_default();
            self.leave_part(place, &format!("querystring: {name}"))?;
            return Ok(Vec::new());
        };
        if Kind::of(media) != Kind::Form {
            self.leave_part(place, &format!("querystring: {media}"))?;
            return Ok(Vec::new());
        }
        let Some(says) = self.follow(says, place)? else {
            return Ok(Vec::new());
        };
        let mut own = Samples::new(self.documents, false, LARGEST);
        let mut written = self.example(one, Kind::Form, &mut own, place)?;
        if written.is_none() {
            written = self.example(says, Kind::Form, &mut own, place)?;
        }
        if written.is_none()
            && let Some(schema) = says.get("schema")
        {
            written = own.written(schema, "");
        }
        written = self.of_kind(Kind::Form, written, place)?;
        if let (Some(node), Some(schema)) = (&written, says.get("schema"))
            && !own.mark(node, schema, "")
        {
            own.is_cut = true;
            written = None;
        }
        self.spend(own.taken())?;
        if own.is_cut {
            self.leave_out(place, What::BodyCut)?;
        }
        let Described { fields, required } = match says.get("schema") {
            Some(schema) => self.fields_of(schema, place)?,
            None => Described::default(),
        };
        let is_written = written.is_some();
        let mut names = own.secret;
        // As in any other parameter, a field with no example is there with no value.
        let values: Fields = match written {
            Some(_) => as_fields(written),
            None => {
                let mut values = Fields::new();
                for (name, schema) in &fields {
                    let (value, _, more) = self.by_schema(None, *schema, name, place)?;
                    names.extend(more);
                    let value = value.filter(|value| *value != Node::List(Vec::new()));
                    values.insert((*name).to_owned(), value.unwrap_or(Node::text("")));
                }
                values
            }
        };
        let names = self.also(names);
        let mut made = Vec::new();
        for (name, value) in values {
            let schema = fields.get(name.as_str()).copied();
            let is_secret = schema.is_some_and(|schema| self.passwords.has(schema));
            let schema = match schema {
                Some(schema) => self.follow(schema, place)?,
                None => None,
            };
            let secret: BTreeSet<String> = is_secret.then(|| name.clone()).into_iter().collect();
            let is_required =
                one.is_true("required") && (is_written || required.contains(name.as_str()));
            let about = schema.and_then(|says| says.text("description"));
            let fields = Fields::from_iter([(name, value)]);
            for mut row in self.form(
                fields,
                &secret,
                says.get("encoding"),
                says.get("schema"),
                place,
            )? {
                row.enabled &= is_required;
                row.description = self.about_row(about, place)?;
                self.ask_for(&mut row, is_secret);
                made.push(row);
            }
        }
        self.no_longer(&names);
        if let Some(first) = made.first_mut()
            && first.description.is_none()
        {
            first.description = self.about_row(one.text("description"), place)?;
        }
        Ok(made)
    }

    /// The fields that `schema` says, with those of what it is made of.
    fn fields_of(&mut self, schema: At<'a>, place: &[String]) -> Result<Described<'a>, TooMuch> {
        let mut found = Described::default();
        let mut seen = HashSet::new();
        let mut left = VecDeque::from([schema]);
        while let Some(schema) = left.pop_front() {
            let Some(schema) = self.follow(schema, place)? else {
                continue;
            };
            if !seen.insert(std::ptr::from_ref(schema.node)) {
                continue;
            }
            for (name, says) in schema.fields("properties") {
                self.spend(name.len())?;
                found.fields.entry(name).or_insert(says);
            }
            for name in schema.list("required") {
                let name = name.node.as_text().unwrap_or_default();
                self.spend(name.len())?;
                found.required.insert(name);
            }
            for part in schema.list("allOf") {
                self.spend(0)?;
                left.push_back(part);
            }
            for one_of in ["oneOf", "anyOf"] {
                let mut shapes = schema.list(one_of);
                left.extend(shapes.next());
                if shapes.next().is_some() {
                    self.leave_other(place, one_of)?;
                }
            }
        }
        Ok(found)
    }

    /// The value that the document gives for the parameter `one`, whether it says that it is a
    /// secret, and the names of the secrets that are in it.
    fn value_of(
        &mut self,
        one: At<'a>,
        place: &[String],
    ) -> Result<(Option<Node>, bool, BTreeSet<String>), TooMuch> {
        let name = one.text("name").unwrap_or_default();
        let media = match one.fields("content").next() {
            Some((_, media)) => self.follow(media, place)?,
            None => None,
        };
        let schema = one.get("schema").or_else(|| media?.get("schema"));
        let mut samples = Samples::new(self.documents, false, LARGEST);
        let mut is_as_sent = false;
        let mut value = match one.get("example").or_else(|| media?.get("example")) {
            Some(own) => samples.copy(own.node),
            None => None,
        };
        if value.is_none() {
            let of_media = media.and_then(|media| media.fields("examples").next());
            let own = one.fields("examples").next();
            if let Some((_, example)) = own.or(of_media)
                && let Some(example) = self.follow(example, place)?
            {
                value = match said_by(example, false) {
                    Some((value, is_written)) => match samples.copy(value) {
                        // The one of its type is without the name.
                        Some(Node::Text(text)) if is_written && own.is_some() => {
                            let value = as_a_value(one, &text);
                            is_as_sent = value.is_some();
                            if !is_as_sent {
                                self.leave_part(place, "serializedValue")?;
                            }
                            value
                        }
                        value => value,
                    },
                    None => None,
                };
                if let (None, Some(elsewhere)) = (&value, example.text("externalValue")) {
                    let elsewhere = self.shown(elsewhere);
                    self.leave_out(place, What::Elsewhere(elsewhere))?;
                }
            }
        }
        self.spend(samples.taken())?;
        if samples.is_cut {
            self.leave_out(place, What::BodyCut)?;
        }
        let (value, mut is_secret, names) = match schema {
            Some(schema) => self.by_schema(value, schema, name, place)?,
            None => (value, false, BTreeSet::new()),
        };
        if let Some(Node::Text(text)) = &value
            && media.is_none()
        {
            let style = Style::of(one, one.text("in") == Some("query"));
            is_secret |= self.has_one_together(&style, name, text, schema, is_as_sent, place)?;
        }
        // What is sent as a JSON is one text.
        let value = match value {
            Some(value @ (Node::List(_) | Node::Fields(_))) if media.is_some() => {
                is_secret |= self.has_secret(name, &value, false)
                    || has_secret(name, &value, &names.iter().collect(), false);
                Some(Node::Text(value.plain()))
            }
            value => value,
        };
        Ok((value, is_secret, names))
    }

    /// Whether there is a secret in `text`, the value of what is called `name`, when it is an object
    /// whose fields and values are one after another: `R,100,G,200`. Of a text that is not
    /// `as_sent`, only its `schema` says that it is an object: `password,name` can be a list.
    fn has_one_together(
        &mut self,
        style: &Style,
        name: &str,
        text: &str,
        schema: Option<At<'a>>,
        as_sent: bool,
        place: &[String],
    ) -> Result<bool, TooMuch> {
        if style.explodes || !text.contains(style.between) {
            return Ok(false);
        }
        let schema = match schema {
            Some(schema) => self.follow(schema, place)?,
            None => None,
        };
        let kind = schema.and_then(kind);
        if kind.is_some_and(|kind| kind != "object") {
            return Ok(false);
        }
        let by_name = as_sent || kind.is_some();
        // Where it is in a path, it can start with `.`, or with `;` and its name.
        let text = text.trim_start_matches(['.', ';']);
        let own = text.strip_prefix(name);
        let text = own.and_then(|own| own.strip_prefix('=')).unwrap_or(text);
        let mut samples = Samples::new(self.documents, false, LARGEST);
        let mut pieces = text.split(style.between);
        let mut has_one = false;
        while !has_one && let (Some(field), Some(value)) = (pieces.next(), pieces.next()) {
            let pair = Node::Fields(Fields::from_iter([(field.to_owned(), Node::text(value))]));
            let is_known = schema.is_none_or(|schema| samples.mark(&pair, schema, name));
            has_one = !is_known
                || !samples.secret.is_empty()
                || (by_name && self.has_secret(name, &pair, true));
        }
        // With a secret too: it was looked at the same.
        self.spend(samples.taken())?;
        Ok(has_one)
    }

    /// `value`, called `name`, or the one that `schema` has as an example, whether it is a secret
    /// there, and the names of the secrets that are in it.
    fn by_schema(
        &mut self,
        mut value: Option<Node>,
        schema: At<'a>,
        name: &str,
        place: &[String],
    ) -> Result<(Option<Node>, bool, BTreeSet<String>), TooMuch> {
        let mut samples = Samples::new(self.documents, false, LARGEST);
        let is_secret = self.passwords.has(schema);
        if let Some(own) = &value
            && !samples.mark(own, schema, name)
        {
            samples.is_cut = true;
            value = None;
        }
        if value.is_none() {
            value = samples.written(schema, name);
        }
        if let Some(schema) = self.follow(schema, place)? {
            if value.is_none() {
                value = samples.written(schema, name);
            }
            if value.is_none()
                && let Some(items) = schema.get("items")
                && let Some(items) = self.follow(items, place)?
            {
                let one = samples.written(items, name);
                value = one.map(|one| Node::List(vec![one]));
            }
        }
        self.spend(samples.taken())?;
        if samples.is_cut {
            self.leave_out(place, What::BodyCut)?;
        }
        Ok((value, is_secret, samples.secret))
    }

    /// The fields of a form that `schema` describes, each of a value alone, or as `encoding` says.
    pub fn form(
        &mut self,
        fields: Fields,
        secret: &BTreeSet<String>,
        encoding: Option<At<'a>>,
        schema: Option<At<'a>>,
        place: &[String],
    ) -> Result<Vec<Row>, TooMuch> {
        let style = Style {
            explodes: true,
            between: ",",
            is_deep: false,
        };
        let mut rows = Vec::new();
        // Read once, and only when it is needed.
        let mut known = None;
        for (name, value) in fields {
            let is_said = |own: &At<'_>| {
                let mut all = ["style", "explode", "allowReserved"].iter();
                all.any(|field| own.get(field).is_some())
            };
            let own = encoding.and_then(|all| all.get(&name)).filter(is_said);
            let mut is_secret = secret.contains(&name);
            if let (Some(own), Node::Text(text), Some(schema)) = (own, &value, schema) {
                let style = Style::of(own, true);
                if !style.explodes && text.contains(style.between) {
                    if known.is_none() {
                        known = Some(self.fields_of(schema, place)?.fields);
                    }
                    let known = known.as_ref();
                    let own = known.and_then(|known| known.get(name.as_str())).copied();
                    is_secret |= self.has_one_together(&style, &name, text, own, false, place)?;
                }
            }
            let all = match (own, &value) {
                (Some(own), value) => self.written(&Style::of(own, true), &name, value)?,
                (None, Node::Fields(_)) => vec![Written {
                    value: value.plain(),
                    is_secret: self.has_secret(&name, &value, false),
                    name: name.clone(),
                }],
                (None, value) => self.written(&style, &name, value)?,
            };
            // Of an empty list or object nothing is sent: it is there all the same, turned off.
            let is_sent = !all.is_empty();
            let nothing = (!is_sent).then(|| Written {
                name,
                value: String::new(),
                is_secret: false,
            });
            for row in all.into_iter().chain(nothing) {
                let says = Says {
                    name: &row.name,
                    value: &row.value,
                    is_secret: is_secret || row.is_secret || secret.contains(&row.name),
                    enabled: is_sent,
                    about: None,
                };
                rows.extend(self.row(says, place)?);
            }
        }
        Ok(rows)
    }

    /// What the document says of a row, in one line, as the table shows it.
    fn about_row(
        &mut self,
        text: Option<&str>,
        place: &[String],
    ) -> Result<Option<String>, TooMuch> {
        let text = self.described(text, place)?;
        Ok(text.map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ")))
    }

    /// What there is more than one of, and only the first is here.
    pub fn leave_other(&mut self, place: &[String], other: &str) -> Result<(), TooMuch> {
        self.leave_out(place, What::OtherBody(self.shown(other)))
    }
}

/// What a schema says that an object has.
#[derive(Default)]
struct Described<'a> {
    fields: IndexMap<&'a str, At<'a>>,
    required: HashSet<&'a str>,
}

/// The value that is in `text`, the parameter `one` as it is sent. `None`: it is not known which
/// one it is.
fn as_a_value(one: At<'_>, text: &str) -> Option<Node> {
    let name = one.text("name").unwrap_or_default();
    let is_whole = one.get("content").is_some();
    match one.text("in").unwrap_or_default() {
        // A JSON that somebody wrote as it is.
        "query" if is_whole && text.trim_start().starts_with(['{', '[']) => Some(Node::text(text)),
        "query" => {
            // `a=1&a=2`, or `x=1&y=2` when each field is there by its name.
            let mut fields = of_a_form(text);
            let style = Style::of(one, true);
            match fields.shift_remove(name) {
                Some(Node::List(_)) if is_whole => None,
                Some(value) if fields.is_empty() => Some(value),
                Some(_) => None,
                None if is_whole => None,
                None if style.is_deep => of_each_field(name, fields),
                None => style.explodes.then_some(Node::Fields(fields)),
            }
        }
        "path" => Some(Node::Text(decoded(text))),
        _ => Some(Node::text(text)),
    }
}

/// What is in `fields`, each called `name[field]`.
fn of_each_field(name: &str, fields: Fields) -> Option<Node> {
    let one = |(called, value): (String, Node)| {
        let own = called.strip_prefix(name)?.strip_prefix('[')?;
        let own = own.strip_suffix(']')?;
        // Neither a field in a field nor a list has a way of its own to be written so.
        let is_one = !own.contains(['[', ']']) && matches!(value, Node::Text(_));
        is_one.then(|| (own.to_owned(), value))
    };
    let fields: Option<Fields> = fields.into_iter().map(one).collect();
    fields.map(Node::Fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names of the rows are counted before there is any.
    #[test]
    fn what_the_rows_take_is_known_before() {
        let documents = super::super::documents::Documents::new(Node::Null, None, &[]);
        let choices = super::super::Choices::default();
        let reader = Reader::new(&documents, &choices);
        let long = "a".repeat(100_000);
        let list = |n: usize| Node::List(vec![Node::Null; n]);
        let fields = |n: usize| Node::Fields((0..n).map(|n| (n.to_string(), Node::Null)).collect());
        for (explodes, is_deep, of) in [
            (true, false, list as fn(usize) -> Node),
            (true, true, fields as fn(usize) -> Node),
        ] {
            let style = Style {
                explodes,
                between: ",",
                is_deep,
            };
            let rows = reader.written(&style, &long, &of(20)).unwrap();
            assert_eq!(rows.len(), 20);
            assert!(rows.iter().all(|row| row.name.starts_with(&long)));
            assert!(reader.written(&style, &long, &of(700)).is_err());
        }
        // Together, there is only one.
        let style = Style {
            explodes: false,
            between: ",",
            is_deep: false,
        };
        assert!(reader.written(&style, &long, &list(700)).is_ok());
    }

    #[test]
    fn a_path_keeps_its_names_and_nothing_else_with_braces() {
        for (path, url, names) in [
            ("/pets/{petId}", "/pets/{petId}", &["petId"][..]),
            ("pets", "/pets", &[]),
            ("//evil.example/x", "/evil.example/x", &[]),
            ("/a/{x}.{y}/{x}", "/a/{x}.{y}/{x}", &["x", "y"]),
            ("/a({pet id})", "/a({pet_id})", &["pet_id"]),
            ("/{a b}/{a_b}", "/{a_b}/{a_b_2}", &["a_b", "a_b_2"]),
            // A number that another name has already is not given again.
            (
                "/{a_3}/{a b}/{a_2}/{a.}/{a b}/{a+b}/{a é}/{a_b_3}/{a}",
                "/{a_3}/{a_b}/{a_2}/{a.}/{a_b}/{a_b_2}/{a__}/{a_b_3}/{a}",
                &["a_3", "a_b", "a_2", "a.", "a_b_2", "a__", "a_b_3", "a"],
            ),
            (
                "/{é_2}/{é}/{ñ}/{ü}/{é}",
                "/{__2}/{_}/{__3}/{__4}/{_}",
                &["__2", "_", "__3", "__4"],
            ),
            // Whatever it says, it is no variable of the person's.
            ("/x/{{token}}", "/x/%7B{token}%7D", &["token"]),
            ("/x/{}/{a/b}/}", "/x/%7B%7D/%7Ba/b%7D/%7D", &[]),
            ("/{a{b}/{c", "/%7Ba{b}/%7Bc", &["b"]),
        ] {
            let read = Path::read(path);
            assert_eq!(read.url, url, "{path}");
            let own: Vec<&str> = read.names.values().map(String::as_str).collect();
            assert_eq!(own, names, "{path}");
        }
        let read = Path::read("/a?action=list#it");
        assert_eq!(read.url, "/a");
        assert_eq!(read.query.as_deref(), Some("action=list"));
        assert!(read.has_fragment);
    }
}
