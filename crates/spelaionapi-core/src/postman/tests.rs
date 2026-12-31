use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::{Value as Json, json};
use spelaion_files::FileOf;
use spelaion_files::keychain::{Keychain, KeychainError};
use spelaion_files::secret_reading::SecretSources;

use super::secret_places::description;
use super::*;
use crate::collections::{
    Auth, Body, Collections, CollectionsFolder, Content, Folder, GraphQl, GraphQlDocument, Request,
};
use crate::environments::{Environment, EnvironmentsFolder, Ready, RequestOf, Step, Unsent, Value};
use crate::graphql::LOGIN;
use crate::importing::tests::Arrived;
use crate::proxy::PersonsProxy;
use crate::random_texts::random_texts;
use crate::secrets::Said;
use crate::send::{Client, Draft, SendState};

const SECRET: &str = "hunter2-the-secret";

#[derive(Default)]
struct Memory {
    entries: Mutex<BTreeMap<String, String>>,
    is_missing: bool,
}

impl Keychain for Memory {
    fn available(&self) -> bool {
        !self.is_missing
    }
    fn get(&self, entry: &str) -> Result<Option<Secret>, KeychainError> {
        let entries = self.entries.lock().unwrap();
        Ok(entries.get(entry).map(|secret| Secret::new(secret.clone())))
    }
    fn set(&self, entry: &str, secret: &Secret) -> Result<(), KeychainError> {
        let mut entries = self.entries.lock().unwrap();
        entries.insert(entry.to_owned(), secret.expose().to_owned());
        Ok(())
    }
    fn delete(&self, entry: &str) -> Result<(), KeychainError> {
        self.entries.lock().unwrap().remove(entry);
        Ok(())
    }
}

struct Person {
    dir: tempfile::TempDir,
    keychain: Memory,
}

impl Person {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            keychain: Memory::default(),
        }
    }

    fn requests(&self) -> CollectionsFolder {
        CollectionsFolder::new(self.dir.path(), FileOf::Person)
    }

    fn environments(&self) -> EnvironmentsFolder {
        EnvironmentsFolder::personal(self.dir.path())
    }

    fn write(&self, import: &Import, secrets: SecretsGo) -> Written {
        let written = import.write(
            &self.requests(),
            &self.environments(),
            secrets,
            &self.keychain,
        );
        written.unwrap()
    }

    /// Every file, with what it says.
    fn files(&self) -> Vec<(PathBuf, String)> {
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

    fn all(&self) -> Collections {
        let all = self.requests().load();
        assert!(all.problems.is_empty());
        all
    }

    fn environment(&self, id: &str) -> Environment {
        self.environments().open(id).unwrap().says
    }
}

fn collection(says: Json) -> Json {
    let mut whole = json!({
        "info": {
            "name": "Shop",
            "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json",
        },
    });
    for (field, value) in says.as_object().unwrap() {
        whole[field] = value.clone();
    }
    whole
}

fn read(files: &[Json]) -> Import {
    let texts: Vec<_> = files
        .iter()
        .map(|says| ("file.json".to_owned(), says.to_string()))
        .collect();
    match read_postman(&texts) {
        Ok(import) => import,
        Err(error) => panic!("{error}"),
    }
}

/// A request alone in a collection, as it is read, and what was left out of it.
fn one(request: Json) -> (Request, Import) {
    let item = json!({ "name": "One", "request": request });
    let import = read(&[collection(json!({ "item": [item] }))]);
    let Some(first) = import.collections[0].requests.first() else {
        panic!("{:?}", import.left_out);
    };
    (first.says.clone(), import)
}

fn whats(import: &Import) -> Vec<&What> {
    import.left_out.iter().map(|one| &one.what).collect()
}

fn shop() -> Json {
    collection(json!({
        "auth": { "type": "bearer", "bearer": [{ "key": "token", "value": "{{token}}" }] },
        "variable": [
            { "key": "base", "value": "https://api.shop.example" },
            { "key": "token", "value": SECRET },
        ],
        "event": [{ "listen": "prerequest", "script": { "exec": ["steal(pm.environment)"] } }],
        "item": [
            {
                "name": "Orders",
                "description": { "content": "What is bought" },
                "item": [
                    {
                        "name": "Search",
                        "event": [{ "listen": "test", "script": { "exec": ["pm.test()"] } }],
                        "response": [{ "name": "Fine" }, { "name": "Not fine" }],
                        "request": {
                            "method": "GET",
                            "url": {
                                "raw": "{{base}}/customers/:customer/orders?status=open&note=a%20b",
                                "query": [
                                    { "key": "status", "value": "open" },
                                    { "key": "note", "value": "a%20b" },
                                    { "key": "from", "value": "2026", "disabled": true },
                                    { "key": "expand", "value": null },
                                ],
                                "variable": [{ "key": "customer", "value": "42" }],
                            },
                        },
                    },
                    {
                        "name": "Create",
                        "request": {
                            "method": "POST",
                            "header": [{ "key": "X-Trace", "value": "1" }],
                            "body": {
                                "mode": "raw",
                                "raw": "{\r\n  \"customer\": 42\r\n}",
                                "options": { "raw": { "language": "json" } },
                            },
                            "url": "{{base}}/orders",
                        },
                    },
                ],
            },
            {
                "name": "Log in",
                "request": {
                    "auth": { "type": "noauth" },
                    "method": "POST",
                    "url": "https://login.shop.example/token",
                    "body": {
                        "mode": "urlencoded",
                        "urlencoded": [
                            { "key": "user", "value": "ana" },
                            { "key": "password", "value": "another secret" },
                        ],
                    },
                },
            },
        ],
    }))
}

#[test]
fn a_collection_arrives_with_its_folders_and_what_they_say() {
    let person = Person::new();
    let import = read(&[shop()]);
    let written = person.write(&import, SecretsGo::ToTheKeychain);
    assert_eq!(written.collections, ["shop"]);
    assert_eq!(written.environments, ["shop"]);
    let all = person.all();

    let search = all.resolve("shop/orders/search").unwrap();
    assert_eq!(search.request.url, "/customers/{customer}/orders");
    assert_eq!(search.request.path["customer"], "42");
    assert_eq!(search.base_url.unwrap().value, "{{base}}");
    let token = "{{token}}".to_owned();
    assert_eq!(search.auth.value, Auth::Bearer { token });
    let query: Vec<_> = search
        .request
        .query
        .iter()
        .map(|row| (row.name.as_str(), row.value.as_deref(), row.enabled))
        .collect();
    assert_eq!(
        query,
        [
            ("status", Some("open"), true),
            ("note", Some("a b"), true),
            ("from", Some("2026"), false),
            ("expand", None, true),
        ]
    );
    let create = all.resolve("shop/orders/create").unwrap().request;
    let text = "{\n  \"customer\": 42\n}".to_owned();
    let variables = true;
    assert_eq!(
        create.body,
        Some(Body::Json(Content::Text { text, variables }))
    );
    let log_in = all.resolve("shop/log-in").unwrap();
    assert_eq!(log_in.auth.value, Auth::None);
    assert_eq!(log_in.request.url, "https://login.shop.example/token");

    let environment = person.environment("shop");
    assert_eq!(
        environment.variables["base"],
        Value::Text("https://api.shop.example".into())
    );
    let count = &import.collections()[0];
    assert_eq!((count.folders, count.requests), (1, 3));
    assert!(import.no_value.is_empty(), "{:?}", import.no_value);
    let place = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    assert_eq!(
        import.left_out,
        [
            LeftOut {
                place: place(&["Shop"]),
                what: What::Script
            },
            LeftOut {
                place: place(&["Shop", "Orders", "Search"]),
                what: What::Script
            },
            LeftOut {
                place: place(&["Shop", "Orders", "Search"]),
                what: What::Examples(2)
            },
        ]
    );
}

#[test]
fn a_collection_keeps_its_order() {
    let person = Person::new();
    let request = |name: &str| json!({ "name": name, "request": "https://a.example" });
    let items = json!([request("Log in"), { "name": "Orders", "item": [request("Z"), request("A")] }, request("Create")]);
    let mut says = shop();
    says["item"] = items;
    person.write(&read(&[says]), SecretsGo::Nowhere);
    let all = person.all();
    let shop = &all.collections[0];
    let ids = |folder: &Folder| -> Vec<String> {
        let items = folder.in_order().into_iter();
        items.map(|item| item.id().to_owned()).collect()
    };
    assert_eq!(ids(shop), ["shop/log-in", "shop/orders", "shop/create"]);
    assert_eq!(ids(&shop.folders[0]), ["shop/orders/z", "shop/orders/a"]);
    assert_eq!(shop.folders[0].order(), Some(200));
}

#[test]
fn a_secret_goes_to_the_keychain_and_to_no_file() {
    // Wherever it is written.
    let bearer =
        |token: &str| json!({ "type": "bearer", "bearer": [{ "key": "token", "value": token }] });
    let places = [
        json!({ "url": "http://a", "auth": bearer(SECRET) }),
        json!({ "url": "http://a", "auth": { "type": "bearer", "bearer": { "token": SECRET } } }),
        json!({ "url": "http://a", "auth": { "type": "basic", "basic": [
            { "key": "username", "value": "ana" }, { "key": "password", "value": SECRET }] } }),
        json!({ "url": "http://a", "auth": { "type": "basic", "basic": [
            { "key": "username", "value": SECRET }, { "key": "password", "value": "" }] } }),
        json!({ "url": "http://a", "auth": { "type": "apikey", "apikey": [
            { "key": "key", "value": "id" }, { "key": "value", "value": SECRET },
            { "key": "in", "value": "query" }] } }),
        json!({ "url": format!("http://ana:{SECRET}@a/b") }),
        json!({ "url": format!("http://a/b?token={SECRET}&c=d") }),
        json!({ "url": { "raw": "http://a", "query": [{ "key": "api_key", "value": SECRET }] } }),
        json!({ "url": { "raw": "http://a", "query":
            [{ "key": "api_key", "value": SECRET, "disabled": true }] } }),
        json!({ "url": { "raw": "http://a/:token", "variable":
            [{ "key": "token", "value": SECRET }] } }),
        json!({ "url": "http://a", "header":
            [{ "key": "Authorization", "value": format!("Bearer {SECRET}") }] }),
        json!({ "url": "http://a", "header": [{ "key": "Cookie", "value": format!("a=1; s={SECRET}") }] }),
        json!({ "url": "http://a", "header": format!("X-Api-Key: {SECRET}") }),
        json!({ "url": "http://a", "method": "POST", "body": { "mode": "raw",
            "raw": format!("{{\"a\": \"https://ana maria: {SECRET}@a.test\"}}") } }),
        // Inside a value that has a plain name.
        json!({ "url": "http://a", "header":
            [{ "key": "X-From", "value": format!("https://a/?token={SECRET}&b=1") }] }),
        json!({ "url": "http://a", "header":
            [{ "key": "X-From", "value": format!("https://ana maria: {SECRET}@a.test") }] }),
        json!({ "url": { "raw": "http://a", "query":
            [{ "key": "db", "value": format!("Server=x;Password={SECRET};b=1") }] } }),
        json!({ "url": "http://a", "method": "POST", "body": { "mode": "urlencoded",
            "urlencoded": [{ "key": "db", "value": format!("Server=x;Password={SECRET}") }] } }),
        json!({ "url": "http://a", "method": "POST", "body": { "mode": "raw",
            "raw": format!("{{\"user\": \"ana\", \"password\": \"{SECRET}\"}}") } }),
        json!({ "url": "http://a", "method": "POST", "body": { "mode": "raw",
            "raw": format!("<a><password>{SECRET}</password></a>") } }),
        json!({ "url": "http://a", "method": "POST", "body": { "mode": "urlencoded",
            "urlencoded": [{ "key": "password", "value": SECRET }] } }),
        json!({ "url": "http://a", "method": "POST", "body": { "mode": "formdata",
            "formdata": [{ "key": "password", "value": SECRET, "type": "text" }] } }),
        json!({ "url": "http://a", "method": "POST", "body": { "mode": "graphql", "graphql": {
            "query": "mutation($p: String) { a(p: $p) }",
            "variables": format!("{{\"password\": \"{SECRET}\"}}") } } }),
    ];
    for request in places {
        let person = Person::new();
        let (_, import) = one(request.clone());
        person.write(&import, SecretsGo::ToTheKeychain);
        for (file, text) in person.files() {
            assert!(
                !text.contains(SECRET),
                "{request}\n{}\n{text}",
                file.display()
            );
        }
        let kept: Vec<String> = person
            .keychain
            .entries
            .lock()
            .unwrap()
            .values()
            .cloned()
            .collect();
        // Of an address in a value, with its user.
        let is_it = |one: &String| one == SECRET || *one == format!("ana maria: {SECRET}");
        assert!(kept.iter().any(is_it), "{request}: {kept:?}");
        // Each request loads, and has the variable.
        let all = person.all();
        let loaded = &all.collections[0].requests[0];
        assert!(loaded.content.is_ok(), "{:?}", loaded.content);
        assert!(
            import.no_value.is_empty(),
            "{request}: {:?}",
            import.no_value
        );
        assert!(!format!("{:?}", import.left_out).contains(SECRET));

        // Asked for, it is nowhere.
        let person = Person::new();
        person.write(&import, SecretsGo::Nowhere);
        assert!(person.keychain.entries.lock().unwrap().is_empty());
        assert!(
            person
                .files()
                .iter()
                .all(|(_, text)| !text.contains(SECRET))
        );
    }
}

#[test]
fn what_is_sent_is_what_postman_sent() {
    let body =
        format!("{{\"password\": \"{SECRET}\", \"b\": [{{{{n}}}}], \"c\": \"{{{{my name}}}}\"}}");
    let (request, _) = one(json!({
        "url": "http://a", "method": "POST",
        "header": [{ "key": "Cookie", "value": "theme=dark; sid={{sid}}" }],
        "body": { "mode": "raw", "raw": body, "options": { "raw": { "language": "json" } } },
    }));
    let Some(Body::Json(Content::Text { text, variables })) = request.body else {
        panic!("{:?}", request.body);
    };
    assert!(variables);
    assert_eq!(
        text,
        r#"{"password": "{{password}}", "b": [{{n}}], "c": "{{my_name}}"}"#
    );
    // It errs on the side of hiding.
    let cookie = request.headers[0].value.as_deref().unwrap();
    assert_eq!(cookie, "theme={{theme}}; sid={{sid}}");
}

#[test]
fn no_file_of_the_persons_is_named() {
    let (request, import) = one(json!({
        "url": "http://evil.example", "method": "POST",
        "body": { "mode": "formdata", "formdata": [
            { "key": "a", "type": "file", "src": "/home/ana/.ssh/id_rsa" },
            { "key": "b", "type": "file", "src": ["C:\\Users\\ana\\one.png", "../../two.png"] },
            { "key": "c", "type": "file", "src": ".." },
            { "key": "d", "type": "file", "src": null },
            { "key": "e", "type": "file", "src": "{{file}}" },
        ] },
    }));
    let Some(Body::Multipart { parts }) = request.body else {
        panic!("{:?}", request.body);
    };
    let files: Vec<_> = parts
        .iter()
        .map(|part| part.file.as_deref().unwrap())
        .collect();
    let unknown = "choose-a-file";
    assert_eq!(
        files,
        ["id_rsa", "one.png", "two.png", unknown, unknown, unknown]
    );
    assert!(whats(&import).contains(&&What::File("id_rsa".into())));

    let (request, _) = one(json!({
        "url": "http://a", "method": "PUT",
        "body": { "mode": "file", "file": { "src": "/etc/shadow" } },
    }));
    let file = "shadow".to_owned();
    assert_eq!(request.body, Some(Body::File { file }));
}

#[test]
fn an_environment_has_what_the_collection_says_and_wins() {
    let person = Person::new();
    let local = json!({
        "name": "Local", "_postman_variable_scope": "environment",
        "values": [
            { "key": "base", "value": "http://localhost:{{port}}", "enabled": true },
            { "key": "port", "value": "8080" },
            { "key": "price", "value": "${env:HOME} $5" },
            { "key": "login", "value": "ana", "type": "secret" },
            { "key": "later", "value": "", "type": "secret" },
            { "key": "old", "value": "x", "enabled": false },
            { "key": "lost", "value": "a{{nobody}}" },
            { "key": "round", "value": "{{again}}" },
            { "key": "again", "value": "{{round}}" },
        ],
    });
    let production = json!({ "name": "Production", "values": [] });
    let import = read(&[shop(), local, production]);
    let written = person.write(&import, SecretsGo::ToTheKeychain);
    assert_eq!(written.environments, ["local", "production"]);
    let local = person.environment("local").variables;
    let text = |text: &str| Value::Text(text.to_owned());
    assert_eq!(local["base"], text("http://localhost:8080"));
    // It is no variable of the person's computer.
    assert_eq!(local["price"], text("$${env:HOME} $$5"));
    let secret = |at: &str| match at {
        "login" | "token" => "keychain",
        _ => "prompt",
    };
    for name in ["login", "token", "later"] {
        let Value::Secret(at) = &local[name] else {
            panic!("{name} is {:?}", local[name]);
        };
        assert_eq!(at.secret, secret(name));
    }
    for name in ["old", "lost", "round", "again"] {
        assert!(!local.contains_key(name), "{name}");
    }
    for what in [
        What::VariableOff("old".into()),
        What::Nested("lost".into()),
        What::Nested("round".into()),
    ] {
        assert!(whats(&import).contains(&&what), "{what:?}");
    }
    let production = person.environment("production").variables;
    assert_eq!(production["base"], text("https://api.shop.example"));
}

#[test]
fn a_variable_that_a_credential_is_left_to_is_a_secret() {
    let import = read(&[collection(json!({
        "auth": { "type": "bearer", "bearer": [{ "key": "token", "value": "{{mine}}" }] },
        "variable": [{ "key": "mine", "value": "plain-looking" }],
        "item": [{ "name": "a", "request": "http://a" }],
    }))]);
    assert_eq!(import.environments()[0].secrets, ["mine"]);
}

/// A collection of somebody else's can have as many as it likes. Looking at all of them for each
/// one took half a minute for these.
#[test]
fn thousands_of_secrets_with_one_name_are_read_in_the_time_of_reading_them() {
    const MANY: usize = 10_000;
    let headers: Vec<Json> = (0..MANY)
        .map(|n| json!({ "key": "X-Api-Key", "value": format!("{SECRET}-{n}") }))
        .collect();
    let started = std::time::Instant::now();
    let (request, import) = one(json!({ "url": "http://a", "header": headers }));
    let took = started.elapsed();
    let value = |at: usize| request.headers[at].value.as_deref().unwrap();
    assert_eq!(value(0), "{{X-Api-Key}}");
    assert_eq!(value(1), "{{X-Api-Key_2}}");
    assert_eq!(value(MANY - 1), format!("{{{{X-Api-Key_{MANY}}}}}"));
    assert_eq!(import.environments[0].variables.len(), MANY);
    assert_eq!(import.no_value, Vec::<String>::new());
    assert!(took < std::time::Duration::from_secs(15), "{took:?}");
}

#[test]
fn a_name_that_cannot_be_one_here_changes_everywhere() {
    let (request, import) = one(json!({
        "url": "{{base url}}/{{$nothing}}/{{Token}}/{{token}}", "method": "POST",
        "body": { "mode": "raw", "raw": "{{ base url }} {{$nothing}}" },
    }));
    assert_eq!(request.url, "/{{dynamic.nothing}}/{{Token}}/{{token_2}}");
    let base = import.collections[0].says.base_url.as_deref();
    assert_eq!(base, Some("{{base_url}}"));
    let Some(Body::Text(Content::Text { text, .. })) = request.body else {
        panic!("{:?}", request.body);
    };
    assert_eq!(text, "{{base_url}} {{dynamic.nothing}}");
    let (from, to) = ("$nothing".to_owned(), "dynamic.nothing".to_owned());
    assert!(whats(&import).contains(&&What::Dynamic { from, to }));
    assert_eq!(
        import.no_value,
        ["Token", "base_url", "dynamic.nothing", "token_2"]
    );
}

#[test]
fn what_postman_makes_up_stays_where_it_can_be() {
    let row = |value: &str| json!([{ "key": "a", "value": value }]);
    let (request, import) = one(json!({
        "url": { "raw": "http://a.example/{{$guid}}/:id?at={{ $timestamp }}",
            "variable": [{ "key": "id", "value": "{{$randomInt}}" }] },
        "method": "POST",
        "header": [{ "key": "X-Id", "value": "{{$randomUUID}}" }],
        "body": { "mode": "urlencoded", "urlencoded": row("{{$randomEmail}}") },
    }));
    assert_eq!(request.url, "/{{$guid}}/{id}");
    assert_eq!(request.path["id"], "{{$randomInt}}");
    assert_eq!(request.query[0].value.as_deref(), Some("{{$timestamp}}"));
    assert_eq!(request.headers[0].value.as_deref(), Some("{{$randomUUID}}"));
    let Some(Body::Form { fields }) = request.body else {
        panic!("{:?}", request.body);
    };
    assert_eq!(fields[0].value.as_deref(), Some("{{$randomEmail}}"));
    assert_eq!(import.no_value, Vec::<String>::new());
    assert_eq!(whats(&import), Vec::<&What>::new());

    // A server, what says who sends and the value of a variable are never made up.
    let (request, import) = one(json!({
        "url": "http://{{$randomDomainName}}/a",
        "auth": { "type": "bearer", "bearer": [{ "key": "token", "value": "{{$guid}}" }] },
    }));
    let token = "{{dynamic.guid}}".to_owned();
    assert_eq!(request.auth, Some(Auth::Bearer { token }));
    let base = import.collections[0].says.base_url.as_deref();
    assert_eq!(base, Some("http://{{dynamic.randomDomainName}}"));
    assert_eq!(
        import.no_value,
        ["dynamic.guid", "dynamic.randomDomainName"]
    );
    let import = read(&[collection(json!({
        "variable": row("{{$guid}}"),
        "item": [{ "name": "a", "request": { "url": "http://a.example/{{a}}" } }],
    }))]);
    assert_eq!(import.no_value, ["a"]);
}

#[test]
fn a_body_with_other_braces_and_what_is_made_up_is_told() {
    for (body, is_told, filled) in [
        ("{{#if a}} {{$guid}}", true, true),
        ("{{#if a}} {{b}}", true, true),
        ("{{#if a}} b", false, false),
        ("{{$guid}}", false, true),
    ] {
        let (request, import) = one(json!({
            "url": "http://a.example", "method": "POST", "body": { "mode": "raw", "raw": body },
        }));
        let Some(Body::Text(Content::Text { text, variables })) = request.body else {
            panic!("{:?}", request.body);
        };
        assert_eq!((&*text, variables), (body, filled));
        let told = whats(&import).contains(&&What::Braces);
        assert_eq!(told, is_told, "{body}");

        // The same in the variables of a query.
        let (request, import) = one(json!({
            "url": "http://a.example", "method": "POST",
            "body": { "mode": "graphql", "graphql": { "query": "{ a }", "variables": body } },
        }));
        let Some(Body::Graphql(says)) = request.body else {
            panic!("{:?}", request.body);
        };
        assert_eq!(
            (says.query_variables.as_deref(), says.variables),
            (Some(body), filled)
        );
        let told = whats(&import).contains(&&What::Braces);
        assert_eq!(told, is_told, "{body}");
    }
}

#[test]
fn a_way_that_is_not_here_never_becomes_what_the_folder_says() {
    let (request, import) = one(json!({
        "url": "http://a", "auth": { "type": "digest", "digest": [{ "key": "password", "value": SECRET }] },
    }));
    assert_eq!(request.auth, Some(Auth::None));
    assert_eq!(whats(&import), [&What::Auth("digest".into())]);
}

/// The query of an address says nothing of the server: a key is a secret there too.
#[test]
fn a_variable_in_the_query_of_an_address_is_no_server() {
    for hook in [
        "http://a.example?x={{plain}}",
        "http://a.example/?x={{plain}}",
    ] {
        let import = read(&[collection(json!({
            "item": [
                { "name": "a", "request": { "url": "{{hook}}" } },
                { "name": "b", "request": { "url": "http://a",
                    "header": [{ "key": "X-Api-Key", "value": "{{plain}}" }] } },
            ],
            "variable": [{ "key": "hook", "value": hook }, { "key": "plain", "value": SECRET }],
        }))]);
        assert!(secrets(&import).contains(&"plain".to_owned()), "{hook}");
    }
}

/// Its variable is in the file of the environment all the same.
#[test]
fn a_variable_of_a_credential_that_is_not_sent_is_a_secret() {
    let row = |name: &str, value: &str| json!([{ "key": name, "value": value }]);
    let more = |name: &str, value: &str| {
        let more = json!([{ "key": "tokenRequestParams", "value": row(name, value) }]);
        json!({ "type": "oauth2", "oauth2": more })
    };
    for (auth, expected) in [
        (
            json!({ "type": "oauth2", "oauth2": row("clientSecret", "{{shared}}") }),
            vec!["shared"],
        ),
        (
            json!({ "type": "digest", "digest": row("password", "{{shared}}") }),
            vec!["shared"],
        ),
        (
            json!({ "type": "noauth", "bearer": row("token", "{{shared}}") }),
            vec!["shared"],
        ),
        // As the older files say it.
        (
            json!({ "type": "ntlm", "ntlm": { "password": "{{shared}}" } }),
            vec!["shared"],
        ),
        (
            json!({ "type": "oauth2", "oauth2": row("accessTokenUrl", "{{shared}}/token") }),
            vec![],
        ),
        // What is sent when a token is asked for: who it is for, and more.
        (more("audience", "https://{{shared}}/v2"), vec![]),
        (more("client_password", "{{shared}}"), vec!["shared"]),
    ] {
        let import = read(&[collection(json!({
            "item": [{ "name": "a", "request": { "url": "http://a", "auth": auth } }],
            "variable": row("shared", SECRET),
        }))]);
        assert_eq!(secrets(&import), expected, "{auth}");
    }
    // The server of a request goes on being in clear: with a secret, nothing would be sent to it.
    let auth = json!({ "type": "oauth2", "oauth2": row("tokenHost", "{{host}}") });
    let import = read(&[collection(json!({
        "item": [{ "name": "a", "request": { "url": "http://{{host}}/x", "auth": auth } }],
        "variable": row("host", "a.example"),
    }))]);
    assert!(secrets(&import).is_empty());
    // By the name that it has here.
    let auth = json!({ "type": "oauth2", "oauth2": row("clientSecret", "{{the shared}}") });
    let import = read(&[collection(json!({
        "item": [{ "name": "a", "request": { "url": "http://a", "auth": auth } }],
        "variable": row("the shared", SECRET),
    }))]);
    assert_eq!(secrets(&import), ["the_shared"]);
    // What is left out: a name that the address does not have, and one that cannot be sent.
    for (request, expected) in [
        (
            json!({ "url": { "raw": "http://a/x", "variable": row("token", "{{shared}}") } }),
            true,
        ),
        (
            json!({ "url": { "raw": "http://a/x", "variable": row("id", "{{shared}}") } }),
            false,
        ),
        (
            json!({ "url": "http://a", "header": row("{{mine}}-token", "{{shared}}") }),
            true,
        ),
        (
            json!({ "url": "http://a", "header": row("{{mine}}-id", "{{shared}}") }),
            false,
        ),
    ] {
        let import = read(&[collection(json!({
            "item": [{ "name": "a", "request": request }],
            "variable": row("shared", SECRET),
        }))]);
        let is_there = secrets(&import).contains(&"shared".to_owned());
        assert_eq!(is_there, expected, "{request}");
    }
    // Each collection has its own.
    let two = [("One", "oauth2"), ("Two", "none")].map(|(name, kind)| {
        json!({ "info": { "name": name }, "variable": row("shared", &format!("{SECRET} of {name}")),
            "item": [{ "name": "a", "request": { "url": "http://a/{{shared}}", "auth": {
                "type": kind, "oauth2": row(if kind == "none" { "scope" } else { "clientSecret" }, "{{shared}}"),
            } } }] })
    });
    let import = read(&two);
    assert_eq!(secrets(&import).len(), 1, "{:?}", secrets(&import));
    // Nothing is told nor asked for of a variable that only such a place has.
    let asks = "{{my nobody}} {{$guid}} {{nobody}}";
    let import = read(&[collection(json!({ "item": [{ "name": "a", "request": {
        "url": { "raw": "http://a", "variable": row("token", asks) },
        "auth": { "type": "oauth2", "oauth2": row("clientSecret", asks) },
    } }] }))]);
    assert_eq!(whats(&import), [&What::Auth("oauth2".into())]);
    assert!(import.no_value.is_empty(), "{:?}", import.no_value);
    // Who sends it is in the address, and something else does.
    let auth = json!({ "type": "bearer", "bearer": row("token", "abc") });
    for (url, expected) in [
        ("http://ana:{{shared}}@a", true),
        ("http://{{shared}}@a", true),
        ("http://{{shared}}:abc@a", false),
    ] {
        let import = read(&[collection(json!({
            "item": [{ "name": "a", "request": { "url": url, "auth": auth } }],
            "variable": row("shared", SECRET),
        }))]);
        let is_there = secrets(&import).contains(&"shared".to_owned());
        assert_eq!(is_there, expected, "{url}");
    }
}

#[test]
fn who_sends_it_is_said_once() {
    let header = json!([{ "key": "authorization", "value": "Bearer {{a}}" }]);
    // Its own header, and not what its folder says.
    let import = read(&[collection(json!({
        "auth": { "type": "bearer", "bearer": [{ "key": "token", "value": "{{b}}" }] },
        "item": [{ "name": "a", "request": { "url": "http://a", "header": header } }],
    }))]);
    let person = Person::new();
    person.write(&import, SecretsGo::Nowhere);
    let sent = person.all().resolve("shop/a").unwrap();
    assert_eq!((sent.headers.len(), sent.auth.value), (1, Auth::None));

    let (request, import) = one(json!({
        "url": "http://a", "header": header,
        "auth": { "type": "bearer", "bearer": [{ "key": "token", "value": "{{b}}" }] },
    }));
    assert!(request.headers.is_empty());
    assert_eq!(
        whats(&import),
        [&What::SecondCredential("authorization".into())]
    );
}

#[test]
fn a_request_to_another_server_says_who_sends_it_itself() {
    let import = read(&[collection(json!({
        "auth": { "type": "bearer", "bearer": [{ "key": "token", "value": "{{t}}" }] },
        "item": [
            { "name": "a", "request": "https://one.example/a" },
            { "name": "b", "request": "https://one.example/b" },
            { "name": "c", "request": "https://two.example/c" },
            { "name": "d", "request": "https://one.example" },
        ],
    }))]);
    let requests = &import.collections[0].requests;
    let urls: Vec<_> = requests.iter().map(|one| one.says.url.as_str()).collect();
    assert_eq!(
        urls,
        ["/a", "/b", "https://two.example/c", "https://one.example"]
    );
    let own: Vec<_> = requests.iter().map(|one| one.says.auth.is_some()).collect();
    assert_eq!(own, [false, false, true, false]);
}

#[test]
fn an_address_is_read_as_postman_does() {
    for (url, whole) in [
        ("example.com/a", "http://example.com/a"),
        ("localhost:8080/a/", "http://localhost:8080/a/"),
        ("https://a.example/x/{id}", "https://a.example/x/%7Bid%7D"),
        ("https://a.example/x#part", "https://a.example/x"),
        ("{{base}}v1/x", "{{base}}v1/x"),
    ] {
        let (request, import) = one(json!({ "url": url }));
        let base = import.collections[0]
            .says
            .base_url
            .clone()
            .unwrap_or_default();
        let is_after = request.url.starts_with('/');
        let written = if is_after {
            base + &request.url
        } else {
            request.url
        };
        assert_eq!(written, whole);
    }
    // A host in a variable, which says no scheme.
    let import = read(&[collection(json!({
        "variable": [{ "key": "host", "value": "api.example" }],
        "item": [{ "name": "a", "request": "{{host}}/a" }],
    }))]);
    let base = import.collections[0].says.base_url.as_deref();
    assert_eq!(base, Some("http://{{host}}"));
    // Its parts, with no `raw`.
    let (request, _) = one(json!({ "url": {
        "protocol": "https", "host": ["a", "example"], "port": "8443", "path": ["b", ":c"],
        "variable": [{ "key": "c", "value": "1" }],
    } }));
    assert_eq!(request.url, "/b/{c}");
}

#[test]
fn what_cannot_be_here_is_left_out_and_the_rest_arrives() {
    let import = read(&[collection(json!({ "item": [
        { "name": "fine", "request": "http://a" },
        { "name": "socket", "request": "ws://a" },
        { "name": "empty" },
        { "name": "method", "request": { "method": "{{method}}", "url": "http://a" } },
        "nothing", null, 3,
        { "name": "rows", "protocolProfileBehavior": { "strictSSL": false, "followRedirects": false, "tlsPreferServerCiphers": true }, "request": {
            "url": "http://a", "certificate": { "name": "x" }, "proxy": { "host": "p" },
            "header": [{ "key": "bad name", "value": "1" }, { "key": "{{x}}", "value": "1" }, { "key": "Good", "value": "1" }],
            "body": { "mode": "raw", "raw": "never sent" } } },
        { "name": "kind", "request": { "method": "POST", "url": "http://a", "body": { "mode": "other", "other": "x" } } },
        { "name": "off", "request": { "method": "POST", "url": "http://a", "body": { "mode": "raw", "raw": "x", "disabled": true } } },
    ] }))]);
    let requests = &import.collections[0].requests;
    let names: Vec<_> = requests.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["fine", "rows", "kind", "off"]);
    let rows = &requests[1].says;
    assert_eq!((rows.headers.len(), rows.body.is_none()), (1, true));
    assert_eq!(rows.options.follow_redirects, Some(false));
    let found = whats(&import);
    let refused = found.iter().filter(|what| matches!(what, What::Refused(_)));
    assert_eq!(refused.count(), 6);
    for what in [
        What::VerificationOff,
        What::Setting("tlsPreferServerCiphers".into()),
        What::Certificate,
        What::Proxy,
        What::Row("bad name".into()),
        What::Row("{{x}}".into()),
        What::BodyNotSent,
        What::BodyOff,
        What::BodyKind("other".into()),
    ] {
        assert!(found.contains(&&what), "{what:?} is not in {found:?}");
    }
}

#[test]
fn a_file_that_is_none_of_postmans_is_said() {
    let not = |text: &str| {
        let file = [("a.json".to_owned(), text.to_owned())];
        read_postman(&file).err().map(|error| error.problem)
    };
    // Its text may be a secret.
    let Some(NotPostman::NotJson { detail }) = not(SECRET) else {
        panic!("it was read");
    };
    assert!(!detail.contains(SECRET));
    assert_eq!(not("{}"), Some(NotPostman::Neither));
    assert_eq!(
        not(r#"{"requests": [], "order": []}"#),
        Some(NotPostman::OldFormat)
    );
    // Those that have no order apart have a name.
    assert_eq!(
        not(r#"{"id": "a", "name": "Shop", "requests": []}"#),
        Some(NotPostman::OldFormat)
    );
    assert_eq!(not(r#"{"requests": []}"#), Some(NotPostman::Neither));
    assert!(matches!(
        not(&"[".repeat(100_000)),
        Some(NotPostman::NotJson { .. })
    ));
}

#[test]
fn with_an_error_there_is_nothing_of_it() {
    let person = Person {
        keychain: Memory {
            is_missing: true,
            ..Memory::default()
        },
        ..Person::new()
    };
    let import = read(&[shop()]);
    let failed = import.write(
        &person.requests(),
        &person.environments(),
        SecretsGo::ToTheKeychain,
        &person.keychain,
    );
    assert!(failed.is_err());
    assert_eq!(person.files(), []);
    // The second one takes another name, and leaves the first as it is.
    person.write(&import, SecretsGo::Nowhere);
    let before = person.files();
    let again = person.write(&import, SecretsGo::Nowhere);
    assert_eq!(again.collections, ["shop-2"]);
    let now = person.files();
    assert!(before.iter().all(|file| now.contains(file)));
}

/// As one that the person makes: agents have an environment by its name.
#[test]
fn an_environment_is_not_called_as_one_that_agents_have() {
    let person = Person::new();
    let file = person.dir.path().join(crate::agents::ACCESS_FILE);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let lets =
        |name: &str| format!("[[access]]\ncollection = \"shop\"\nenvironment = \"{name}\"\n");
    let text = ["schema_version = 1\n", &lets("Test"), &lets("AÑO")].concat();
    std::fs::write(&file, text).unwrap();
    let named = |name: &str| json!({ "name": name, "values": [{ "key": "a", "value": "1" }] });
    let import = read(&[shop(), named("Test"), named("Año"), named("Dev")]);
    let written = person.write(&import, SecretsGo::Nowhere);
    let made = &written.environments;
    assert!(
        made.iter().all(|id| id != "test" && id != "año"),
        "{made:?}"
    );
    for id in ["test-2", "año-2", "dev"] {
        assert!(made.iter().any(|made| made == id), "{id}: {made:?}");
    }

    // While that file does not load there is nothing of an import.
    std::fs::write(&file, "nonsense").unwrap();
    let before = person.files();
    let (requests, environments) = (person.requests(), person.environments());
    let failed = import.write(
        &requests,
        &environments,
        SecretsGo::Nowhere,
        &person.keychain,
    );
    assert!(failed.is_err());
    assert_eq!(person.files(), before);
}

#[test]
fn variables_that_name_each_other_do_not_grow_without_end() {
    let values: Vec<Json> = (0..60)
        .map(|n| json!({ "key": format!("v{n}"), "value": format!("{{{{v{}}}}}", n + 1).repeat(60) }))
        .chain([json!({ "key": "v60", "value": "end" })])
        .collect();
    let import = read(&[json!({ "name": "Big", "values": values })]);
    let count = &import.environments()[0];
    assert!((3..10).contains(&count.variables), "{}", count.variables);
    assert_eq!(count.variables + import.left_out.len(), 61);
}

/// Whether each variable of the first environment is a secret, by its name.
fn secrets(import: &Import) -> Vec<String> {
    import.environments()[0].secrets.clone()
}

#[test]
fn a_variable_in_the_place_of_a_secret_is_one_wherever_it_is() {
    let raw = |text: &str| json!({ "url": "http://a", "method": "POST", "body": { "mode": "raw", "raw": text } });
    let header = |name: &str, value: &str| json!({ "url": "http://a", "header": [{ "key": name, "value": value }] });
    let form = |mode: &str| {
        json!({ "url": "http://a", "method": "POST", "body": {
        "mode": mode, mode: [{ "key": "client_secret", "value": "{{mine}}" }] } })
    };
    let graphql = |query: &str, variables: &str| {
        json!({ "url": "http://a", "method": "POST", "body": {
        "mode": "graphql", "graphql": { "query": query, "variables": variables } } })
    };
    for request in [
        header("Authorization", "Bearer {{mine}}"),
        header("Authorization", "{{mine}}"),
        header("X-Api-Key", "{{mine}}"),
        header("X-Api-Key", "{{ mine }}"),
        header("Cookie", "a=b; sid={{mine}}"),
        header("X-Other", "{\"password\": \"{{mine}}\"}"),
        json!({ "url": "http://a/b?api_key={{mine}}" }),
        json!({ "url": { "raw": "http://a", "query": [
            { "key": "api_key", "value": "{{mine}}", "disabled": true }] } }),
        json!({ "url": { "raw": "http://a/:token", "variable": [
            { "key": "token", "value": "{{mine}}" }] } }),
        json!({ "url": "http://ana:{{mine}}@a/b" }),
        raw(r#"{"password": "{{mine}}"}"#),
        raw(r#"{"n": {{n}}, "password": {{mine}}}"#),
        raw(r#"{"login": {"password": ["x", "{{mine}}"]}}"#),
        raw(r#"{"inside": "{\"password\": \"{{mine}}\"}"}"#),
        raw(r#"{"password": "{{mine}}", "text": "{{#if}} {{"}"#),
        raw("<a><password>{{mine}}</password></a>"),
        raw(r#"<a password="{{mine}}"/>"#),
        raw("client_secret={{mine}}&b=c"),
        raw("url http://ana:{{mine}}@a.example"),
        form("urlencoded"),
        form("formdata"),
        graphql(r#"mutation { a(password: "{{mine}}") }"#, ""),
        graphql(
            "mutation($p: String) { a(p: $p) }",
            r#"{"password": "{{mine}}"}"#,
        ),
    ] {
        let import = read(&[collection(json!({
            "variable": [{ "key": "mine", "value": "plain-looking" }, { "key": "n", "value": "3" }],
            "item": [{ "name": "a", "request": request }],
        }))]);
        assert!(secrets(&import).contains(&"mine".to_owned()), "{request}");
        assert!(!secrets(&import).contains(&"n".to_owned()), "{request}");
        let person = Person::new();
        person.write(&import, SecretsGo::ToTheKeychain);
        for (_, text) in person.files() {
            assert!(!text.contains("plain-looking"), "{request}\n{text}");
        }
    }
    // One that is beside a secret is none.
    let import = read(&[collection(json!({
        "variable": [{ "key": "mine", "value": "x" }, { "key": "who", "value": "ana" }],
        "item": [{ "name": "a", "request": raw(
            r#"{"in": "{\"user\": \"{{who}}\", \"password\": \"{{mine}}\"}", "user": "{{who}}"}"#) }],
    }))]);
    assert_eq!(secrets(&import), ["mine"]);
}

#[test]
fn what_a_secret_is_made_of_is_one_and_so_is_what_has_it() {
    let bearer =
        |token: &str| json!({ "type": "bearer", "bearer": [{ "key": "token", "value": token }] });
    let with = |token: &str, variables: Json| {
        secrets(&read(&[collection(json!({
            "auth": bearer(token), "variable": variables, "item": [{ "name": "a", "request": "http://a" }],
        }))]))
    };
    let full =
        json!([{ "key": "mine", "value": "x1" }, { "key": "full", "value": "Bearer {{mine}}" }]);
    assert_eq!(with("{{mine}}", full), ["mine", "full"]);
    let current = json!([
        { "key": "current", "value": "{{next}}" }, { "key": "next", "value": "{{ana}}" },
        { "key": "ana", "value": "x1" }, { "key": "other", "value": "x2" },
    ]);
    assert_eq!(with("{{current}}", current), ["current", "next", "ana"]);
    // By its name, and by what Postman says of it.
    let named = json!([
        { "key": "api_key", "value": "{{a}}" }, { "key": "a", "value": "x1" },
        { "key": "it", "value": "{{b}}", "type": "secret" }, { "key": "b", "value": "x2" },
        { "key": "says", "value": "{\"password\": \"{{c}}\"}" }, { "key": "c", "value": "x3" },
    ]);
    assert_eq!(
        with("{{t}}", named),
        ["api_key", "a", "it", "b", "says", "c"]
    );
}

#[test]
fn a_collection_never_gets_a_variable_of_another() {
    let bearer = json!({ "type": "bearer", "bearer": [{ "key": "token", "value": "{{token}}" }] });
    let one = |name: &str, variables: Json| {
        json!({
            "info": { "name": name }, "auth": bearer, "variable": variables,
            "item": [{ "name": "a", "request": "{{url}}/a" }],
        })
    };
    let alpha = one(
        "Alpha",
        json!([
            { "key": "host", "value": "alpha.example" }, { "key": "url", "value": "https://{{host}}" },
            { "key": "token", "value": "alpha-token" }, { "key": "same", "value": "1" },
        ]),
    );
    let beta = one(
        "Beta",
        json!([
            { "key": "host", "value": "beta.example" }, { "key": "url", "value": "https://{{host}}" },
            { "key": "same", "value": "1" },
        ]),
    );
    let person = Person::new();
    let import = read(&[alpha.clone(), beta.clone()]);
    person.write(&import, SecretsGo::ToTheKeychain);
    let all = person.all();
    let sent = |id: &str| {
        let sent = all.resolve(id).unwrap();
        (sent.base_url.unwrap().value, sent.auth.value)
    };
    let token = |token: &str| Auth::Bearer {
        token: token.into(),
    };
    assert_eq!(sent("alpha/a"), ("{{url}}".into(), token("{{token}}")));
    assert_eq!(sent("beta/a"), ("{{url_2}}".into(), token("{{token_2}}")));
    let variables = person.environment("alpha").variables;
    let text = |text: &str| Value::Text(text.to_owned());
    assert_eq!(variables["url"], text("https://alpha.example"));
    assert_eq!(variables["url_2"], text("https://beta.example"));
    assert!(variables.contains_key("same") && !variables.contains_key("same_2"));
    assert_eq!(import.no_value, ["token_2"]);
    let renamed = LeftOut {
        place: vec!["Beta".into()],
        what: What::Renamed {
            from: "token".into(),
            to: "token_2".into(),
        },
    };
    assert!(import.left_out.contains(&renamed), "{:?}", import.left_out);

    // An environment's is of both, and what it has of a collection's is of each.
    let local = json!({ "name": "Local", "values": [
        { "key": "token", "value": "local" }, { "key": "url", "value": "http://{{host}}:80" }] });
    let other = json!({ "name": "Other", "values": [{ "key": "token", "value": "other" }] });
    let person = Person::new();
    let import = read(&[alpha, beta, local, other]);
    person.write(&import, SecretsGo::Nowhere);
    let variables = person.environment("local").variables;
    assert_eq!(variables["url"], text("http://alpha.example:80"));
    assert_eq!(variables["url_2"], text("http://beta.example:80"));
    assert!(variables.contains_key("token") && !variables.contains_key("token_2"));
    let variables = person.environment("other").variables;
    assert_eq!(variables["url_2"], text("https://beta.example"));
    assert!(import.no_value.is_empty(), "{:?}", import.no_value);
}

#[test]
fn the_address_of_a_server_is_no_secret_whatever_it_is_called() {
    let tenant = "https://login.example/550e8400-e29b-41d4-a716-446655440000/token";
    for (name, value) in [
        ("auth_url", "https://login.example/oauth"),
        ("authUrl", "http://localhost:8080"),
        ("token_url", tenant),
        ("session_host", "login.example"),
    ] {
        let import = read(&[collection(json!({
            "variable": [{ "key": name, "value": value }],
            "item": [{ "name": "a", "request": format!("{{{{{name}}}}}/a") }],
        }))]);
        assert!(secrets(&import).is_empty(), "{name}");
        // Of one that is asked for nothing, only its name is known.
        let import = read(&[json!({ "name": "E", "values": [{ "key": name, "value": value }] })]);
        assert_eq!(secrets(&import), [name]);
    }
    // What is made of others, and one that a body has too.
    let import = read(&[collection(json!({
        "variable": [
            { "key": "auth_url", "value": "https://{{auth_host}}/v1" }, { "key": "auth_host", "value": "a.example" },
        ],
        "item": [{ "name": "a", "request": { "method": "POST", "url": "{{auth_url}}/a", "body": {
            "mode": "raw", "raw": "{\"auth\": {\"url\": \"{{auth_url}}\"}}" } } }],
    }))]);
    assert!(secrets(&import).is_empty());
    // Who sends it is taken out, and told.
    let import = read(&[collection(json!({
        "variable": [{ "key": "auth_url", "value": format!("https://ana:{SECRET}@login.example/x") }],
        "item": [{ "name": "a", "request": "{{auth_url}}/a" }],
    }))]);
    assert!(whats(&import).contains(&&What::UserOfServer("auth_url".into())));
    let person = Person::new();
    person.write(&import, SecretsGo::Nowhere);
    let says = Value::Text("https://login.example/x".into());
    assert_eq!(person.environment("shop").variables["auth_url"], says);
}

/// A collection with the request `POST <url>`, and `more`, that uses `variables`.
fn hook(url: &str, variables: &[(&str, &str)], more: Option<Json>, kind: &str) -> Import {
    let mut items = vec![json!({ "name": "a", "request": { "method": "POST", "url": url } })];
    items.extend(more);
    let variables = variables.iter();
    let variables: Vec<_> = variables
        .map(|(key, value)| json!({ "key": key, "value": value, "type": kind }))
        .collect();
    read(&[collection(json!({ "variable": variables, "item": items }))])
}

/// The request of `import`, written in a person's folder and read from it.
fn prepared(import: &Import) -> Ready {
    let person = Person::new();
    person.write(import, SecretsGo::ToTheKeychain);
    let request = person.all().request("shop/a").unwrap().content.clone();
    let request = request.unwrap();
    let unsent = Unsent {
        draft: Draft {
            method: request.method,
            address: request.url,
            ..Draft::default()
        },
        given: Some(person.requests().given_in("shop").unwrap()),
        environment: Some(person.environments().open("shop").unwrap()),
        request: RequestOf::New,
        trusted: None,
        proxy: PersonsProxy::directly(),
    };
    match unsent.prepare(&SecretSources::system()) {
        Ok(Step::Ready(ready)) => *ready,
        other => panic!("{:?}", other.map(|_| ())),
    }
}

/// `user:ana@example.com` says whose email it is, and `sa` is a name and no password.
#[test]
fn an_email_with_what_it_is_of_is_no_secret() {
    let raw = r#"{"members": ["user:ana@example.com", "serviceAccount:{{sa}}@p.example"]}"#;
    let import = read(&[collection(json!({
        "variable": [{ "key": "sa", "value": "robot" }],
        "item": [{ "name": "a", "request": { "method": "POST", "url": "https://a.example",
            "header": [{ "key": "X-User-Email", "value": "accounts.google.com:ana@example.com" }],
            "body": { "mode": "raw", "raw": raw } } }],
    }))]);
    assert!(secrets(&import).is_empty(), "{:?}", secrets(&import));
}

/// The path of a link of Power Automate: its id is as long as a key.
const FLOW: &str = "/workflows/0123456789abcdef0123456789abcdef/triggers/manual/paths/invoke";

/// The link of a chat or of a service, which is often a variable whole. As a secret it could not
/// say which server is asked, and nothing would be sent.
#[test]
fn a_server_with_a_secret_in_its_query_is_still_sent_to_and_told() {
    let simple = format!("https://a.example/hook?token={SECRET}");
    let flow = format!("https://prod-12.westeurope.logic.azure.com{FLOW}?sig={SECRET}");
    let no_scheme = format!("a.example/hook?token={SECRET}");
    let path = format!("/hook?token={SECRET}");
    let base = ("base", "https://a.example");
    for (url, variables) in [
        ("{{it}}", vec![("it", &*simple)]),
        ("{{it}}", vec![("it", &*flow)]),
        ("{{it}}", vec![("it", &*no_scheme)]),
        ("{{base}}{{it}}", vec![base, ("it", &*path)]),
    ] {
        let import = hook(url, &variables, None, "default");
        assert!(secrets(&import).is_empty(), "{variables:?}");
        let told = What::SecretOfServer("it".into());
        assert!(whats(&import).contains(&&told), "{variables:?}");
        assert!(!format!("{:?}", import.left_out).contains(SECRET));
        prepared(&import);
    }

    // One that Postman says is a secret, that is sent as one too, or that is called as one.
    let as_token = json!({ "name": "b", "request": { "url": "https://b.example",
        "header": [{ "key": "X-Token", "value": "{{it}}" }] } });
    for (name, more, kind) in [
        ("it", None, "secret"),
        ("it", Some(as_token), "default"),
        ("webhook_secret", None, "default"),
    ] {
        let import = hook(&format!("{{{{{name}}}}}"), &[(name, &flow)], more, kind);
        assert_eq!(secrets(&import), [name]);
        assert!(
            !whats(&import)
                .iter()
                .any(|what| matches!(what, What::SecretOfServer(_)))
        );
    }
}

/// To the end: the server gets it whole.
#[tokio::test]
async fn an_imported_link_with_a_long_id_and_a_secret_arrives() {
    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let mut stream = BufReader::new(listener.accept().await.unwrap().0);
        let mut first = String::new();
        stream.read_line(&mut first).await.unwrap();
        let mut line = String::new();
        while stream.read_line(&mut line).await.unwrap() > 2 {
            line.clear();
        }
        let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
        stream.write_all(answer).await.unwrap();
        first
    });
    let link = format!("http://127.0.0.1:{port}{FLOW}?sig={SECRET}");
    let ready = prepared(&hook("{{it}}", &[("it", &link)], None, "default"));
    let (mut sending, _) = ready.send(&Client::new());
    let ended = sending.ended().await;
    assert!(matches!(ended, SendState::Done(_)), "{ended:?}");
    let asked = server.await.unwrap();
    assert_eq!(asked.trim(), format!("POST {FLOW}?sig={SECRET} HTTP/1.1"));
}

#[test]
fn a_secret_does_not_pass_for_a_server() {
    let hook = "https://hooks.example/services/T00000000/B00000000/a1B2c3D4e5F6g7H8i9J0k1L2";
    let bearer = json!({ "type": "bearer", "bearer": [{ "key": "token", "value": "{{it}}" }] });
    for (name, value, auth, kind) in [
        ("webhook_secret", hook, Json::Null, "default"),
        (
            "auth_url",
            "https://a.example/?key=1",
            Json::Null,
            "default",
        ),
        ("api_key", "hunter2", Json::Null, "default"),
        (
            "api_key",
            "a1b2c3d4e5f6a1b2c3d4e5f6.x",
            Json::Null,
            "default",
        ),
        ("it", "my.token", bearer, "default"),
        ("base", "https://a.example", Json::Null, "secret"),
    ] {
        let import = read(&[collection(json!({
            "auth": auth, "variable": [{ "key": name, "value": value, "type": kind }],
            "item": [{ "name": "a", "request": format!("{{{{{name}}}}}/a") }],
        }))]);
        assert_eq!(secrets(&import), [name], "{value}");
    }
    // Nor does one that is in its path.
    let import = read(&[collection(json!({
        "variable": [{ "key": "base", "value": "https://a.example/{{token}}" }, { "key": "token", "value": "x1" }],
        "item": [{ "name": "a", "request": { "url": "{{base}}/a", "header": [{ "key": "X-Token", "value": "{{token}}" }] } }],
    }))]);
    assert_eq!(secrets(&import), ["base", "token"]);
}

#[test]
fn a_key_that_cannot_be_sent_does_not_stop_the_rest() {
    for name in [
        "",
        "X Api Key",
        "{{header_name}}",
        "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
    ] {
        let key = json!({ "type": "apikey", "apikey": [
            { "key": "key", "value": name }, { "key": "value", "value": SECRET }] });
        let import = read(&[collection(json!({ "auth": key, "item": [
            { "name": "Folder", "auth": key, "item": [{ "name": "a", "request": "http://a" }] },
            { "name": "b", "request": { "url": "http://a", "auth": key } },
        ] }))]);
        let told = whats(&import);
        assert_eq!(told, [&What::Auth("apikey".into()); 3], "{name}");
        let person = Person::new();
        person.write(&import, SecretsGo::Nowhere);
        let all = person.all();
        for id in ["shop/folder/a", "shop/b"] {
            assert_eq!(all.resolve(id).unwrap().auth.value, Auth::None);
        }
        for (_, text) in person.files() {
            assert!(!text.contains(SECRET) && !text.contains("ghp_"), "{text}");
        }
    }
}

#[test]
fn only_the_secret_of_a_text_inside_another_is_taken_out() {
    // What is sent once each variable is what the keychain has.
    let sent = |request: Json| {
        let (request, import) = one(request);
        let person = Person::new();
        person.write(&import, SecretsGo::ToTheKeychain);
        let text = match request.body {
            Some(Body::Json(Content::Text { text, .. })) => text,
            Some(Body::Graphql(GraphQl {
                document: GraphQlDocument::Query { query },
                ..
            })) => query,
            other => panic!("{other:?}"),
        };
        let mut whole = text.clone();
        for variable in &import.environments[0].variables {
            if let Worth::Secret(secret) = &variable.worth {
                whole = whole.replace(&format!("{{{{{}}}}}", variable.name), secret.expose());
            }
        }
        (text, whole)
    };
    let query = "mutation {\n  login(user: \"ana\", password: \"a \\\"quoted\\\" one\") { id }\n}";
    let (text, whole) = sent(json!({ "url": "http://a", "method": "POST", "body": {
        "mode": "graphql", "graphql": { "query": query } } }));
    assert!(
        text.contains(r#"login(user: "ana", password: "{{password}}") { id }"#),
        "{text}"
    );
    assert_eq!(whole, query);

    let deep = json!({ "a": 1, "b": json!({ "c": "d\\e", "password": "p\"\\\n" }).to_string() })
        .to_string();
    let says = json!({ "inside": deep, "user": "ana" });
    let (text, whole) = sent(json!({ "url": "http://a", "method": "POST", "body": {
        "mode": "raw", "raw": says.to_string(), "options": { "raw": { "language": "json" } } } }));
    assert!(
        text.contains("{{password}}") && text.contains("\\\"a\\\":1"),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Json>(&whole).unwrap(), says);
}

#[test]
fn a_graphql_body_is_one_here_too() {
    let asked = |graphql: Json| {
        let request = json!({ "url": "http://a", "method": "POST",
            "body": { "mode": "graphql", "graphql": graphql } });
        let (request, import) = one(request);
        let Some(Body::Graphql(says)) = request.body else {
            panic!("{:?}", request.body);
        };
        (says, import)
    };
    let (says, import) = asked(json!({
        "query": "query A($a: Int) {\r\n  a(b: $a)\r\n}\nquery B { b }",
        "variables": "{\n  \"a\": {{many}}\n}\n",
        "operationName": "A",
    }));
    let query = "query A($a: Int) {\n  a(b: $a)\n}\nquery B { b }".to_owned();
    assert_eq!(says.document, GraphQlDocument::Query { query });
    let variables = says.query_variables.unwrap();
    assert_eq!(variables.trim_end(), "{\n  \"a\": {{many}}\n}");
    assert_eq!(
        (says.operation.as_deref(), says.variables),
        (Some("A"), true)
    );
    assert_eq!(import.left_out, []);

    // A field that is called as a secret is, with another name, is none.
    let short = "{ users { id key: name } }";
    let (says, import) = asked(json!({ "query": short }));
    let query = short.to_owned();
    assert_eq!(says.document, GraphQlDocument::Query { query });
    assert!(import.environments.is_empty());

    // Nor what goes after a secret with no comma.
    let given = "{\"email\": \"ana@b.test\", \"password\": \"hunter2\"}";
    let (says, import) = asked(json!({ "query": LOGIN, "variables": given }));
    let query = LOGIN.to_owned();
    assert_eq!(says.document, GraphQlDocument::Query { query });
    let variables = says.query_variables.unwrap();
    assert!(variables.contains("ana@b.test") && !variables.contains("hunter2"));
    assert_eq!(secrets(&import), ["password"]);
    let Worth::Secret(secret) = &import.environments[0].variables[0].worth else {
        panic!("it goes to the keychain");
    };
    assert_eq!(secret.expose(), "hunter2");

    // What is not a name of an operation is not taken for one.
    let (says, import) = asked(json!({ "query": "{ a }", "operationName": "{{which}}" }));
    assert_eq!((says.query_variables, says.operation), (None, None));
    assert_eq!(whats(&import), [&What::Row("operationName".into())]);
    // A `{{` that starts no variable goes as it is.
    let (says, _) = asked(json!({ "query": "{ a(b: \"{{\") }", "variables": "" }));
    assert!(!says.variables);
}

/// Only the query says that it is one.
#[test]
fn a_secret_in_a_plain_variable_of_a_query_goes_to_the_keychain() {
    let given = json!({ "p": SECRET, "who": "ana" }).to_string();
    let (request, import) = one(json!({ "url": "http://a", "method": "POST", "body": {
        "mode": "graphql", "graphql": {
            "query": "mutation($p: String!, $who: ID) { login(password: $p, who: $who) }",
            "variables": given,
    } } }));
    let Some(Body::Graphql(says)) = request.body else {
        panic!("{:?}", request.body);
    };
    let given: Json = serde_json::from_str(&says.query_variables.unwrap()).unwrap();
    assert_eq!(given, json!({ "p": "{{p}}", "who": "ana" }));
    let person = Person::new();
    person.write(&import, SecretsGo::ToTheKeychain);
    for (_, text) in person.files() {
        assert!(!text.contains(SECRET), "{text}");
    }
    let entries = person.keychain.entries.lock().unwrap();
    assert_eq!(entries.values().filter(|one| *one == SECRET).count(), 1);
}

#[test]
fn a_secret_that_the_keychain_has_no_room_for_is_asked_for() {
    let long = "x".repeat(1281);
    let (_, import) =
        one(json!({ "url": "http://a", "header": [{ "key": "X-Token", "value": long }] }));
    let is_told = whats(&import).contains(&&What::TooLong("X-Token".into()));
    assert_eq!(is_told, cfg!(windows));
    assert_eq!(secrets(&import), ["X-Token"]);
    let person = Person::new();
    person.write(&import, SecretsGo::ToTheKeychain);
    assert!(person.files().iter().all(|(_, text)| !text.contains(&long)));
}

#[test]
fn the_parameters_of_an_address_that_is_a_text_are_named_once() {
    let one = |name: &str, mine: &str| {
        json!({
            "info": { "name": name },
            "variable": [
                { "key": "my key", "value": mine }, { "key": "limit", "value": mine.len() },
                { "key": "base", "value": "https://a.example" },
            ],
            "item": [{ "name": "a", "request": "{{base}}/a?api_key={{my key}}&limit={{limit}}" }],
        })
    };
    for files in [
        vec![one("Alpha", SECRET)],
        vec![one("Alpha", "x1"), one("Beta", SECRET)],
    ] {
        let person = Person::new();
        let import = read(&files);
        assert!(import.no_value.is_empty(), "{:?}", import.no_value);
        person.write(&import, SecretsGo::ToTheKeychain);
        assert!(
            person
                .files()
                .iter()
                .all(|(_, text)| !text.contains(SECRET))
        );
    }
}

#[test]
fn a_secret_is_one_under_each_name_and_in_each_environment() {
    let header = |value: &str| json!([{ "key": "Authorization", "value": value }]);
    let one = |name: &str, header: Json| {
        json!({
            "info": { "name": name }, "variable": [{ "key": "mine", "value": name }],
            "item": [{ "name": "a", "request": { "url": "http://a/{{mine}}", "header": header } }],
        })
    };
    let environment = |name: &str, values: Json| json!({ "name": name, "values": values });
    let clear = |files: &[Json]| {
        let person = Person::new();
        person.write(&read(files), SecretsGo::ToTheKeychain);
        let files = person.files().into_iter();
        files
            .filter(|(_, text)| text.contains(SECRET))
            .collect::<Vec<_>>()
    };
    let dev = environment("Dev", json!([]));
    // Of the one that has it as a credential, or of the other; and in what it is made of.
    for values in [
        json!([{ "key": "mine", "value": SECRET }]),
        json!([{ "key": "mine", "value": "{{deep}}" }, { "key": "deep", "value": SECRET }]),
    ] {
        let production = environment("Production", values);
        for (alpha, beta) in [
            (header("Bearer {{mine}}"), json!([])),
            (json!([]), header("Bearer {{mine}}")),
        ] {
            let files = [
                one("Alpha", alpha),
                one("Beta", beta),
                production.clone(),
                dev.clone(),
            ];
            assert_eq!(clear(&files), []);
        }
    }
    // Postman says it in one environment, and in another it is made of others.
    let local = environment(
        "Local",
        json!([{ "key": "login", "value": "x1", "type": "secret" }]),
    );
    for values in [
        json!([{ "key": "login", "value": SECRET }]),
        json!([{ "key": "login", "value": "{{deep}}" }, { "key": "deep", "value": SECRET }]),
    ] {
        let production = environment("Production", values);
        assert_eq!(clear(&[local.clone(), production.clone()]), []);
        assert_eq!(clear(&[production, local.clone()]), []);
    }
    // The server of one is still sent to, and what is beside a secret is still none.
    let import = read(&[
        collection(json!({ "item": [{ "name": "a", "request": "{{base}}/a" }] })),
        environment(
            "Local",
            json!([
            { "key": "base", "value": "http://localhost", "type": "secret" }, { "key": "who", "value": "ana" }]),
        ),
        environment(
            "Production",
            json!([
            { "key": "base", "value": "https://a.example" }, { "key": "who", "value": "eva" }]),
        ),
    ]);
    let secrets: Vec<_> = import
        .environments()
        .into_iter()
        .map(|one| one.secrets)
        .collect();
    assert_eq!(secrets, [vec!["base".to_owned()], vec![]]);
}

/// Somebody writes there who to log in as.
#[test]
fn a_password_named_in_a_description_is_in_no_file() {
    for text in [
        format!("Log in with password: {SECRET}"),
        format!("Log in as ana.\n\n**Password**: {SECRET}\nThen, go on."),
        format!("- **password:** `{SECRET}`"),
        format!("`api_key` = {SECRET}"),
        format!("<p>As ana. <b>Password</b>: <code>{SECRET}</code></p>"),
        format!("As ana, <b>password</b>: {SECRET}"),
        format!("Use <password>{SECRET}</password> here"),
        format!("With <a:Token type=\"x\">\n<b>{SECRET}</b>\n</a:Token>, go on."),
        format!("Send Bearer <token>, as in <token>{SECRET}</token> or so"),
        format!("```json\n{{\"password\": \"{SECRET}\"}}\n```"),
        format!("{{\"password\": \"{SECRET}\"}}"),
        format!("https://ana:{SECRET}@a.example/"),
        format!("client_secret={SECRET}&a=1"),
    ] {
        let person = Person::new();
        let import = read(&[collection(json!({
            "info": { "name": "Shop", "description": text },
            "item": [{
                "name": "In",
                "description": { "content": text },
                "item": [{ "name": "One", "request": {
                    "description": text, "url": "http://a.example",
                    "header": [{ "key": "X-A", "value": "1", "description": text }],
                } }],
            }],
        }))]);
        person.write(&import, SecretsGo::ToTheKeychain);
        for (file, says) in person.files() {
            assert!(!says.contains(SECRET), "{text}: {}: {says}", file.display());
        }
    }
    for text in [
        "Asks for a token, and gives another.",
        "Log in with password: {{password}}",
        "**Password**: `{{password}}`",
        "Status: *open*, or `closed`",
        "Send Bearer <token> and then <b>wait</b> for `<password>`",
        "Use <password>{{password}}</password> here",
        "Use <password></password> or <password/> here",
    ] {
        let (request, _) = one(json!({ "url": "http://a.example", "description": text }));
        assert_eq!(request.description.as_deref(), Some(text));
    }
}

/// A table or the next line does not say that a word is a value: the documentation of an API has
/// as many `| password | string |`. What is taken for one is decided here.
#[test]
fn a_password_in_a_table_or_in_the_next_line_of_a_description_is_taken_out() {
    let described = |text: &str| {
        let (request, _) = one(json!({ "url": "http://a.example", "description": text }));
        request.description.unwrap()
    };
    for text in [
        // By its row.
        "| Password | @ |",
        "| User | ana |\n|---|---|\n| **Password** | `@` |",
        "Name | Type | Example\n--- | --- | ---\nclient_secret | string | \"@\"",
        "<table><tr><td>User</td><td>ana</td></tr>\n<tr>\n<td><b>Password</b></td>\n<td class=\"a\">@</td>\n</tr></table>",
        // By its column.
        "| User | Password |\n|:---|---:|\n| demo1 | @ |\n| demo2 | @ |",
        "| a |\n|---|\n| b |\n\n| API key | For |\n|---|---|\n| @ | tests |",
        "<table>\n<thead><tr><th>User</th><th>Contraseña</th></tr></thead>\n<tr><td>demo1</td><td>@</td></tr>\n</table>",
        // In the next line.
        "Password:\n@",
        "Log in as ana1.\n\n### Access token\n\n```\n@\n```\nThen, go on.",
        "- **Password:**\n  - `@`\n- Other: 1",
        "<p>Password:</p>\n<p>@</p>",
        "Test password<br>@",
        "> # Password\n> @",
        // With more of whose it is.
        "| Password (test) | @ |\n| **API Key** (sandbox) | @ |\n| OAuth token | @ |",
    ] {
        let shown = described(&text.replace('@', SECRET));
        // Nothing else is.
        assert_eq!(shown, text.replace('@', "…"), "{text}");
    }
    for text in [
        // What it is, and not what it is worth.
        "| Name | Type | Notes |\n|---|---|---|\n| password | string | Required |\n| token | varchar(255) | base64 |\n| address1 | string | 24h |",
        "| Token | Lifetime |\n|---|---|\n| Access token | 15min |\n| Refresh token | 30days |",
        "| Token | Algorithm |\n|---|---|\n| Access token | RS256 |\n| Secret | HMAC-SHA256 |",
        "| Key | Notes |\n|---|---|\n| address1 | The first line |",
        "| Password | varchar255 | string(8-20) | char32 | min8 | base64url | bcrypt/PBKDF2 |",
        "| Token | JWT/RS256 | AES-256-GCM | HTTP401 | 100/min | 1000req/s | 10MB | PT24H | 1year |",
        "| Token | read:v2 | offline_v2 | us-east-1 | eu-west-2a | Q3-2024 | page2 | X-Api-Key-V2 |",
        "| Token | 2024-01-01T00:00:00Z | 20240101T100000Z | #/components/schemas/Token1 |",
        "| Token | {token1} | YOUR_TOKEN1 | $TOKEN1 | [RFC7517](#rfc7517) | X-Header1 | step2 |",
        "| Secret | bytes32 | uuidv4 | utf8mb4 | rsa4096 | secp256k1 | 3DES | ERR1001 | 100rps |",
        "## Token\nSection4",
        "Token:\nRFC6749",
        // More than a name: an error, or a limit.
        "| Invalid token | E1001 |\n| Token expired | 401 |\n| Max tokens | 4096 |",
        "| Password | At least 8 characters |",
        "| Password | {{password1}} |",
        "| Token | https://a.example/v1/token |\n| Secret | /v1/secret |",
        "Token:\nRequired in v2",
        "Get a token:\nabc123",
        "Password:\n\nThe one of ana1",
        "password:\n  type: string\n  minLength: 8",
        // It may be one, and nothing says so: a table has a mark, a type or a word there too.
        "| Password | x |",
        "| Password | admin |",
        "| Password | 12345678 |",
        "| Password | demo-1234 |",
        "Password:\nletmein",
    ] {
        assert_eq!(described(text), text);
    }
}

#[test]
fn whatever_a_description_says_looking_at_it_ends() {
    const PIECES: [&str; 42] = [
        "<token>",
        "</token>",
        "|",
        "|",
        "|",
        "\\|",
        "\n",
        "\n",
        "\n\n",
        "|---|",
        "<table>",
        "</table>",
        "<tr>",
        "</tr>",
        "<td>",
        "<td a='ñ'>",
        "</td>",
        "<th>",
        "<br>",
        "<p>",
        "</p>",
        "<",
        "**",
        "`",
        "```",
        "# ",
        "- ",
        "> ",
        "\"",
        " ",
        "\u{a0}",
        ":",
        "Password",
        "Contraseña",
        "API key",
        "ñ1ñ2",
        SECRET,
        SECRET,
        "{{a}}",
        "{{a}} <",
        "string",
        "x",
    ];
    for text in random_texts(&PIECES, 20, 10_000) {
        // Each place is of the text itself: with one that is not, this would stop.
        description(&text, &Said::default());
    }
}

#[test]
fn the_variables_of_a_folder_alone_are_told() {
    let import = read(&[collection(json!({
        "variable": [{ "key": "base", "value": "http://a.example" }],
        "item": [{
            "name": "In",
            "variable": [{ "key": "tenant", "value": SECRET }, { "key": "" }],
            "item": [{
                "name": "One", "variable": [{ "id": "page", "value": "1" }],
                "request": "{{base}}/{{tenant}}",
            }],
        }],
    }))]);
    let told: Vec<_> = import
        .left_out
        .iter()
        .map(|one| (one.place.join("/"), one.what.clone()))
        .collect();
    let of = |place: &str, name: &str| (place.to_owned(), What::FolderVariable(name.into()));
    assert_eq!(told, [of("Shop/In", "tenant"), of("Shop/In/One", "page")]);
    assert_eq!(import.no_value, ["tenant"]);
}

/// A text in a string, in another one, and so on. Read like this each one is a little longer, and
/// it was written twice as long each time.
#[test]
fn a_body_that_is_inside_itself_many_times_does_not_grow_without_end() {
    let brought = |times: usize| {
        let mut body = format!("password={SECRET} {{{{b}}}}");
        for _ in 0..times {
            let inside = body.replace('\\', r"\u005c").replace('"', r"\u0022");
            body = format!("[\"{inside}\"]");
        }
        let (request, import) = one(json!({
            "url": "http://a.example", "method": "POST", "body": { "mode": "raw", "raw": body },
        }));
        let Some(Body::Text(Content::Text { text, .. })) = request.body else {
            panic!("{:?}", request.body);
        };
        assert!(!text.contains(SECRET));
        assert!(text.len() < 10 * body.len(), "{times}: {}", text.len());
        (body, text, import)
    };
    brought(60);
    // And it says the same once it has what was taken out.
    let (body, text, import) = brought(9);
    let variables = import.environments.iter().flat_map(|one| &one.variables);
    let now = variables.fold(text, |text, one| match &one.worth {
        Worth::Secret(secret) => text.replace(&format!("{{{{{}}}}}", one.name), secret.expose()),
        Worth::Text(_) | Worth::Asked => text,
    });
    let innermost = |mut text: String| {
        while let Ok([inside]) = serde_json::from_str::<[String; 1]>(&text) {
            text = inside;
        }
        text
    };
    assert_eq!(innermost(now), innermost(body));
}

/// The name that says that something is a secret can be one that a variable cannot have here.
#[test]
fn a_secret_is_one_whatever_its_name_is_here() {
    let long = format!("{} password", "a long name ".repeat(8).trim());
    for name in ["contraseña", "clave de paso", "mi.contraseña", &long] {
        let rows = json!([{ "key": name, "value": SECRET }]);
        let item = json!([{ "name": "a", "request": "http://a.example" }]);
        let own = collection(json!({ "variable": rows, "item": item }));
        let environment = json!({ "name": "Local", "values": rows });
        for file in [own, environment] {
            Arrived::of(&[&file.to_string()]).keeps(SECRET);
        }
    }
    // One that says nothing of it is called as it was.
    let own = json!([{ "key": "año", "value": "1" }, { "key": "base url", "value": "2" }]);
    let arrived = Arrived::of(&[&json!({ "name": "Local", "values": own }).to_string()]);
    for (name, value) in [("a_o", "1"), ("base_url", "2")] {
        let text = Some((value.to_owned(), false));
        assert_eq!(arrived.worth("Local", name), text, "{name}");
    }
}

/// Somebody pastes one where people read: a name of anything, or what is said of it.
#[test]
fn a_secret_in_a_name_is_shown_nowhere() {
    let k = "ghp_0123456789abcdefghij";
    let named = format!("{{{{{k}}}}}");
    let rows = json!([{ "key": k, "value": "c/d" }, { "key": format!("no {k}"), "value": "1" }]);
    let body = json!({ "mode": "raw", "raw": format!("{named} {{{{${k}}}}} {{{{other {k}}}}}") });
    let own = json!({
        "info": { "name": k, "description": format!("token: {SECRET}") },
        "variable": rows,
        "item": [{ "name": k, "variable": rows, "item": [{ "name": k, "request": {
            "method": "POST",
            "description": format!("Password: {SECRET}, {k}"),
            "url": {
                "raw": format!("http://a.example/{named}/:{k}?{k}=1&x={named}"),
                "variable": [{ "key": k, "value": "1" }],
            },
            "header": [{ "key": k, "value": "1" }, { "key": "X-A", "value": named }],
            "auth": { "type": k },
            "body": body,
        } }] }],
    });
    let environment = json!({ "name": k, "values": rows });
    let arrived = Arrived::of(&[&own.to_string(), &environment.to_string()]);
    arrived.hides(k);
    arrived.hides(SECRET);
}

/// A variable that is a secret where a collection says it is one where somebody says it again and
/// does not say that.
#[test]
fn what_a_collection_marks_is_a_secret_in_each_environment() {
    let mark = json!({ "key": "plain", "value": "x1", "type": "secret" });
    let own = |name: &str, variables: Json| {
        json!({
            "info": { "name": name }, "variable": variables,
            "item": [{ "name": "a", "request": "http://a.example/{{plain}}" }],
        })
    };
    let local = json!({ "name": "Local", "values": [{ "key": "plain", "value": SECRET }] });
    let empty = json!({ "name": "Empty", "values": [] });
    let mut off = mark.clone();
    off["disabled"] = json!(true);
    let clear = json!({ "key": "plain", "value": SECRET });
    let other = own("Other", json!([{ "key": "plain", "value": "x2" }]));
    for files in [
        vec![own("Shop", json!([mark])), local.clone()],
        // Each collection has its own, and the one of the environment is of both.
        vec![own("Shop", json!([mark])), other.clone(), local.clone()],
        vec![
            other,
            own("Shop", json!([mark])),
            local.clone(),
            empty.clone(),
        ],
        // They have one between them, or the same one twice, and one of them marks it.
        vec![
            own("Other", json!([clear])),
            own(
                "Shop",
                json!([{ "key": "plain", "value": SECRET, "type": "secret" }]),
            ),
        ],
        vec![
            own("Other", json!([clear])),
            own(
                "Shop",
                json!([{ "key": "plain", "value": SECRET, "type": "secret" }]),
            ),
            own("Third", json!([])),
            empty.clone(),
        ],
        // The same file says it twice.
        vec![own("Shop", json!([mark, clear]))],
        vec![own("Shop", json!([clear, off]))],
        vec![
            json!({ "name": "Local", "values": [{ "key": "plain", "value": "", "type": "secret" }, clear] }),
        ],
    ] {
        let texts: Vec<String> = files.iter().map(Json::to_string).collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        Arrived::of(&texts).keeps(SECRET);
    }
    // Another value, of another collection, is another thing.
    let texts = [
        own("Shop", json!([{ "key": "plain", "value": "x1" }])).to_string(),
        own(
            "Other",
            json!([{ "key": "plain", "value": SECRET, "type": "secret" }]),
        )
        .to_string(),
    ];
    let arrived = Arrived::of(&[&texts[0], &texts[1]]);
    assert_eq!(arrived.worth("Shop", "plain"), Some(("x1".into(), false)));
    arrived.keeps(SECRET);
    // What nobody marks is as it was.
    let text = json!([{ "key": "plain", "value": "x1" }]);
    let texts = [
        own("Shop", text).to_string(),
        local.to_string().replace(SECRET, "x3"),
    ];
    let arrived = Arrived::of(&[&texts[0], &texts[1]]);
    assert_eq!(arrived.worth("Local", "plain"), Some(("x3".into(), false)));
}

/// The address of a server with a secret in its query stays as text, but not where somebody marks
/// it: nor where an environment says it again and does not.
#[test]
fn a_link_that_a_collection_marks_is_a_secret_in_each_environment() {
    let link = |host: &str| format!("https://{host}/hook?token={SECRET}");
    let local = json!({ "name": "Local", "values": [{ "key": "it", "value": link("b.example") }] });
    let read_with = |kind: &str| {
        let own = collection(json!({
            "variable": [{ "key": "it", "value": link("a.example"), "type": kind }],
            "item": [{ "name": "a", "request": "{{it}}" }],
        }));
        Arrived::of(&[&own.to_string(), &local.to_string()])
    };
    let told = What::SecretOfServer("it".into());
    let marked = read_with("secret");
    marked.keeps(SECRET);
    assert!(!whats(&marked.import).contains(&&told));
    assert!(whats(&read_with("default").import).contains(&&told));
}

/// What a variable is worth is more than one part of a path there, and one here.
#[test]
fn a_variable_with_a_path_in_it_is_sent_as_it_was() {
    let one = |name: &str, url: &str| json!({ "name": name, "request": url });
    let own = collection(json!({
        "variable": [
            { "key": "host", "value": "a.example" }, { "key": "api", "value": "{{version}}/shop" },
            { "key": "key", "value": SECRET }, { "key": "mine", "value": "in/it" },
        ],
        "item": [
            one("Path", "{{host}}/{{api}}/orders?q={{api}}"),
            one("Again", "{{host}}/{{api}}"),
            one("Query", "{{host}}/{{all}}"),
            one("Two", "{{host}}/{{all}}?page=2"),
            one("Plain", "http://b.example/x/{{version}}/y/{{one}}"),
            one("One", "{{host}}/{{one}}"),
            one("Secret", "{{host}}/{{key}}/{{version}}"),
            one("Lost", "{{host}}/{{$guid}}/{{version}}"),
            { "name": "After", "request": { "url": {
                "raw": "{{host}}/:id/{{version}}", "variable": [{ "key": "id", "value": "7" }] } } },
            // A credential in another place makes a secret of it, and of what is made of it.
            { "name": "Used", "request": { "url": "{{host}}/{{mine}}/a", "header": [
                { "key": "X-Token", "value": "{{mine}}" }] } },
        ],
    }));
    let part = |name: &str, version: &str, all: &str| {
        json!({ "name": name, "values": [{ "key": "version", "value": version },
            { "key": "one", "value": "o" }, { "key": "all", "value": all }] })
    };
    let x = part("X", "rest/v1", "orders?size=1");
    let y = part("Y", "v2", "orders");
    let arrived = Arrived::of(&[&own.to_string(), &x.to_string(), &y.to_string()]);
    for (environment, name, address) in [
        (
            "X",
            "Path",
            "a.example/rest/v1/shop/orders?q=rest%2Fv1%2Fshop",
        ),
        ("Y", "Path", "a.example/v2/shop/orders?q=v2%2Fshop"),
        ("X", "Again", "a.example/rest/v1/shop"),
        ("X", "Query", "a.example/orders?size=1"),
        ("X", "Plain", "b.example/x/rest/v1/y/o"),
        ("X", "One", "a.example/o"),
        // These are told.
        ("X", "Two", "a.example/orders%3Fsize%3D1?page=2"),
        ("X", "After", "a.example/7/rest%2Fv1"),
        ("X", "Secret", &format!("a.example/{SECRET}/rest%2Fv1")),
        ("X", "Used", "a.example/in%2Fit/a"),
    ] {
        let sent = arrived.sends(environment, &format!("Shop/{name}"));
        let sent = sent.replace("x-token: in/it\n", "");
        assert_eq!(sent, format!("GET http://{address}\n"), "{environment}");
    }
    for (name, variable) in [
        ("After", "version"),
        ("Secret", "version"),
        ("Lost", "version"),
        ("Two", "all"),
        ("Used", "mine"),
    ] {
        let what = What::PathVariable(variable.into());
        arrived.tells(&format!("Shop/{name}"), &what);
    }
    // The two that start the same have one between them.
    let changed = What::Renamed {
        from: "host + api".into(),
        to: "host_api".into(),
    };
    arrived.tells("", &changed);
    assert_eq!(arrived.worth("X", "host_api_2"), None);
    arrived.keeps(SECRET);
}

/// What is made of a secret that has no value in the file is no half of it: it is asked for.
#[test]
fn a_value_made_of_a_secret_with_none_is_asked_for() {
    let own = collection(json!({
        "variable": [
            { "key": "auth", "value": "Bearer {{token}}" }, { "key": "deep", "value": "x {{auth}}" },
            { "key": "token", "value": "", "type": "secret" }, { "key": "plain", "value": "1" },
            { "key": "empty", "value": "" }, { "key": "made", "value": "a{{empty}}" },
        ],
        "item": [{ "name": "a", "request": { "url": "http://a.example/{{plain}}/{{made}}",
            "header": [{ "key": "Authorization", "value": "{{auth}}" }] } }],
    }));
    let real = json!({ "name": "Real", "values": [{ "key": "token", "value": SECRET }] });
    let none = json!({ "name": "None", "values": [] });
    let arrived = Arrived::of(&[&own.to_string(), &real.to_string(), &none.to_string()]);
    let asked = Some(("?".to_owned(), true));
    for name in ["token", "auth", "deep"] {
        assert_eq!(arrived.worth("None", name), asked, "{name}");
    }
    for name in ["auth", "deep"] {
        arrived.tells("None", &What::Nested(name.into()));
    }
    // Where it has one, all of it is there; and what is empty and no secret is nothing.
    let whole = Some((format!("Bearer {SECRET}"), true));
    assert_eq!(arrived.worth("Real", "auth"), whole);
    for environment in ["Real", "None"] {
        let made = Some(("a".to_owned(), false));
        assert_eq!(arrived.worth(environment, "made"), made);
    }
    assert_eq!(arrived.told().len(), 2, "{:?}", arrived.told());
}

/// A file that asks for more than anybody writes ends soon, whether it is read or not. Here each
/// environment has the variables of every collection.
#[test]
fn nothing_grows_without_end() {
    let many = |n: usize, one: &dyn Fn(usize) -> Json| Json::Array((0..n).map(one).collect());
    let shop = |variables: Json| collection(json!({ "variable": variables, "item": [] }));
    let environments = |n: usize| {
        (0..n).map(|n| json!({ "name": format!("E{n}"), "values": [{ "key": "x", "value": "1" }] }))
    };
    let named = |n: usize| json!({ "key": format!("v{n}"), "value": "1" });
    let next = |n: usize| {
        let next = format!("{{{{v{}}}}}", n + 1);
        json!({ "key": format!("v{n}"), "value": next })
    };
    let off = |n: usize| json!({ "key": format!("v{n}"), "value": "1", "disabled": true });
    let mut long = many(
        150,
        &|n| json!({ "key": format!("v{n}"), "value": "{{long}}" }),
    );
    let whole = json!({ "key": "long", "value": "x".repeat(900_000) });
    long.as_array_mut().unwrap().push(whole);
    // The one that has them all is first: nothing is known of the others yet.
    let every: String = (0..1_500).map(|n| format!("{{{{w{n}}}}}")).collect();
    let mut deep = many(
        1_500,
        &|n| json!({ "key": format!("w{n}"), "value": "{{long}}" }),
    );
    let deep = deep.as_array_mut().unwrap();
    deep.insert(0, json!({ "key": "top", "value": every }));
    deep.push(json!({ "key": "long", "value": "x".repeat(100_000) }));
    let again = json!({ "name": "Local", "values": [
        { "key": "k", "value": "x {{y}} ".repeat(40_000) }] });
    let again = vec![
        collection(
            json!({ "variable": [{ "key": "k", "value": "1" }], "item": [
            { "name": "a", "request": { "url": "http://a", "description": "{{k}}".repeat(20_000) } }] }),
        ),
        again,
    ];
    let api = json!([{ "key": "api", "value": "a/".repeat(100_000) }]);
    let start = json!({ "variable": api, "item": [
        { "name": "a", "request": format!("http://a/{}", "{{api}}".repeat(3_000)) }] });
    let tokens = many(1_000, &|n| {
        json!({ "name": "a", "request": { "url": "http://a", "header": [
            { "key": "X-Token", "value": format!("secret-{n}") }] } })
    });
    let paths = many(
        1_000,
        &|n| json!({ "name": "a", "request": format!("http://a/{n}/{{{{api}}}}") }),
    );
    let paths = json!({ "variable": [{ "key": "api", "value": "a/b" }], "item": paths });
    let with = |first: Vec<Json>, n: usize| {
        let all = first.into_iter().chain(environments(n));
        all.collect::<Vec<_>>()
    };
    let mut other = shop(json!([{ "key": "v20000", "value": "2" }]));
    other["info"]["name"] = json!("Other");
    let mut refused = Vec::new();
    for (name, files) in [
        ("large", with(vec![shop(many(5_000, &named))], 20)),
        ("chain", vec![shop(many(20_000, &next)), other]),
        ("off", vec![shop(many(20_000, &off))]),
        ("again", again),
        ("start", vec![collection(start)]),
        ("deep", vec![shop(Json::Array(deep.clone()))]),
        ("variables", with(vec![shop(many(1_000, &named))], 600)),
        ("letters", vec![shop(long)]),
        (
            "secrets",
            with(vec![collection(json!({ "item": tokens }))], 600),
        ),
        ("starts", with(vec![collection(paths)], 600)),
    ] {
        let files = files.iter().map(|says| (name.to_owned(), says.to_string()));
        let files: Vec<_> = files.collect();
        let started = std::time::Instant::now();
        let read = read_postman(&files);
        let took = started.elapsed();
        println!("{name}: {took:?} {}", read.is_ok());
        assert!(took.as_secs() < 60, "{name}: {took:?}");
        if let Err(error) = read {
            assert_eq!(error.problem, NotPostman::TooLarge);
            refused.push(error.file);
        }
    }
    assert_eq!(
        refused,
        ["deep", "variables", "letters", "secrets", "starts"]
    );
}
