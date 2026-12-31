//! What the person has saved around what a program sends, and may say what is secret in it: what is
//! turned off, what is described, what a folder gives and nobody takes, the other environments.
//! Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::collections::{
    Auth, Body, Collections, Content, Defaults, Folder, Parameter, Request, Row, is_link,
};
use crate::environments::{Environment, Environments, Value};
use crate::send::Parts;

/// All that is saved. No `Debug`: it has what is secret.
#[derive(Default)]
pub struct Saved {
    parts: Vec<Parts>,
    /// What is written for people: a name, a description. After `Primary key:` there is no secret.
    texts: Vec<String>,
    /// The variables that are a secret in some environment.
    secret_names: BTreeSet<String>,
}

impl Saved {
    pub(super) fn new<'a>(
        collections: &Collections,
        environments: impl Iterator<Item = &'a Environments>,
    ) -> Self {
        let mut saved = Self::default();
        for folder in &collections.collections {
            saved.folder(folder);
        }
        for entry in environments.flat_map(|one| &one.environments) {
            match &entry.content {
                Ok(says) => saved.environment(says),
                Err(_) => saved.broken(&entry.file),
            }
        }
        saved
    }

    /// Each thing where something secret can be.
    pub(super) fn parts(&self) -> Vec<Parts> {
        self.parts.clone()
    }

    pub(super) fn texts(&self) -> &[String] {
        &self.texts
    }

    pub(super) fn secret_names(&self) -> impl Iterator<Item = &String> {
        self.secret_names.iter()
    }

    fn folder(&mut self, folder: &Folder) {
        match &folder.defaults {
            Defaults::None => {}
            Defaults::Loaded { says, .. } => {
                self.read([&says.name, &says.description]);
                self.descriptions(&says.headers);
                self.parts.push(Parts {
                    address: says.base_url.clone().unwrap_or_default(),
                    path: BTreeMap::new(),
                    headers: turned_on(&says.headers),
                    auth: says.auth.clone().unwrap_or(Auth::None),
                    body: None,
                });
            }
            Defaults::Broken(problem) => self.broken(&problem.file),
        }
        for entry in &folder.requests {
            match &entry.content {
                Ok(says) => self.request(says),
                Err(_) => self.broken(&entry.file),
            }
        }
        for inside in &folder.folders {
            self.folder(inside);
        }
    }

    fn request(&mut self, says: &Request) {
        self.read([&says.name, &says.description]);
        self.descriptions(&says.headers);
        let query: Vec<Row> = says.query.iter().map(Parameter::as_text).collect();
        self.descriptions(&query);
        self.named(&query);
        let mut body = says.body.clone();
        match &mut body {
            Some(Body::Form { fields }) => {
                self.descriptions(fields);
                *fields = turned_on(fields);
            }
            Some(Body::Multipart { parts }) => {
                for part in parts {
                    self.read([&part.description]);
                    part.enabled = true;
                }
            }
            Some(Body::Json(_) | Body::Xml(_) | Body::Text(_) | Body::File { .. }) | None => {}
        }
        self.parts.push(Parts {
            address: says.url.clone(),
            path: says.path.clone(),
            headers: turned_on(&says.headers),
            auth: says.auth.clone().unwrap_or(Auth::None),
            body,
        });
    }

    /// One that does not load, often because it has a password written in it.
    fn broken(&mut self, file: &Path) {
        // What a pull brings as a link can be anything of the person's.
        if is_link(file) {
            return;
        }
        let Ok(text) = std::fs::read_to_string(file) else {
            return;
        };
        match text.parse::<toml::Table>() {
            Ok(says) => self.table(&says),
            Err(_) => {
                // What is right in it is read as in any other.
                let lines = text.lines().filter_map(|line| line.parse().ok());
                lines.for_each(|says| self.table(&says));
                self.read([&Some(text)]);
            }
        }
    }

    fn table(&mut self, says: &toml::Table) {
        let text = |name: &str| says.get(name).and_then(toml::Value::as_str);
        if let Some(value) = text("value") {
            let is_key = text("type") == Some("api_key");
            let name = if is_key { None } else { text("name") };
            let row = Parameter {
                encoded: says.get("encoded").and_then(toml::Value::as_bool) == Some(true),
                ..Parameter::new(name.unwrap_or("api_key"), value)
            };
            self.rows(&[row.as_text()]);
        }
        for (name, value) in says {
            self.any(name, value);
        }
    }

    fn any(&mut self, name: &str, value: &toml::Value) {
        match value {
            toml::Value::String(text) if matches!(name, "name" | "description") => {
                self.read([&Some(text.clone())]);
            }
            toml::Value::String(text) => {
                self.rows(&[Row::new(name, without_each_persons(text))]);
                self.body(Body::Text(Content::Text {
                    text: text.clone(),
                    variables: true,
                }));
            }
            toml::Value::Array(all) => all.iter().for_each(|one| self.any(name, one)),
            toml::Value::Table(says) => self.table(says),
            toml::Value::Integer(_)
            | toml::Value::Float(_)
            | toml::Value::Boolean(_)
            | toml::Value::Datetime(_) => {}
        }
    }

    fn environment(&mut self, says: &Environment) {
        self.read([&says.name, &says.description]);
        let mut texts = Vec::new();
        for (name, value) in &says.variables {
            match value {
                Value::Text(text) => texts.push(Row::new(name, without_each_persons(text))),
                Value::Secret(at) => {
                    self.secret_names.insert(name.clone());
                    // A command can have one.
                    self.read([&Some(at.secret.clone())]);
                }
            }
        }
        self.named(&texts);
    }

    /// What has a name that says what it is: a parameter, a variable.
    fn named(&mut self, rows: &[Row]) {
        self.parts.push(Parts {
            address: String::new(),
            path: BTreeMap::new(),
            headers: turned_on(rows),
            auth: Auth::None,
            body: None,
        });
    }

    fn rows(&mut self, rows: &[Row]) {
        self.body(Body::Form {
            fields: turned_on(rows),
        });
    }

    fn descriptions(&mut self, rows: &[Row]) {
        for row in rows {
            self.read([&row.description]);
        }
    }

    /// Texts for people.
    fn read<const N: usize>(&mut self, texts: [&Option<String>; N]) {
        self.texts.extend(texts.into_iter().flatten().cloned());
    }

    fn body(&mut self, body: Body) {
        self.parts.push(Parts {
            address: String::new(),
            path: BTreeMap::new(),
            headers: Vec::new(),
            auth: Auth::None,
            body: Some(body),
        });
    }
}

fn turned_on(rows: &[Row]) -> Vec<Row> {
    let on = |row: &Row| Row {
        enabled: true,
        ..row.clone()
    };
    rows.iter().map(on).collect()
}

/// `text`, of an environment, without its `${…}`: what each person has there is not written.
fn without_each_persons(text: &str) -> String {
    let mut now = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("${") {
        now.push_str(before);
        now.push(' ');
        rest = after.split_once('}').map_or("", |(_, after)| after);
    }
    now + rest
}
