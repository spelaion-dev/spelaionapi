//! The document, and the other files that it names. One that somebody else wrote could name any
//! file of the person's to have it sent: only what is a JSON or a YAML inside the document's own
//! folder can be read, and only once the person has said yes to that one. An address is never
//! asked for.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use url::{Url, form_urlencoded};

use super::looks::Looks;
use super::node::{Fields, Node};
use crate::collections::works_everywhere;
use crate::importing::yaml;
use crate::postman::{LARGEST, NotPostman, read_file};
use crate::secrets::Said;

/// Files that a document can be in. One with more is told what is not read.
const MOST_FILES: usize = 200;
/// The longest address that a file can say that it is in. Each file that it names is looked for
/// from there.
const LONGEST_OWN: usize = 2_000;
/// The longest name that a file can be called by. With more, it is an address or none.
const LONGEST_NAMED: usize = 1_000;
/// References that only say where another one is.
const MOST_STEPS: usize = 32;

/// Whether `text` is written as a JSON, and not as a YAML.
fn is_json(text: &str) -> bool {
    let text = text.trim_start_matches('\u{feff}');
    text.trim_start().starts_with(['{', '['])
}

/// What `text` says, whether it is a JSON or a YAML.
pub(crate) fn parsed(text: &str) -> Result<Node, NotPostman> {
    let text = text.trim_start_matches('\u{feff}');
    if is_json(text) {
        serde_json::from_str(text).map_err(|error| NotPostman::NotJson {
            // Its place, and not what is there: it may be a secret.
            detail: format!("line {}, column {}", error.line(), error.column()),
        })
    } else {
        yaml::read(text).map_err(|detail| NotPostman::NotYaml { detail })
    }
}

/// A place of one of the files. What is looked at in it is counted.
#[derive(Clone, Copy)]
pub(super) struct At<'a> {
    looks: &'a Looks,
    file: usize,
    pub node: &'a Node,
}

impl<'a> At<'a> {
    fn of(self, node: &'a Node) -> Self {
        Self { node, ..self }
    }

    pub fn get(self, field: &str) -> Option<Self> {
        let node = self.looks.read(field.len()).then(|| self.node.get(field));
        node.flatten().map(|node| self.of(node))
    }

    pub fn text(self, field: &str) -> Option<&'a str> {
        self.get(field)?.as_text()
    }

    /// The text that this is.
    pub fn as_text(self) -> Option<&'a str> {
        let text = self.node.as_text()?;
        self.looks.read(text.len()).then_some(text)
    }

    pub fn is_true(self, field: &str) -> bool {
        self.get(field)
            .is_some_and(|at| at.node == &Node::Bool(true))
    }

    /// What is in the list `field`; nothing when it is none.
    pub fn list(self, field: &str) -> impl Iterator<Item = Self> {
        let list = match self.get(field).map(|at| at.node) {
            Some(Node::List(list)) => list.as_slice(),
            Some(_) | None => &[],
        };
        let list = list.iter().take_while(move |_| self.looks.look(1));
        list.map(move |node| self.of(node))
    }

    /// The fields of what is in `field`, in order.
    pub fn fields(self, field: &str) -> impl Iterator<Item = (&'a str, Self)> {
        let fields = self.get(field).and_then(|at| as_fields(at.node));
        let fields = fields.into_iter().flatten();
        let fields = fields.take_while(move |(name, _)| self.looks.read(name.len()));
        fields.map(move |(name, node)| (name.as_str(), self.of(node)))
    }

    /// Which place it is, while the documents are there.
    pub fn id(self) -> usize {
        std::ptr::from_ref(self.node).addr()
    }

    pub fn is_same(self, other: Self) -> bool {
        std::ptr::eq(self.node, other.node)
    }
}

/// What the document says that is a password.
#[derive(Default)]
pub(super) struct Passwords {
    /// The names of the fields and of the parameters. What has one of them is a secret in any
    /// example, whatever the schema of that one says.
    pub names: Said,
    schemas: HashSet<usize>,
    /// Those that have one inside, whatever it is called.
    maps: HashSet<usize>,
}

impl Passwords {
    /// Whether a value of `schema` is one, or has nothing but them.
    pub fn has(&self, schema: At<'_>) -> bool {
        self.schemas.contains(&schema.id())
    }

    /// Whether what `schema` describes can have one in a field with any name.
    pub fn has_a_map(&self, schema: At<'_>) -> bool {
        self.maps.contains(&schema.id())
    }
}

fn as_fields(node: &Node) -> Option<&Fields> {
    match node {
        Node::Fields(fields) => Some(fields),
        Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) | Node::List(_) => None,
    }
}

/// Why a reference leads nowhere.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Lost {
    /// It is in a file that was not read, or in an address: it was told once already.
    Elsewhere,
    /// The document does not have it, or it only leads to itself.
    NotThere(String),
}

/// One of the files that were read.
struct File {
    /// Its path from the folder of the first one, with `/`.
    name: String,
    node: Node,
    /// Where it says that it is (`$self`, since OpenAPI 3.2). It is a name that the others can
    /// call it by, and nothing is ever asked for there.
    own: Option<String>,
    /// The same, when it is a whole address.
    base: Option<Url>,
    /// Which one is each of the files that it names, by how it names them.
    leads: HashMap<String, Option<usize>>,
}

impl File {
    fn new(name: String, node: Node) -> Self {
        let own = node.get("$self").and_then(Node::as_text);
        let own = own.map(|own| split(own).0);
        let own = own.filter(|own| (1..=LONGEST_OWN).contains(&own.len()));
        let base = own.and_then(|own| Url::parse(own).ok());
        let own = own.map(|own| base.as_ref().map_or(own, Url::as_str).to_owned());
        Self {
            name,
            node,
            own,
            base,
            leads: HashMap::new(),
        }
    }

    /// What `file` is the address of when it is named here.
    fn address(&self, file: &str) -> String {
        let whole = match &self.base {
            Some(base) => base.join(file),
            None => Url::parse(file),
        };
        whole.map_or_else(|_| file.to_owned(), String::from)
    }
}

/// A file that is named: what it is told as, the one that names it and how.
type Named = (String, usize, String);

/// A document with the files of it that were read.
pub(super) struct Documents {
    files: Vec<File>,
    /// How much of them is looked at.
    pub looks: Looks,
    /// The files that it names and that can be read, if the person says so.
    pub can_ask: Vec<String>,
    /// What it names that was not read: those files, others and addresses.
    pub not_read: Vec<String>,
    /// The files that the person said yes to, and that cannot be read.
    pub failed: Vec<String>,
    /// Which one says that it is in each address.
    places: HashMap<String, usize>,
    passwords: OnceLock<Passwords>,
}

impl Documents {
    /// `first` is the document, in the file `path` when it is in one. Of the others, only the
    /// ones of `allowed` are read.
    pub fn new(first: Node, path: Option<&Path>, allowed: &[String]) -> Self {
        let own = path.and_then(Path::file_name);
        let own = own.map(|own| own.to_string_lossy().into_owned());
        let folder = path.map(|path| match path.parent() {
            Some(folder) if !folder.as_os_str().is_empty() => folder.to_path_buf(),
            Some(_) | None => PathBuf::from("."),
        });
        let mut documents = Self {
            files: vec![File::new(own.unwrap_or_default(), first)],
            looks: Looks::default(),
            can_ask: Vec::new(),
            not_read: Vec::new(),
            failed: Vec::new(),
            places: HashMap::new(),
            passwords: OnceLock::new(),
        };
        let mut can_ask: Vec<Named> = Vec::new();
        let mut not_read: Vec<Named> = Vec::new();
        let mut seen = BTreeSet::new();
        let mut left = LARGEST;
        let mut at = 0;
        while let Some(from) = documents.files.get(at) {
            let mut named = Vec::new();
            for reference in references(&from.node) {
                let (file, _) = split(reference);
                if file.is_empty() {
                    continue;
                }
                let own = file.to_owned();
                match (inside(&from.name, file), &folder) {
                    (Some(name), Some(_)) => named.push(((name, at, own), true)),
                    (Some(_), None) | (None, _) => named.push(((own.clone(), at, own), false)),
                }
            }
            at += 1;
            for ((name, from, own), can_be) in named {
                if documents.is_read(&name) || !seen.insert(name.clone()) {
                    continue;
                }
                let folder = folder.as_deref().filter(|_| can_be);
                let Some(folder) = folder.filter(|folder| stays_in(folder, &name)) else {
                    not_read.push((name, from, own));
                    continue;
                };
                if !allowed.contains(&name) {
                    if can_ask.len() < MOST_FILES {
                        can_ask.push((name.clone(), from, own.clone()));
                    }
                    not_read.push((name, from, own));
                    continue;
                }
                if documents.files.len() >= MOST_FILES {
                    not_read.push((name, from, own));
                    continue;
                }
                match read_one(folder, &name, &mut left) {
                    Some(node) => documents.files.push(File::new(name, node)),
                    None => documents.failed.push(name),
                }
            }
        }
        documents.look_for_files();
        // One that is read can say that it is what another one names.
        let left = |all: Vec<Named>| {
            let is_lost = |(name, from, own): Named| {
                let lost = documents.named(from, &own).is_none();
                lost.then_some(name)
            };
            all.into_iter().filter_map(is_lost).collect()
        };
        let (can_ask, not_read) = (left(can_ask), left(not_read));
        Self {
            can_ask,
            not_read,
            ..documents
        }
    }

    fn is_read(&self, name: &str) -> bool {
        self.files.iter().any(|file| file.name == name)
    }

    /// Finds each file that is named, once: thousands of references can name the same one.
    fn look_for_files(&mut self) {
        for (at, file) in self.files.iter().enumerate() {
            if let Some(own) = &file.own {
                self.places.entry(own.clone()).or_insert(at);
            }
        }
        let leads_of = |from: &File| {
            let mut leads = HashMap::new();
            for reference in references(&from.node) {
                let (named, _) = split(reference);
                if !named.is_empty() && !leads.contains_key(named) {
                    leads.insert(named.to_owned(), self.look_for(from, named));
                }
            }
            leads
        };
        let all: Vec<_> = self.files.iter().map(leads_of).collect();
        for (file, leads) in self.files.iter_mut().zip(all) {
            file.leads = leads;
        }
    }

    /// Which one is the file `named` in the file `from`: the one that says that it is there, or
    /// the one that is there.
    fn look_for(&self, from: &File, named: &str) -> Option<usize> {
        let by_address = (!self.places.is_empty()).then(|| from.address(named));
        by_address
            .and_then(|address| self.places.get(&address).copied())
            .or_else(|| {
                let name = inside(&from.name, named)?;
                self.files.iter().position(|file| file.name == name)
            })
    }

    fn named(&self, from: usize, named: &str) -> Option<usize> {
        let from = &self.files[from];
        let known = from.leads.get(named).copied();
        // What is no reference can name one too: who sends a request.
        known.unwrap_or_else(|| self.look_for(from, named))
    }

    pub fn first(&self) -> At<'_> {
        self.whole(0)
    }

    /// What the document says that is a password, wherever it says it.
    pub fn passwords(&self) -> &Passwords {
        self.passwords.get_or_init(|| self.look_for_passwords())
    }

    fn look_for_passwords(&self) -> Passwords {
        let mut all = Vec::new();
        let mut left: Vec<At<'_>> = (0..self.files.len()).map(|file| self.whole(file)).collect();
        while let Some(at) = left.pop() {
            match at.node {
                Node::Fields(fields) => {
                    all.push(at);
                    left.extend(fields.values().map(|node| at.of(node)));
                }
                Node::List(list) => left.extend(list.iter().map(|node| at.of(node))),
                Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) => {}
            }
        }
        // From each one that says it, to all that are made of it.
        let mut made_of: Uses = HashMap::new();
        let mut left = Vec::new();
        for at in &all {
            if at.text("format") == Some("password") {
                left.push(at.id());
            }
            let items = at.get("items").into_iter().chain(at.list("prefixItems"));
            for one in self.of_the_same(*at).into_iter().chain(items) {
                made_of.entry(one.id()).or_default().push(at.id());
            }
        }
        let schemas = all_that_use(left, &made_of);
        // From each one with a map of them, to all that have it inside.
        let mut left = Vec::new();
        for at in &all {
            let of_any_name = at.fields("patternProperties").map(|(_, schema)| schema);
            for one in at
                .get("additionalProperties")
                .into_iter()
                .chain(of_any_name)
            {
                if schemas.contains(&one.id()) {
                    left.push(at.id());
                }
                made_of.entry(one.id()).or_default().push(at.id());
            }
            for (_, field) in at.fields("properties") {
                made_of.entry(field.id()).or_default().push(at.id());
            }
        }
        let maps = all_that_use(left, &made_of);
        let mut names = Said::default();
        for at in &all {
            for (name, field) in at.fields("properties") {
                if schemas.contains(&field.id()) {
                    for name in self.names_of(name, field) {
                        names.insert(&name);
                    }
                }
            }
            // A parameter.
            if let (Some(name), Some(_)) = (at.text("name"), at.text("in")) {
                let of_media = at
                    .fields("content")
                    .filter_map(|(_, media)| media.get("schema"));
                let mut own = at.get("schema").into_iter().chain(of_media);
                if own.any(|schema| schemas.contains(&schema.id())) {
                    names.insert(name);
                }
            }
        }
        Passwords {
            names,
            schemas,
            maps,
        }
    }

    /// The other schemas that say what the same value as in `schema` is.
    pub fn of_the_same<'a>(&'a self, schema: At<'a>) -> Vec<At<'a>> {
        let reference = schema.text("$ref");
        let there = reference.and_then(|reference| self.find(schema, reference).ok());
        let lists = ["allOf", "oneOf", "anyOf"].into_iter();
        let one = ["then", "else"].into_iter();
        let others = lists.flat_map(|field| schema.list(field));
        let others = others.chain(one.filter_map(|field| schema.get(field)));
        there.into_iter().chain(others).collect()
    }

    /// All that the field `name` is called: an XML can have another name for it, and for each one
    /// of a list.
    fn names_of(&self, name: &str, field: At<'_>) -> Vec<String> {
        let mut names = vec![name.to_owned()];
        let ends = self.follow(field).ok();
        let items = ends.and_then(|ends| self.follow(ends.get("items")?).ok());
        for xml in ends
            .into_iter()
            .chain(items)
            .filter_map(|one| one.get("xml"))
        {
            let own = xml.text("name").unwrap_or(name);
            let prefix = xml.text("prefix");
            // Thousands of fields can have the same ones.
            if !self.looks.keep(2 * own.len() + prefix.map_or(0, str::len)) {
                break;
            }
            names.extend(prefix.map(|prefix| format!("{prefix}:{own}")));
            names.push(own.to_owned());
        }
        names
    }

    fn whole(&self, file: usize) -> At<'_> {
        At {
            looks: &self.looks,
            file,
            node: &self.files[file].node,
        }
    }

    /// Where `at` is once it is not only a reference to another place.
    pub fn follow<'a>(&'a self, at: At<'a>) -> Result<At<'a>, Lost> {
        let mut now = at;
        for _ in 0..MOST_STEPS {
            let Some(reference) = now.text("$ref") else {
                return Ok(now);
            };
            now = self.find(now, reference)?;
        }
        let first = at.text("$ref").unwrap_or_default();
        Err(Lost::NotThere(first.to_owned()))
    }

    /// The place that `reference`, written in `from`, says.
    pub fn find<'a>(&'a self, from: At<'a>, reference: &str) -> Result<At<'a>, Lost> {
        let not_there = || Lost::NotThere(reference.to_owned());
        // It is read letter by letter, some times.
        if !self.looks.look(10 + reference.len() / 2) {
            return Err(Lost::Elsewhere);
        }
        let (name, place) = split(reference);
        let file = if name.is_empty() {
            from.file
        } else {
            self.named(from.file, name).ok_or(Lost::Elsewhere)?
        };
        let whole = self.whole(file);
        let place = decoded(place);
        if place.is_empty() {
            return Ok(whole);
        }
        let place = place.strip_prefix('/').ok_or_else(not_there)?;
        let mut now = whole;
        for step in place.split('/') {
            let step = step.replace("~1", "/").replace("~0", "~");
            let next = match now.node {
                Node::Fields(fields) => fields.get(&step),
                Node::List(list) => step.parse().ok().and_then(|at: usize| list.get(at)),
                Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) => None,
            };
            now = now.of(next.ok_or_else(not_there)?);
        }
        Ok(now)
    }
}

/// The places that use each one.
type Uses = HashMap<usize, Vec<usize>>;

/// Those of `first`, what uses them, what uses that, and so on.
fn all_that_use(first: Vec<usize>, uses: &Uses) -> HashSet<usize> {
    let mut found = HashSet::new();
    let mut left = first;
    while let Some(one) = left.pop() {
        if found.insert(one) {
            left.extend(uses.get(&one).into_iter().flatten());
        }
    }
    found
}

/// The file and the place in it.
fn split(reference: &str) -> (&str, &str) {
    reference.split_once('#').unwrap_or((reference, ""))
}

/// `text` without what a `%` says in it.
pub(super) fn decoded(text: &str) -> String {
    let one = text.replace('+', "%2B").replace('&', "%26");
    let one = format!("a={one}");
    let read = form_urlencoded::parse(one.as_bytes()).next();
    read.map(|(_, read)| read.into_owned()).unwrap_or_default()
}

/// All that `node` refers to, wherever it is, once each.
fn references(node: &Node) -> BTreeSet<&str> {
    let mut found = BTreeSet::new();
    let mut left = vec![node];
    while let Some(node) = left.pop() {
        match node {
            Node::Fields(fields) => {
                found.extend(fields.get("$ref").and_then(Node::as_text));
                left.extend(fields.values());
            }
            Node::List(list) => left.extend(list),
            Node::Null | Node::Bool(_) | Node::Number(_) | Node::Text(_) => {}
        }
    }
    found
}

/// The file that `named` is when `from` names it, from the folder of the document. `None`: it is
/// out of it, an address, or not one that a description can be in.
fn inside(from: &str, named: &str) -> Option<String> {
    if named.len() > LONGEST_NAMED {
        return None;
    }
    let named = decoded(named);
    // On Windows `\` separates too, and `:` starts at a drive or names a stream.
    if named.starts_with('/') || named.contains(['\\', ':', '\0']) {
        return None;
    }
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in named.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ if works_everywhere(part) => parts.push(part),
            _ => return None,
        }
    }
    let own = parts.last()?.to_lowercase();
    let can_be = [".json", ".yaml", ".yml"];
    can_be
        .iter()
        .any(|end| own.ends_with(end))
        .then(|| parts.join("/"))
}

/// Whether no link takes `name` out of `folder`. What is not there stays, and nothing is in it.
fn stays_in(folder: &Path, name: &str) -> bool {
    let mut path = folder.to_path_buf();
    for part in name.split('/') {
        path.push(part);
        match std::fs::symlink_metadata(&path) {
            Ok(there) if there.is_symlink() => return false,
            Err(error) if error.kind() == ErrorKind::NotFound => break,
            Ok(_) | Err(_) => {}
        }
    }
    true
}

/// Reads the file `name`, taking what it has from what is `left` for all of them.
fn read_one(folder: &Path, name: &str, left: &mut u64) -> Option<Node> {
    let path = folder.join(name.split('/').collect::<PathBuf>());
    // What is opened is where it really is, and not a name that could lead elsewhere.
    let path = path.canonicalize().ok()?;
    if !path.starts_with(folder.canonicalize().ok()?) {
        return None;
    }
    if std::fs::metadata(&path).ok()?.len() > *left {
        return None;
    }
    let text = read_file(&path).ok()?;
    *left = left.saturating_sub(text.len() as u64);
    parsed(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(text: &str) -> Node {
        parsed(text).unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn a_reference_is_followed_to_where_it_ends() {
        let first = node(
            r##"{ "a": { "$ref": "#/b/x~1y%20z" }, "b": { "x/y z": { "$ref": "#/c/1" } }, "c": [0, { "it": 1 }],
                "round": { "$ref": "#/trip" }, "trip": { "$ref": "#/round" }, "gone": { "$ref": "#/no" }, "named": { "$ref": "#there" } }"##,
        );
        let documents = Documents::new(first, None, &[]);
        let at = |field: &str| documents.follow(documents.first().get(field).unwrap());
        assert!(at("a").is_ok_and(|at| at.get("it").is_some()));
        for (field, lost) in [("round", "#/trip"), ("gone", "#/no"), ("named", "#there")] {
            let lost = Lost::NotThere(lost.to_owned());
            assert_eq!(at(field).err(), Some(lost), "{field}");
        }
    }

    /// Each way of looking at a place, and none once there is no more.
    #[test]
    fn all_that_is_looked_at_is_counted_before() {
        let long = "a".repeat(1_600);
        let text = format!(
            r##"{{ "text": "{long}", "yes": true, "list": [1, 2, 3], "fields": {{ "{long}": 1, "b": 2 }}, "to": {{ "$ref": "#/{long}" }}, "xml": {{ "xml": {{ "prefix": "{long}" }} }} }}"##
        );
        let mut documents = Documents::new(node(&text), None, &[]);
        type Look = fn(&Documents, &str) -> bool;
        let all: [(&str, usize, Look); 9] = [
            ("get", 1, |all, _| all.first().get("text").is_some()),
            ("get, by a long name", 100, |all, long| {
                all.first().get(long).is_some() || !all.looks.is_over()
            }),
            ("text", 100, |all, _| all.first().text("text").is_some()),
            ("is_true", 1, |all, _| all.first().is_true("yes")),
            ("list", 4, |all, _| all.first().list("list").count() == 3),
            ("fields", 102, |all, _| {
                all.first().fields("fields").count() == 2
            }),
            ("as_text", 100, |all, _| {
                let text = At {
                    looks: &all.looks,
                    file: 0,
                    node: all.files[0].node.get("text").unwrap(),
                };
                text.as_text().is_some()
            }),
            ("find", 800, |all, long| {
                all.find(all.first(), &format!("#/{long}")).err() != Some(Lost::Elsewhere)
            }),
            ("names_of", 1_600, |all, _| {
                all.names_of("a", all.first().get("xml").unwrap()).len() == 3
            }),
        ];
        for (what, least, look) in all {
            documents.looks = Looks::default();
            assert!(look(&documents, &long), "{what}");
            let taken = documents.looks.taken();
            assert!(taken >= least, "{what}: {taken}");
            if what != "names_of" {
                documents.looks = Looks::of(least.div_ceil(2));
                assert!(!look(&documents, &long), "{what}");
                assert!(documents.looks.is_over(), "{what}");
            }
        }
    }

    /// Each part of a name is looked for in the disk, one inside another, until one is not there.
    #[test]
    fn a_file_is_looked_for_soon() {
        let of = |parts: usize| format!("{}a.json", "a/".repeat(parts));
        assert_eq!(inside("", &of(400)), Some(of(400)));
        assert_eq!(inside("", &of(600)), None);
        let own = std::env::temp_dir().join("spelaion-that-is-not-there/api.json");
        let one = |n: usize| format!(r##"{{ "$ref": "{}{n}.json" }}"##, "a/".repeat(490));
        let all: Vec<String> = (0..2_000).map(one).collect();
        let first = node(&format!("[{}]", all.join(",")));
        let started = std::time::Instant::now();
        let documents = Documents::new(first, Some(&own), &[]);
        let took = started.elapsed();
        assert_eq!(documents.can_ask.len(), MOST_FILES);
        assert!(took.as_secs() < 5, "{took:?}");
    }

    /// What is longer than any address is no name of it.
    #[test]
    fn a_document_is_in_an_address_that_somebody_would_write() {
        let start = "https://a.example/";
        for (more, is_one) in [(LONGEST_OWN, true), (LONGEST_OWN + 1, false)] {
            let own = format!("{start}{}", "a".repeat(more - start.len()));
            let text = format!("$self: {own}\na: {{ $ref: '{own}#/b' }}\nb: {{ it: 1 }}\n");
            let documents = Documents::new(node(&text), None, &[]);
            let a = documents.follow(documents.first().get("a").unwrap());
            assert_eq!(a.is_ok_and(|at| at.get("it").is_some()), is_one);
            assert_eq!(documents.not_read.is_empty(), is_one);
        }
    }

    #[test]
    fn only_a_description_of_the_same_folder_can_be_read() {
        for (from, named, is) in [
            ("api.yaml", "pets.yaml", Some("pets.yaml")),
            (
                "api.yaml",
                "./a/../b/pets%20one.JSON",
                Some("b/pets one.JSON"),
            ),
            ("a/one.yaml", "../two.yml", Some("two.yml")),
            ("api.yaml", "../two.yml", None),
            ("a/one.yaml", "../../two.yml", None),
            ("api.yaml", "a/%2e%2e/%2E%2E/two.yml", None),
            ("api.yaml", "/etc/two.yml", None),
            ("api.yaml", "//server/share/two.yml", None),
            ("api.yaml", "\\\\server\\share\\two.yml", None),
            ("api.yaml", "%5C%5Cserver%5Ctwo.yml", None),
            ("api.yaml", "C:/two.yml", None),
            ("api.yaml", "file:///c:/two.yml", None),
            ("api.yaml", "https://example.com/two.yml", None),
            ("api.yaml", ".. /two.yml", None),
            ("api.yaml", "NUL.yml", None),
            ("api.yaml", "two.yml::$DATA", None),
            ("api.yaml", "a%00.yml", None),
            ("api.yaml", ".ssh/id_ed25519", None),
            ("api.yaml", ".env", None),
            ("api.yaml", "", None),
        ] {
            assert_eq!(inside(from, named).as_deref(), is, "{named}");
        }
    }

    #[test]
    fn a_file_is_read_only_with_a_yes_and_asks_for_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("docs");
        std::fs::create_dir_all(folder.join("more")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(folder.join(name), text).unwrap();
        write("more/pets.yaml", "a: { $ref: 'deep.json#/x' }\n");
        write("more/deep.json", r#"{ "x": { "it": 1 } }"#);
        std::fs::write(dir.path().join("out.yaml"), "a: 1").unwrap();
        let text = "a: { $ref: 'more/pets.yaml#/a' }\nb: { $ref: '../out.yaml' }\nc: { $ref: 'https://example.com/x.yaml' }\nd: { $ref: gone.yaml }\n";
        let path = folder.join("api.yaml");
        let read = |allowed: &[&str]| {
            let allowed: Vec<String> = allowed.iter().map(|name| (*name).to_owned()).collect();
            Documents::new(node(text), Some(&path), &allowed)
        };
        let none = read(&[]);
        assert_eq!(none.can_ask, ["gone.yaml", "more/pets.yaml"]);
        assert_eq!(none.files.len(), 1);
        assert_eq!(none.not_read.len(), 4);
        let a = none.first().get("a").unwrap();
        assert_eq!(none.follow(a).err(), Some(Lost::Elsewhere));

        // A yes to what is outside changes nothing.
        let outside = [
            "more/pets.yaml",
            "../out.yaml",
            "https://example.com/x.yaml",
        ];
        let one = read(&outside);
        assert_eq!(one.can_ask, ["gone.yaml", "more/deep.json"]);
        assert_eq!(one.files.len(), 2);

        let all = read(&["more/pets.yaml", "more/deep.json", "gone.yaml"]);
        assert_eq!(all.failed, ["gone.yaml"]);
        assert!(all.can_ask.is_empty());
        let a = all.first().get("a").unwrap();
        assert!(all.follow(a).is_ok_and(|at| at.get("it").is_some()));
    }

    #[test]
    fn a_link_does_not_lead_out_of_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("docs");
        std::fs::create_dir_all(&folder).unwrap();
        let private = dir.path().join("private");
        std::fs::create_dir_all(&private).unwrap();
        std::fs::write(private.join("keys.yaml"), "a: 1").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&private, folder.join("more")).unwrap();
        // A junction needs no permission, unlike a link.
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(folder.join("more"))
                .arg(&private)
                .output()
                .unwrap()
                .status
                .success()
        );
        let text = node("a: { $ref: 'more/keys.yaml#/a' }\n");
        let allowed = ["more/keys.yaml".to_owned()];
        let read = Documents::new(text, Some(&folder.join("api.yaml")), &allowed);
        assert_eq!(read.files.len(), 1);
        assert!(read.can_ask.is_empty());
        assert_eq!(read.not_read, ["more/keys.yaml"]);
    }
}
