//! A folder, a request and an environment as their files `.bru` say them.

use std::collections::BTreeSet;

use super::bru::{Block, File, Pair, Says, value};
use super::environments::Environment;
use super::items::{self, Item};
use crate::importing::{Body, Common, Flat, Folder, Part, Request, Row};
use crate::postman::{NotPostman, Sensitive, What, for_people, sensitive_of};

/// The blocks that say a method and an address.
const METHODS: [&str; 10] = [
    "get", "post", "put", "delete", "patch", "options", "head", "connect", "trace", "http",
];

fn row(pair: &Pair) -> Row {
    Row {
        name: pair.name.clone(),
        value: pair.value.clone(),
        enabled: pair.is_on,
        description: pair.description.clone(),
    }
}

/// What a file has, and nothing has read yet.
struct Left<'a> {
    file: &'a File,
    read: Vec<String>,
}

impl<'a> Left<'a> {
    fn pairs(&mut self, name: &str) -> &'a [Pair] {
        self.read.push(name.to_owned());
        self.file.pairs(name)
    }

    fn text(&mut self, name: &str) -> &'a str {
        self.read.push(name.to_owned());
        self.file.text(name)
    }

    /// The names of the blocks that say something and that nothing has read.
    fn others(&self) -> impl Iterator<Item = &'a Block> {
        self.file.blocks.iter().filter(|block| {
            let says_any = match &block.says {
                Says::Pairs(all) => !all.is_empty(),
                Says::Text(text) => !text.trim().is_empty(),
                Says::List(all) => !all.is_empty(),
            };
            says_any && !self.read.contains(&block.name)
        })
    }
}

/// What a folder and a request both have, but who sends it.
fn common(left: &mut Left<'_>) -> Result<Common, NotPostman> {
    let mut left_out = Vec::new();
    let scripts = ["script:pre-request", "script:post-response", "tests"];
    let mut has_script = false;
    for name in scripts {
        has_script |= !left.text(name).trim().is_empty();
    }
    if has_script {
        left_out.push(What::Script);
    }
    let checks = left.pairs("assert").len();
    if checks > 0 {
        left_out.push(What::Checks(checks));
    }
    for pair in left.pairs("vars:post-response") {
        let name = pair.name.trim_start_matches('@');
        left_out.push(What::TakenFromAnswer(for_people(name)));
    }
    Ok(Common {
        headers: left.pairs("headers").iter().map(row).collect(),
        auth: None,
        variables: {
            let mut found = items::flat();
            variables(&mut found, left.pairs("vars:pre-request"), &mut left_out)?;
            found.variables
        },
        sensitive: sensitive(left.file),
        left_out,
    })
}

/// All that `file` has in the place of a credential, sent or not.
fn sensitive(file: &File) -> Vec<Sensitive> {
    let mut found = Vec::new();
    for block in &file.blocks {
        let Says::Pairs(pairs) = &block.says else {
            continue;
        };
        if block.name.starts_with("auth:") {
            let fields = pairs.iter();
            let fields = fields.map(|pair| (pair.name.clone(), pair.value.clone()));
            found.extend(sensitive_of(fields.collect()));
        } else if [
            "headers",
            "metadata",
            "query",
            "params:query",
            "params:path",
        ]
        .contains(&block.name.as_str())
        {
            found.extend(pairs.iter().map(|pair| row(pair).sensitive()));
        } else if ["ws", "grpc", "app"].contains(&block.name.as_str()) {
            // Nobody else reads the address of these.
            found.push(Sensitive::address(value(pairs, "url")));
        }
    }
    found
}

fn variables(found: &mut Flat, pairs: &[Pair], left_out: &mut Vec<What>) -> Result<(), NotPostman> {
    for pair in pairs {
        // It is of this one alone.
        let name = pair.name.trim_start_matches('@');
        if pair.is_on {
            items::add(found, name, pair.value.clone(), &pair.kind)?;
        } else {
            left_out.push(What::VariableOff(for_people(name)));
        }
    }
    Ok(())
}

/// The file of a folder, or of the whole collection.
pub(super) fn folder(file: &File, name: &str) -> Result<Folder, NotPostman> {
    let mut left = Left {
        file,
        read: Vec::new(),
    };
    let mut says = common(&mut left)?;
    let kind = value(left.pairs("auth"), "mode");
    let own = left.pairs(&format!("auth:{kind}"));
    says.auth = items::who_of_folder(items::who(&kind, |name| value(own, name)));
    let meta = left.pairs("meta");
    let own_name = value(meta, "name");
    says.left_out.extend(of_meta(meta));
    let description = left.text("docs").to_owned();
    says.left_out.extend(others(&left, &kind));
    Ok(Folder {
        name: if own_name.is_empty() {
            name.to_owned()
        } else {
            own_name
        },
        description,
        says,
        key: items::key(&value(meta, "seq")),
        ..Folder::default()
    })
}

fn of_meta(meta: &[Pair]) -> Option<What> {
    let tags = meta.iter().find(|pair| pair.name == "tags")?;
    (!tags.list.is_empty()).then(|| What::Part("tags".to_owned()))
}

/// The blocks that have no place here. What `kind` of authentication needs is said with it.
fn others(left: &Left<'_>, kind: &str) -> Vec<What> {
    let own = format!("auth:{kind}:");
    let mut found: Vec<What> = Vec::new();
    let mut told = BTreeSet::new();
    for block in left.others().filter(|block| !block.name.starts_with(&own)) {
        let is_body = block.name == "body" || block.name.starts_with("body:");
        let name = if is_body { "body" } else { &block.name };
        if !told.insert(name) {
            continue;
        }
        found.push(if is_body {
            What::BodyOff
        } else {
            What::Part(for_people(name))
        });
    }
    found
}

/// The file of a request, called as `name` when it does not say it.
pub(super) fn request(file: &File, name: &str) -> Result<Item, NotPostman> {
    let mut left = Left {
        file,
        read: vec!["example".to_owned(), "settings".to_owned()],
    };
    let meta = left.pairs("meta");
    let own_name = value(meta, "name");
    let name = if own_name.is_empty() {
        name.to_owned()
    } else {
        own_name
    };
    if let Some(what) = items::other_kind(&value(meta, "type")) {
        return Ok(Item::Other(name, what, sensitive(file)));
    }
    let Some(method) = METHODS.into_iter().find(|method| file.has(method)) else {
        let kind = ["grpc", "ws", "app"]
            .into_iter()
            .find(|kind| file.has(kind));
        let what = kind.and_then(items::other_kind);
        let what = what.unwrap_or_else(|| What::NotRead(for_people(&name)));
        return Ok(Item::Other(name, what, sensitive(file)));
    };
    let line = left.pairs(method);
    let mut says = common(&mut left)?;
    let kind = value(line, "auth");
    let own = left.pairs(&format!("auth:{kind}"));
    says.auth = items::who(&kind, |name| value(own, name));
    says.left_out.extend(of_meta(meta));
    let body = body(&value(line, "body"), &mut left, &mut says.left_out);
    let mut rows: Vec<Row> = left.pairs("query").iter().map(row).collect();
    rows.extend(left.pairs("params:query").iter().map(row));
    let path = left.pairs("params:path").iter();
    let path = path
        .map(|pair| (pair.name.clone(), pair.value.clone()))
        .collect();
    let description = left.text("docs").to_owned();
    let answers = file
        .blocks
        .iter()
        .filter(|block| block.name == "example")
        .count();
    if answers > 0 {
        says.left_out.push(What::Examples(answers));
    }
    says.left_out.extend(others(&left, &kind));
    let mut request = Request {
        name,
        description,
        says,
        method: if method == "http" {
            value(line, "method")
        } else {
            method.to_uppercase()
        },
        url: value(line, "url"),
        path,
        body,
        ..Request::default()
    };
    items::parameters(&mut request, rows);
    let settings = file.pairs("settings").iter();
    let settings = settings.map(|pair| (pair.name.clone(), pair.value.clone()));
    items::settings(&mut request, settings, false);
    request.key = items::key(&value(meta, "seq"));
    Ok(Item::Request(Box::new(request)))
}

fn body(kind: &str, left: &mut Left<'_>, left_out: &mut Vec<What>) -> Body {
    match kind {
        "" | "none" => Body::None,
        "formUrlEncoded" => {
            Body::Form(left.pairs("body:form-urlencoded").iter().map(row).collect())
        }
        "multipartForm" => {
            let pairs = left.pairs("body:multipart-form").iter();
            Body::Parts(pairs.flat_map(parts).collect())
        }
        "graphql" => items::graphql(left.text("body:graphql"), left.text("body:graphql:vars")),
        "file" => {
            let pairs = left.pairs("body:file").iter();
            let file = |pair: &Pair| {
                let names = files(&pair.value);
                let name = names.unwrap_or(&pair.value).to_owned();
                (name, pair.media.clone(), pair.is_on)
            };
            items::file_body(pairs.map(file).collect(), left_out)
        }
        kind => {
            // A block `body` is a JSON.
            let block = format!("body:{kind}");
            let is_old = kind == "json" && !left.file.has(&block);
            let text = left.text(if is_old { "body" } else { &block });
            items::text_body(kind, text).unwrap_or_else(|| {
                left_out.push(What::BodyKind(for_people(kind)));
                Body::None
            })
        }
    }
}

/// `a|b`, in `@file(a|b)`.
fn files(value: &str) -> Option<&str> {
    value.strip_prefix("@file(")?.strip_suffix(')')
}

/// A part of a body, or one for each of its files.
fn parts(pair: &Pair) -> Vec<Part> {
    let part = |value: &str, is_file: bool| Part {
        row: Row {
            value: value.to_owned(),
            ..row(pair)
        },
        is_file,
        media: pair.media.clone(),
    };
    match files(&pair.value) {
        Some(files) => {
            let names = files.split('|').filter(|name| !name.is_empty());
            names.map(|name| part(name, true)).collect()
        }
        None => vec![part(&pair.value, false)],
    }
}

pub(super) fn environment(file: &File, name: &str) -> Result<Environment, NotPostman> {
    let mut left_out = Vec::new();
    let mut found = items::flat();
    for block in &file.blocks {
        match (&block.says, block.name.as_str()) {
            (Says::Pairs(pairs), "vars") => {
                variables(&mut found, pairs, &mut left_out)?;
            }
            // Its value is in no file.
            (Says::List(names), "vars:secret") => {
                for name in names {
                    // One that is off is one too, if something gives it a value.
                    let own = name.strip_prefix('~').unwrap_or(name);
                    found.keep_secret(own.to_owned())?;
                    if own == name {
                        found.add(name.clone(), String::new())?;
                    } else {
                        left_out.push(What::VariableOff(for_people(own)));
                    }
                }
            }
            (Says::Pairs(_) | Says::Text(_) | Says::List(_), other) => {
                left_out.push(What::Part(for_people(other)));
            }
        }
    }
    let extends = file.pairs.iter().find(|pair| pair.name == "extends");
    if extends.is_some_and(|pair| !pair.list.is_empty()) {
        left_out.push(What::Part("extends".to_owned()));
    }
    let extends = extends.filter(|pair| pair.list.is_empty() && !pair.value.is_empty());
    Ok(Environment {
        name: name.to_owned(),
        own: found.variables,
        extends: extends.map(|pair| pair.value.clone()),
        left_out,
    })
}
