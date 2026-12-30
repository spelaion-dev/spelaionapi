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

/// Each one is known by what it says, and none of them has the variables of another.
#[test]
fn files_of_each_program_arrive_together() {
    let arrived = Arrived::of(&[OPENAPI, POSTMAN, INSOMNIA, BRUNO, POSTMANS]);
    // The one of an OpenAPI is called as its collection.
    let names = ["Local (P)", "Local (I)", "Local (B)", "Local"];
    assert_eq!(arrived.environments(), names);
    for (environment, at, sent) in [
        (names[0], "P/One", "GET http://p.example/p\n"),
        (names[1], "I/One", "GET http://i.example/i\n"),
        (names[2], "B/One", "GET http://b.example/b\n"),
        (names[3], "Local/One", "GET http://o.example/o\n"),
    ] {
        assert_eq!(arrived.sends(environment, at), sent);
    }
    // Postman's alone are as they were.
    let arrived = Arrived::of(&[POSTMAN, POSTMANS]);
    assert_eq!(arrived.environments(), ["Local"]);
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
            bruno(with_headers, many(10_000, &with_own), none.clone()),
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
    assert_eq!(refused, ["dots", "object", "headers", "environments"]);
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
