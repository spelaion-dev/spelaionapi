//! What the tests of every program need: an import that is written, and what each of its
//! requests sends then.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::json;
use spelaion_files::keychain::{Keychain, KeychainError};
use spelaion_files::{FileOf, Secret};
use url::form_urlencoded::byte_serialize;

use super::scopes::Scopes;
use super::*;
use crate::collections::TreeItem;
use crate::collections::{CollectionsFolder, Folder as Saved, around_variables};
use crate::environments::{EnvironmentsFolder, Values};
use crate::made_up::MadeUp;
use crate::postman::{SecretsGo, What, Worth};
use crate::send::Draft;

pub(crate) const SECRET: &str = "hunter2-the-secret";

#[derive(Default)]
struct Memory(Mutex<BTreeMap<String, String>>);

impl Keychain for Memory {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        let entries = self.0.lock().unwrap();
        Ok(entries.get(entry).map(|secret| Secret::new(secret.clone())))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        let mut entries = self.0.lock().unwrap();
        entries.insert(entry.to_owned(), secret.expose().to_owned());
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.0.lock().unwrap().remove(entry);
        Ok(())
    }
}

/// An import, in the folder of somebody.
pub(crate) struct Arrived {
    pub import: Import,
    dir: tempfile::TempDir,
    keychain: Memory,
}

impl Arrived {
    /// Some files, by what they say.
    pub fn of(texts: &[&str]) -> Self {
        Self::try_of(texts).unwrap_or_else(|error| panic!("{error}"))
    }

    pub fn try_of(texts: &[&str]) -> Result<Self, NotPostman> {
        Ok(Self::new(import_of(texts)?))
    }

    /// Files and folders of the disk.
    pub fn read(paths: &[&Path]) -> Self {
        match read_files(paths, &Choices::default()) {
            Ok(read) => Self::new(read.import),
            Err(error) => panic!("{error}"),
        }
    }

    fn new(import: Import) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let arrived = Self {
            import,
            dir,
            keychain: Memory::default(),
        };
        let written = arrived.import.write(
            &arrived.requests(),
            &EnvironmentsFolder::personal(arrived.dir.path()),
            SecretsGo::ToTheKeychain,
            &arrived.keychain,
        );
        if let Err(error) = written {
            panic!("{error}");
        }
        arrived
    }

    fn requests(&self) -> CollectionsFolder {
        CollectionsFolder::new(self.dir.path(), FileOf::Person)
    }

    /// Every file, with what it says.
    pub fn files(&self) -> Vec<(PathBuf, String)> {
        let mut found = Vec::new();
        let mut folders = vec![self.dir.path().to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let text = std::fs::read_to_string(&path).unwrap();
                    found.push((path, text));
                }
            }
        }
        found
    }

    /// No file has `secret`, nor does what is told; the keychain does.
    pub fn hides(&self, secret: &str) {
        for (file, text) in self.files() {
            assert!(!text.contains(secret), "{}\n{text}", file.display());
            assert!(!file.display().to_string().contains(secret));
        }
        let told = format!("{:?} {:?}", self.import.left_out, self.import.no_value);
        assert!(!told.contains(secret), "{told}");
    }

    pub fn keeps(&self, secret: &str) {
        self.hides(secret);
        let kept = self.keychain.0.lock().unwrap();
        assert!(kept.values().any(|one| one.contains(secret)), "{kept:?}");
    }

    pub fn keychain_is_empty(&self) -> bool {
        self.keychain.0.lock().unwrap().is_empty()
    }

    /// What is told, each as `Where/it/is: What`.
    pub fn told(&self) -> Vec<String> {
        let one =
            |one: &crate::postman::LeftOut| format!("{}: {:?}", one.place.join("/"), one.what);
        self.import.left_out.iter().map(one).collect()
    }

    pub fn tells(&self, place: &str, what: &What) {
        let there =
            |one: &crate::postman::LeftOut| one.place.join("/") == place && one.what == *what;
        let is_there = self.import.left_out.iter().any(there);
        assert!(is_there, "{place}: {what:?} is not in {:#?}", self.told());
    }

    /// The names of the environments.
    /// What is in the folder `at`, by the names that people see, in its order and with its numbers.
    pub fn in_order(&self, at: &str) -> Vec<(String, Option<i64>)> {
        let all = self.requests().load();
        let mut parts = at.split('/');
        let named =
            |folders: &[Saved], name: &str| folders.iter().position(|one| one.name() == name);
        let mut there = &all.collections[named(&all.collections, parts.next().unwrap()).unwrap()];
        for part in parts {
            there = &there.folders[named(&there.folders, part).unwrap()];
        }
        let items = there.in_order().into_iter();
        items
            .map(|item| match item {
                TreeItem::Folder(id) => {
                    let one = there.folders.iter().find(|one| one.id == id).unwrap();
                    (format!("{}/", one.name()), one.order())
                }
                TreeItem::Request(id) => {
                    let one = there.requests.iter().find(|one| one.id == id).unwrap();
                    (one.name().to_owned(), one.order())
                }
            })
            .collect()
    }

    pub fn environments(&self) -> Vec<&str> {
        let all = self.import.environments.iter();
        all.map(|one| one.name.as_str()).collect()
    }

    /// What `variable` is worth: a secret that is asked for is `?`.
    pub fn worth(&self, environment: &str, variable: &str) -> Option<(String, bool)> {
        worth_in(&self.import, environment, variable)
    }

    /// What the request `at` (`Shop/Orders/Search`) sends in `environment`: its first line, each
    /// header that is its own in order of name, and its body. Or why it is not sent.
    pub fn sends(&self, environment: &str, at: &str) -> String {
        let folder = self.requests();
        let all = folder.load();
        assert!(all.problems.is_empty(), "{:?}", all.problems);
        let names: Vec<&str> = at.split('/').collect();
        let (request, folders) = names.split_last().unwrap();
        let mut inside: &[Saved] = &all.collections;
        let mut last = None;
        for name in folders {
            let next = inside.iter().find(|one| one.name() == *name);
            let next = next.unwrap_or_else(|| panic!("{at}: no {name}"));
            inside = &next.folders;
            last = Some(next);
        }
        let last = last.unwrap();
        let entry = last.requests.iter().find(|one| one.name() == *request);
        let entry = entry.unwrap_or_else(|| panic!("{at}: {:#?}", self.told()));
        let says = entry.content.as_ref().unwrap();
        let encoded = |text: &str| {
            around_variables(text, |text| {
                let one = byte_serialize(text.as_bytes()).collect::<String>();
                one.replace('+', "%20")
            })
        };
        let on = says.query.iter().filter(|row| row.enabled);
        let query: Vec<String> = on
            .map(|row| match &row.value {
                Some(value) => format!("{}={}", encoded(&row.name), encoded(value)),
                None => encoded(&row.name),
            })
            .collect();
        let sign = if query.is_empty() { "" } else { "?" };
        let mut draft = Draft {
            method: says.method.clone(),
            address: format!("{}{sign}{}", says.url, query.join("&")),
            path: says.path.clone(),
            headers: says.headers.clone(),
            body: says.body.clone(),
            auth: says.auth.clone(),
            options: says.options.clone(),
        };
        let mut given = folder.given_in(&last.id).unwrap();
        let mut making = MadeUp::now();
        given.made_up(&mut making);
        draft.made_up(&mut making, true);
        let values = Values::of(values_in(&self.import, environment));
        let sending = crate::send::For::Sending;
        let made = match draft.outgoing_with(Some(given.clone()), &values, sending) {
            Ok(made) => made.outgoing,
            Err(problem) => return problem.to_string(),
        };
        // As the app does before it sends one.
        let uses = draft.uses(Some(given)).unwrap();
        if let Some(name) = draft.unknown_in_server(&uses, |name| values.text(name)) {
            return format!("the secret of `{name}` cannot be the name of a host");
        }
        let usual = ["accept", "accept-encoding", "user-agent"];
        // An empty body is none.
        let is_nothing = |name: &str, value: &str| name == "content-length" && value == "0";
        let headers = made.sent_headers();
        let mut headers: Vec<String> = headers
            .filter(|(name, value)| !is_nothing(name, value))
            .filter(|(name, value)| !usual.contains(&name.as_str()) || !is_usual(name, value))
            .map(|(name, value)| format!("{name}: {value}\n"))
            .collect();
        headers.sort();
        let body = made.body_text();
        format!(
            "{} {}\n{}{body}",
            made.method(),
            made.address(),
            headers.concat()
        )
    }
}

/// What `variable` is worth in an import that nobody writes, as `Arrived::worth`.
pub(crate) fn worth_in(
    import: &Import,
    environment: &str,
    variable: &str,
) -> Option<(String, bool)> {
    values_in(import, environment)
        .into_iter()
        .find(|(name, ..)| name == variable)
        .map(|(_, value, is_secret)| (value, is_secret))
}

fn values_in(import: &Import, environment: &str) -> Vec<(String, String, bool)> {
    let mut all = import.environments.iter();
    let own = all.find(|one| one.name == environment);
    let own = own.unwrap_or_else(|| panic!("no {environment}"));
    let worth = |worth: &Worth| match worth {
        Worth::Text(text) => (text.clone(), false),
        Worth::Secret(secret) => (secret.expose().to_owned(), true),
        Worth::Asked => ("?".to_owned(), true),
    };
    let one = |name: &str, (value, is_secret)| (name.to_owned(), value, is_secret);
    let all = own.variables.iter();
    all.map(|variable| one(&variable.name, worth(&variable.worth)))
        .collect()
}

/// What some files say, and nobody writes.
pub(crate) fn import_of(texts: &[&str]) -> Result<Import, NotPostman> {
    let mut files = Files::default();
    for text in texts {
        files.add(text, None, &Choices::default())?;
    }
    Ok(files.together()?.import)
}

/// Whether nobody wrote it: the app puts it when it is not there.
fn is_usual(name: &str, value: &str) -> bool {
    let plain = Draft {
        method: "GET".to_owned(),
        address: "http://a".to_owned(),
        ..Draft::default()
    };
    let plain = plain.outgoing().unwrap();
    plain
        .sent_headers()
        .any(|(own, usual)| own == name && usual == value)
}

const POSTMAN: &str = r#"{ "info": { "name": "P" }, "item": [
    { "name": "One", "request": { "method": "GET", "url": "{{host}}/p" } }] }"#;
const POSTMANS: &str =
    r#"{ "name": "Local", "values": [{ "key": "host", "value": "http://p.example" }] }"#;
const INSOMNIA: &str = r#"
type: collection.insomnia.rest/5.0
name: I
collection: [{ name: One, method: GET, url: "{{ _.host }}/i", meta: { id: req_1 } }]
environments:
  name: Base
  data: { host: http://i.example }
  subEnvironments: [{ name: Local, data: {} }]
"#;
const BRUNO: &str = r#"
opencollection: 1.0.0
info: { name: B }
config: { environments: [{ name: Local, variables: [{ name: host, value: http://b.example }] }] }
items: [{ info: { name: One, type: http }, http: { method: GET, url: "{{host}}/b" } }]
"#;
const OPENAPI: &str = r#"
openapi: 3.1.0
info: { title: Local }
servers: [{ url: "http://o.example" }]
paths: { /o: { get: { summary: One } } }
"#;
const YAAK: &str = r#"{ "yaakVersion": "2026.9.1", "yaakSchema": 4, "resources": {
    "workspaces": [{ "id": "wk", "name": "Y" }],
    "environments": [
        { "id": "e0", "workspaceId": "wk", "name": "Global", "parentModel": "workspace",
          "variables": [{ "enabled": true, "name": "host", "value": "http://y.example" }] },
        { "id": "e1", "workspaceId": "wk", "name": "Local", "parentModel": "environment",
          "variables": [] }],
    "httpRequests": [
        { "id": "rq", "workspaceId": "wk", "name": "One", "method": "GET", "url": "${[ host ]}/y" }] } }"#;
const HOPPSCOTCH: &str = r#"[{ "v": 12, "name": "H", "folders": [], "requests": [
    { "v": "17", "name": "One", "method": "GET", "endpoint": "<<host>>/h" }] }]"#;
const HOPPSCOTCHS: &str = r#"{ "v": 2, "id": "e", "name": "Local", "variables": [
    { "key": "host", "initialValue": "http://h.example", "currentValue": "", "secret": false }] }"#;

/// Each one is known by what it says, and none of them has the variables of another.
#[test]
fn files_of_each_program_arrive_together() {
    let arrived = Arrived::of(&[
        OPENAPI,
        HOPPSCOTCHS,
        POSTMAN,
        YAAK,
        INSOMNIA,
        BRUNO,
        POSTMANS,
        HOPPSCOTCH,
    ]);
    // The one of an OpenAPI is called as its collection.
    let names = [
        "Local (P)",
        "Local (I)",
        "Local (B)",
        "Local (Y)",
        "Local (H)",
        "Local",
    ];
    assert_eq!(arrived.environments(), names);
    for (environment, at, sent) in [
        (names[0], "P/One", "GET http://p.example/p\n"),
        (names[1], "I/One", "GET http://i.example/i\n"),
        (names[2], "B/One", "GET http://b.example/b\n"),
        (names[3], "Y/One", "GET http://y.example/y\n"),
        (names[4], "H/One", "GET http://h.example/h\n"),
        (names[5], "Local/One", "GET http://o.example/o\n"),
    ] {
        assert_eq!(arrived.sends(environment, at), sent);
    }
    // Postman's alone are as they were.
    let arrived = Arrived::of(&[POSTMAN, POSTMANS]);
    assert_eq!(arrived.environments(), ["Local"]);
}

/// A request that says the same in each of three programs: a header, a parameter or a body.
fn that_says(place: &str, name: &str, value: &str) -> [String; 3] {
    let one = |on: &str, name_is: &str| json!([{ name_is: name, "value": value, on: true }]);
    let none = || json!([]);
    let is = |other: &str| place == other;
    let or = |is: bool, rows: serde_json::Value| if is { rows } else { none() };
    let yaak = json!({ "yaakVersion": "2026.9.1", "yaakSchema": 4, "resources": {
        "workspaces": [{ "id": "wk", "name": "Y" }],
        "httpRequests": [{ "id": "rq", "workspaceId": "wk", "name": "One", "method": "POST",
            "url": "http://a.example",
            "headers": or(is("header"), one("enabled", "name")),
            "urlParameters": or(is("query"), one("enabled", "name")),
            "bodyType": is("body").then_some("application/json"),
            "body": if is("body") { json!({ "text": value }) } else { json!({}) } }] } });
    let hoppscotch = json!([{ "v": 12, "name": "H", "folders": [], "requests": [{ "v": "17",
        "name": "One", "method": "POST", "endpoint": "http://a.example",
        "headers": or(is("header"), one("active", "key")),
        "params": or(is("query"), one("active", "key")),
        "body": { "contentType": is("body").then_some("application/json"),
            "body": is("body").then_some(value) } }] }]);
    let says = json!([{ "name": name, "in": place, "required": true, "example": value }]);
    let mut operation = json!({ "summary": "One", "parameters": or(!is("body"), says) });
    if is("body") {
        operation["requestBody"] =
            json!({ "content": { "application/json": { "example": value } } });
    }
    let openapi = json!({ "openapi": "3.1.0", "info": { "title": "O" },
        "servers": [{ "url": "http://a.example" }], "paths": { "/": { "post": operation } } });
    [yaak, hoppscotch, openapi].map(|says| says.to_string())
}

/// What the only request of the collection `at` says, with no spaces: a body can be laid out.
fn said_by(import: &Import, at: usize) -> String {
    let request = &import.collections[at].requests[0].says;
    let said = format!(
        "{:?} {:?} {:?}",
        request.headers, request.query, request.body
    );
    said.replace("\\n", "").replace(' ', "")
}

/// One place alone decides what is a secret: the same is one in the same place, whoever says it,
/// and in the same way when they arrive together.
#[test]
fn a_secret_is_hidden_in_the_same_way_whoever_it_is_of() {
    let token = "ghp_0123456789abcdefghijABCDEFGHIJ012345";
    let escaped = format!(r"see https:\/\/ana:{SECRET}@b.example\/x");
    for (place, name, value, secret) in [
        ("header", "X-Api-Key", SECRET.to_owned(), Some(SECRET)),
        ("header", "X-Client", token.to_owned(), Some(token)),
        ("header", "X-Client", escaped.clone(), Some(SECRET)),
        ("header", "X-Client", "web".to_owned(), None),
        ("query", "token", SECRET.to_owned(), Some(SECRET)),
        (
            "query",
            "next",
            format!("https://ana:{SECRET}@b.example/"),
            Some(SECRET),
        ),
        (
            "query",
            "next",
            format!("https://b.example/?a=1&token={SECRET}"),
            Some(SECRET),
        ),
        ("query", "page", "2".to_owned(), None),
        (
            "body",
            "",
            json!({ "a": 1, "password": SECRET }).to_string(),
            Some(SECRET),
        ),
        (
            "body",
            "",
            json!({ "a": json!({ "password": SECRET }).to_string() }).to_string(),
            Some(SECRET),
        ),
        ("body", "", json!({ "a": token }).to_string(), Some(token)),
        ("body", "", json!({ "a": 1 }).to_string(), None),
    ] {
        let texts = that_says(place, name, &value);
        let [yaak, hoppscotch, openapi] = &texts;
        let together = Arrived::of(&[openapi, yaak, hoppscotch]);
        let alone = texts.each_ref().map(|text| Arrived::of(&[text]));
        println!("{place} {name} {value}");
        let said = alone.each_ref().map(|one| said_by(&one.import, 0));
        for (at, one) in said.iter().enumerate() {
            assert_eq!(said_by(&together.import, at), *one);
            assert_eq!(*one, said[0]);
        }
        match secret {
            Some(secret) => {
                // An example of a document is nobody's secret: it is asked for, and kept nowhere.
                together.keeps(secret);
                alone[0].keeps(secret);
                alone[1].keeps(secret);
                alone[2].hides(secret);
                assert!(alone[2].keychain_is_empty());
            }
            None => assert!(together.keychain_is_empty()),
        }
    }
}

/// What a document says that is a password is one in it, and not in what arrives with it. Nor is
/// what others have as a credential one in the document.
#[test]
fn what_one_says_that_is_a_secret_is_not_one_of_another() {
    let [yaak, hoppscotch, _] = that_says("header", "shade", "blue");
    let openapi = format!(
        r#"{{ "openapi": "3.1.0", "info": {{ "title": "O" }}, "paths": {{ "/": {{ "get": {{ "summary": "One",
        "parameters": [
            {{ "name": "shade", "in": "header", "required": true, "example": "{SECRET}",
               "schema": {{ "type": "string", "format": "password" }} }},
            {{ "name": "plain", "in": "header", "required": true, "example": "red" }}] }} }} }} }}"#
    );
    let credential = json!({ "yaakVersion": "2026.9.1", "yaakSchema": 4, "resources": {
        "workspaces": [{ "id": "wk", "name": "Z" }],
        "environments": [{ "id": "e", "workspaceId": "wk", "name": "Global",
            "parentModel": "workspace",
            "variables": [{ "enabled": true, "name": "plain", "value": SECRET }] }],
        "httpRequests": [{ "id": "rq", "workspaceId": "wk", "name": "One", "method": "GET",
            "url": "http://a.example", "authenticationType": "bearer",
            "authentication": { "token": "${[ plain ]}", "disabled": true } }] } })
    .to_string();
    for texts in [
        [&openapi, &yaak, &hoppscotch, &credential],
        [&credential, &hoppscotch, &yaak, &openapi],
    ] {
        let arrived = Arrived::of(&texts.map(String::as_str));
        arrived.keeps(SECRET);
        let all = &arrived.import.collections;
        for (at, one) in all.iter().enumerate() {
            let said = said_by(&arrived.import, at);
            match one.name.as_str() {
                "Y" | "H" => assert!(said.contains("blue"), "{said}"),
                "O" => assert!(said.contains("{{shade}}") && said.contains("red"), "{said}"),
                _ => {}
            }
        }
    }
}

/// With one that is not read, nothing is.
#[test]
fn a_file_that_is_not_read_stops_all_of_them() {
    let folder = tempfile::tempdir().unwrap();
    let put = |name: &str, text: &str| {
        let file = folder.path().join(name);
        std::fs::write(&file, text).unwrap();
        file
    };
    let fine = put("fine.yaml", INSOMNIA);
    for (name, text) in [
        ("broken.json", format!("{{ \"password\": \"{SECRET}\"")),
        ("broken.yaml", format!("a: [{SECRET}")),
        ("other.toml", format!("password = \"{SECRET}\"")),
        ("one.bru", format!("vars {{\n  password: {SECRET}\n}}")),
        ("empty.yaml", String::new()),
    ] {
        let error = read_files(&[&fine, &put(name, &text)], &Choices::default())
            .map(|_| ())
            .unwrap_err();
        assert!(error.file.ends_with(name), "{error}");
        assert!(!error.to_string().contains(SECRET), "{error}");
        assert!(!format!("{error:?}").contains(SECRET));
    }
    let error = read_files(&[folder.path().join("none.yaml")], &Choices::default())
        .map(|_| ())
        .unwrap_err();
    assert!(matches!(error.problem, NotPostman::Unreadable { .. }));
}

/// A few lines that say more than there is: an alias of an alias, or a variable of a variable.
#[test]
fn what_grows_without_end_is_refused() {
    let nine = |one: &str| [one; 9].join(", ");
    let mut bomb = "type: collection.insomnia.rest/5.0\na0: &a0 [x]\n".to_owned();
    for n in 1..12 {
        bomb.push_str(&format!(
            "a{n}: &a{n} [{}]\n",
            nine(&format!("*a{}", n - 1))
        ));
    }
    let problem = Arrived::try_of(&[&bomb]).err();
    assert!(
        matches!(problem, Some(NotPostman::NotYaml { .. })),
        "{problem:?}"
    );

    // Folders in folders, each with every variable again, made of the one before.
    let own: Vec<String> = (0..60)
        .map(|n| format!("v{n}: \"{{{{ v{} }}}}{{{{ v{} }}}}\"", n + 1, n + 1))
        .collect();
    let mut deep = "type: collection.insomnia.rest/5.0\nname: D\ncollection:\n".to_owned();
    for n in 0..30 {
        let before = " ".repeat(n * 2);
        let own = own.join(", ");
        deep.push_str(&format!(
            "{before}- name: f\n{before}  environment: {{ {own} }}\n{before}  children:\n"
        ));
    }
    let before = " ".repeat(60);
    deep.push_str(&format!(
        "{before}- {{ name: r, method: GET, url: \"{{{{ v0 }}}}\" }}\n"
    ));
    let started = cpu_time::ThreadTime::now();
    let read = Arrived::try_of(&[&deep]);
    assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
    assert!(read.is_ok() || read.err() == Some(NotPostman::TooLarge));
}

/// The same limit for any of them: it is of the YAML, before it is known whose it is.
#[test]
fn an_alias_of_an_alias_is_refused_whoever_it_is_of() {
    let mut bomb = "a0: &a0 [x]\n".to_owned();
    for n in 1..12 {
        let nine = [format!("*a{}", n - 1).as_str(); 9].join(", ");
        bomb.push_str(&format!("a{n}: &a{n} [{nine}]\n"));
    }
    for start in [
        "yaakVersion: 2026.9.1\nyaakSchema: 4\nresources: {}\n",
        "v: 12\nname: H\nfolders: []\nrequests: []\n",
        "openapi: 3.1.0\ninfo: { title: O }\npaths: {}\n",
    ] {
        let problem = Arrived::try_of(&[&format!("{start}{bomb}")]).err();
        assert!(
            matches!(problem, Some(NotPostman::NotYaml { .. })),
            "{start} {problem:?}"
        );
        assert_ne!(
            Arrived::try_of(&[start]).err(),
            Some(NotPostman::Neither),
            "{start}"
        );
    }
}

/// What is not sent counts too, and each of its variables does: a program can write them in other
/// ways than with two braces.
#[test]
fn what_is_not_sent_has_a_limit_too() {
    let pieces = |text: &str| -> Vec<Piece> {
        let names = text.split_terminator(' ');
        names.map(|name| Piece::Name(name.to_owned())).collect()
    };
    let is_too_much = |text: &str| {
        let one = Variable {
            name: "a".to_owned(),
            value: "1".to_owned(),
            inside: Vec::new(),
        };
        let all = Variables {
            all: vec![one],
            ..Variables::default()
        };
        let mut scopes = Scopes::new(pieces, |_| false, all, Vec::new(), BTreeSet::new());
        // Nearly all that there is.
        scopes.works((1 << 30) - 100_000);
        let known = scopes.known(text);
        assert_eq!(known.is_none(), scopes.is_too_much());
        scopes.is_too_much()
    };
    assert!(!is_too_much("a"));
    assert!(!is_too_much(&"a ".repeat(100)));
    assert!(is_too_much(&"a ".repeat(1_000)));
}

/// The name that says that something is a secret can be one that a variable cannot have here.
#[test]
fn a_secret_is_one_whatever_its_name_is_here() {
    let long = format!("{} password", "a long name ".repeat(8).trim());
    for name in ["contraseña", "clave de paso", "mi.contraseña", &long] {
        let data = json!({ name: SECRET, "host": "http://a.example" });
        let insomnia = json!({ "type": "collection.insomnia.rest/5.0", "name": "I",
            "environments": { "name": "E", "data": data } });
        let variables = json!([{ "name": name, "value": SECRET }]);
        let bruno = json!({ "opencollection": "1.0.0", "info": { "name": "B" },
            "config": { "environments": [{ "name": "E", "variables": variables }] },
            "items": [{ "info": { "name": "F", "type": "folder" },
                "request": { "variables": variables }, "items": [] }] });
        for file in [insomnia, bruno] {
            Arrived::of(&[&file.to_string()]).keeps(SECRET);
        }
    }
}

/// A file that asks for more than anybody writes ends soon, whether it is read or not.
#[test]
fn nothing_grows_without_end() {
    let many = |n: usize, one: &dyn Fn(usize) -> Value| Value::Array((0..n).map(one).collect());
    let insomnia = |collection: Value, environments: Value| {
        json!({ "type": "collection.insomnia.rest/5.0", "name": "I",
            "collection": collection, "environments": environments })
    };
    let bruno = |says: Value, items: Value, environments: Value| {
        json!({ "opencollection": "1.0.0", "info": { "name": "B" }, "request": says,
            "config": { "environments": environments }, "items": items })
    };
    let get = |n: usize, url: &str| json!({ "info": { "name": format!("R{n}"), "type": "http" }, "http": { "method": "GET", "url": url } });
    let own =
        |n: usize| json!({ "name": format!("F{n}"), "children": [], "environment": { "x": n } });
    let none = Value::Null;
    let base = json!({ "name": "Base", "data": { "host": "http://a.example" } });
    let body = |text: String| {
        let one = json!({ "name": "One", "method": "POST", "url": "http://a.example",
            "body": { "mimeType": "text/plain", "text": text } });
        insomnia(json!([one]), base.clone())
    };
    let tags: String = (0..60_000).map(|n| format!("{{% t {n} %}}")).collect();
    let path: String = (0..40_000).map(|n| format!("/:p{n}")).collect();
    let mut in_path = get(0, &format!("http://a.example{path}"));
    in_path["http"]["params"] = many(
        40_000,
        &|n| json!({ "name": format!("p{n}"), "value": "a/b", "type": "path" }),
    );
    let with_headers = json!({ "headers": [
        { "name": "X-A", "value": "{{h}}", "description": "d".repeat(200_000) }] });
    let with_own = |n: usize| {
        let mut one = get(n, "http://a.example");
        one["runtime"] = json!({ "variables": [{ "name": "h", "value": n.to_string() }] });
        one["request"] = one["runtime"].clone();
        one
    };
    let elsewhere = |n: usize| get(n, &format!("http://s{n}.example"));
    let named = |n: usize| json!({ "name": format!("v{n}"), "value": "1" });
    // It is inside of as many others as it has dots.
    let dots = json!([{ "name": "b", "value": "1", "secret": true },
        { "name": format!("a{}", ".a".repeat(200_000)), "value": "1" }]);
    // Each request makes another one of the object, with the names of all that it has.
    let mut parts: Value = (0..3_000).map(|n| (format!("p{n}"), json!("1"))).collect();
    parts["h"] = json!("{{h}}");
    let object = json!({ "variables": [
        { "name": "o", "value": { "type": "object", "data": parts.to_string() } }] });
    let with_object = |n: usize| {
        let mut one = with_own(n);
        one["http"]["url"] = json!("http://a.example/{{o}}");
        one
    };
    let files = [
        ("quotes", body("{{\\\"}}".repeat(150_000))),
        ("tags", body(tags)),
        ("folders", insomnia(many(10_000, &own), base.clone())),
        ("path", bruno(none.clone(), json!([in_path]), none.clone())),
        (
            "dots",
            bruno(json!({ "variables": dots }), none.clone(), none.clone()),
        ),
        (
            "object",
            bruno(object, many(5_000, &with_object), none.clone()),
        ),
        (
            "headers",
            bruno(with_headers.clone(), many(10_000, &with_own), none.clone()),
        ),
        // Each request says again what its folder does, which is for another server.
        (
            "servers",
            bruno(with_headers, many(10_000, &elsewhere), none.clone()),
        ),
        (
            "chain",
            bruno(
                none.clone(),
                none.clone(),
                many(
                    20_000,
                    &|n| json!({ "name": format!("E{}", n + 1), "extends": format!("E{n}") }),
                ),
            ),
        ),
        (
            "environments",
            bruno(
                json!({ "variables": many(4_000, &named) }),
                none.clone(),
                many(
                    4_000,
                    &|n| json!({ "name": format!("E{n}"), "variables": [] }),
                ),
            ),
        ),
    ];
    let mut refused = Vec::new();
    for (name, file) in files {
        let text = file.to_string();
        let started = cpu_time::ThreadTime::now();
        let mut files = Files::default();
        let read = files
            .add(&text, None, &Choices::default())
            .and_then(|()| files.together());
        assert!(
            started.elapsed().as_secs() < 60,
            "{name}: {:?}",
            started.elapsed()
        );
        eprintln!("{name}: {:?} {}", started.elapsed(), read.is_ok());
        if read.is_err() {
            refused.push(name);
        }
    }
    assert_eq!(
        refused,
        ["dots", "object", "headers", "servers", "environments"]
    );
}

/// This one says no order. Its collection goes last when the others have one, and what is in it,
/// where all is new, gets none.
#[test]
fn an_import_goes_last_and_what_is_in_it_has_no_number() {
    let file = r#"{"_type": "export", "__export_format": 4, "resources": [
        {"_id": "wrk_1", "_type": "workspace", "name": "Shop"},
        {"_id": "req_1", "_type": "request", "parentId": "wrk_1", "name": "A", "url": "http://a.test"},
        {"_id": "req_2", "_type": "request", "parentId": "wrk_1", "name": "B", "url": "http://a.test"}
    ]}"#;
    let arrived = Arrived::of(&[file]);
    let requests = arrived.requests();
    let first = TreeItem::Folder(requests.create_folder(None, "First").unwrap());
    let shop = TreeItem::Folder("shop".into());
    requests.place(&shop, None, Some(&first)).unwrap();
    let environments = EnvironmentsFolder::personal(arrived.dir.path());
    let secrets = SecretsGo::ToTheKeychain;
    let written = arrived
        .import
        .write(&requests, &environments, secrets, &arrived.keychain);
    let ids = written
        .unwrap_or_else(|error| panic!("{error}"))
        .collections;
    assert_eq!(ids, ["shop-2"]);
    let all = requests.load();
    let orders = all.collections.iter().map(|one| (&*one.id, one.order()));
    let mut orders: Vec<_> = orders.collect();
    orders.sort();
    assert_eq!(
        orders,
        [
            ("first", Some(200)),
            ("shop", Some(100)),
            ("shop-2", Some(300))
        ]
    );
    for id in ["shop-2/a", "shop-2/b"] {
        assert_eq!(requests.read_request(id).unwrap().unwrap().order, None);
    }
}
