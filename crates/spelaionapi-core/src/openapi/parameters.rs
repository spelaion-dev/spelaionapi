//! What a request sends in its address and in its headers. A parameter has the value that the
//! document gives as an example, or none: nothing is made up. One that is not required is there,
//! and is not sent.

use std::collections::BTreeSet;

use super::documents::At;
use super::node::{Fields, Node};
use super::reader::{Reader, Says, TooMuch, has_secret, short};
use super::samples::{LARGEST, Samples};
use crate::collections::{Request, is_variable_name};
use crate::postman::{What, for_people};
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
        let mut found: indexmap::IndexMap<(&str, &str), At<'a>> = indexmap::IndexMap::new();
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
                    let rows = value.map(|value| style.rows(name, &value, &self.taken_out.said));
                    let row = rows.and_then(|rows| rows.into_iter().next());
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

    fn rows_of(
        &mut self,
        one: At<'a>,
        is_in_query: bool,
        place: &[String],
    ) -> Result<Vec<crate::collections::Row>, TooMuch> {
        let name = one.text("name").unwrap_or_default();
        let is_required = one.is_true("required");
        let (value, is_secret, names) = self.value_of(one, place)?;
        let names = self.also(names);
        let rows = match &value {
            Some(value) => Style::of(one, is_in_query).rows(name, value, &self.taken_out.said),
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
        // What has to be said, and is a secret, is asked for.
        if let [only] = made.as_mut_slice()
            && is_required
            && only.value.as_deref() == Some("")
            && let Some(variable) = self.instead(&only.name, "…", is_secret)
        {
            only.value = Some(variable);
        }
        self.no_longer(&names);
        Ok(made)
    }

    /// The value that the document gives for the parameter `one`, whether it says that it is a
    /// secret, and the names of the secrets that are in it.
    fn value_of(
        &mut self,
        one: At<'a>,
        place: &[String],
    ) -> Result<(Option<Node>, bool, BTreeSet<String>), TooMuch> {
        let name = one.text("name").unwrap_or_default();
        let media = one.fields("content").next().map(|(_, media)| media);
        let schema = one.get("schema").or_else(|| media?.get("schema"));
        let mut samples = Samples::new(self.documents, false, LARGEST);
        let mut value = match one.get("example").or_else(|| media?.get("example")) {
            Some(own) => samples.copy(own.node),
            None => None,
        };
        if value.is_none() {
            let examples = one.fields("examples").next();
            if let Some((_, example)) = examples
                && let Some(example) = self.follow(example, place)?
            {
                value = example
                    .get("value")
                    .and_then(|value| samples.copy(value.node));
            }
        }
        let mut is_secret = false;
        if let Some(schema) = schema {
            is_secret = self.passwords.has(schema);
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
                    value = samples
                        .written(items, name)
                        .map(|one| Node::List(vec![one]));
                }
            }
        }
        self.spend(samples.taken())?;
        if samples.is_cut {
            self.leave_out(place, What::BodyCut)?;
        }
        // What is sent as a JSON is one text.
        let value = match value {
            Some(value @ (Node::List(_) | Node::Fields(_))) if media.is_some() => {
                is_secret |= self.has_secret(name, &value, false)
                    || has_secret(name, &value, &samples.secret.iter().collect(), false);
                Some(Node::Text(value.plain()))
            }
            value => value,
        };
        Ok((value, is_secret, samples.secret))
    }

    /// The fields of a form, each of a value alone.
    pub fn form(
        &mut self,
        fields: Fields,
        secret: &BTreeSet<String>,
        place: &[String],
    ) -> Result<Vec<crate::collections::Row>, TooMuch> {
        let style = Style {
            explodes: true,
            between: ",",
            is_deep: false,
        };
        let mut rows = Vec::new();
        for (name, value) in fields {
            let all = match value {
                Node::Fields(_) => vec![Written {
                    value: value.plain(),
                    is_secret: self.has_secret(&name, &value, false),
                    name,
                }],
                Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) | Node::List(_) => {
                    style.rows(&name, &value, &self.taken_out.said)
                }
            };
            for row in all {
                let says = Says {
                    name: &row.name,
                    value: &row.value,
                    is_secret: row.is_secret || secret.contains(&row.name),
                    enabled: true,
                    about: None,
                };
                rows.extend(self.row(says, place)?);
            }
        }
        Ok(rows)
    }

    /// What there is more than one of, and only the first is here.
    pub fn leave_other(&mut self, place: &[String], other: &str) -> Result<(), TooMuch> {
        self.leave_out(place, What::OtherBody(short(&for_people(other))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
