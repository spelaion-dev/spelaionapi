use spelaion_files::FileOf;
use spelaion_files::Secret;
use spelaion_files::keychain::{Keychain, KeychainError};

use super::*;
use crate::collections::{Auth, Body, ResolvedRequest, Row};
use crate::environments::EnvironmentsFolder;
use crate::postman::{Import, NewFolder, SecretsGo, Worth, read_postman};

fn import(export: &Export) -> Import {
    let one = |(name, bytes)| (name, String::from_utf8(bytes).unwrap());
    let files: Vec<_> = files_of(export).into_iter().map(one).collect();
    match read_postman(&files) {
        Ok(import) => import,
        Err(error) => panic!("{error}"),
    }
}

/// The same names, folders and requests, in any order: here they are in alphabetical one.
fn assert_same(ours: &Folder, theirs: &NewFolder) {
    assert_eq!(ours.name(), theirs.name);
    assert_eq!(defaults_without_name(ours), theirs.says, "{}", ours.id);
    assert_eq!(ours.requests.len(), theirs.requests.len(), "{}", ours.id);
    for request in &ours.requests {
        let own = theirs
            .requests
            .iter()
            .find(|one| one.name == request.name());
        let own = own.unwrap_or_else(|| panic!("{}", request.id));
        let says = request.content.as_ref().unwrap();
        assert_eq!(without_name(says), own.says, "{}", request.id);
    }
    assert_eq!(ours.folders.len(), theirs.folders.len(), "{}", ours.id);
    for folder in &ours.folders {
        let own = theirs.folders.iter().find(|one| one.name == folder.name());
        assert_same(folder, own.unwrap());
    }
}

#[test]
fn what_is_exported_and_imported_is_the_same() {
    let person = Person::new(SHOP);
    let export = person.export(&["live"], Format::Postman);
    assert_eq!(
        export.files(),
        [
            "shop.postman_collection.json",
            "live.postman_environment.json"
        ]
    );
    assert_eq!((export.requests, export.folders), (6, 1));

    let import = import(&export);
    let folder = CollectionsFolder::new(&person.at("shop/.spelaion"), FileOf::Team).load();
    assert_same(&folder.collections[0], &import.collections[0]);

    assert_eq!(import.environments.len(), 1);
    let environment = &import.environments[0];
    assert_eq!(environment.name, "Live");
    let worth = |name: &str| {
        let one = environment.variables.iter().find(|one| one.name == name);
        match &one.unwrap().worth {
            Worth::Text(text) => Some(text.clone()),
            Worth::Asked => None,
            Worth::Secret(_) => panic!("{name}"),
        }
    };
    assert_eq!(worth("base").as_deref(), Some("https://api.shop.example"));
    assert_eq!(worth("customer").as_deref(), Some("42"));
    assert_eq!(worth("price").as_deref(), Some("5 $"));
    assert_eq!(worth("token"), None);
    assert_eq!(worth("password"), None);
    // Nothing is told of what is the same, but for the file.
    assert_eq!(whats(&export), [&What::File("photo.png".into())]);
    assert_eq!(export.secrets, ["api_key", "password", "token"]);
    assert_eq!(export.no_value, ["from", "kind", "note", "scope", "trace"]);
}

struct NoKeychain;

impl Keychain for NoKeychain {
    fn available(&self) -> bool {
        false
    }
    fn get(&self, _: &str) -> Result<Option<Secret>, KeychainError> {
        panic!("an export reads no secret")
    }
    fn set(&self, _: &str, _: &Secret) -> Result<(), KeychainError> {
        panic!("a secret came back")
    }
    fn delete(&self, _: &str) -> Result<(), KeychainError> {
        Ok(())
    }
}

/// What a request is sent with, whoever says each thing.
#[derive(Debug, PartialEq)]
struct Sent {
    method: String,
    address: String,
    path: BTreeMap<String, String>,
    query: Vec<Row>,
    headers: Vec<Row>,
    auth: Auth,
    body: Option<Body>,
    follows: bool,
}

fn sent(resolved: ResolvedRequest) -> Sent {
    let ResolvedRequest { request, .. } = resolved;
    let base = resolved.base_url.map(|base| base.value).unwrap_or_default();
    let mut headers: Vec<Row> = resolved.headers.into_iter().map(|one| one.value).collect();
    headers.sort_by(|one, other| one.name.cmp(&other.name));
    Sent {
        method: request.method,
        // A `:` that starts a part is the start of a name there.
        address: format!("{}{}", base.trim_end_matches('/'), request.url).replace("%3A", ":"),
        path: request.path,
        query: request
            .query
            .into_iter()
            .filter(|one| one.enabled)
            .collect(),
        headers,
        auth: resolved.auth.value,
        body: request.body,
        follows: resolved.options.follow_redirects.value,
    }
}

/// Each request of `person` is sent as before once it is exported and imported, by its name.
fn assert_sent_the_same(person: &Person) -> Export {
    let export = person.export(&[], Format::Postman);
    let import = import(&export);
    let other = tempfile::tempdir().unwrap();
    let requests = CollectionsFolder::new(other.path(), FileOf::Person);
    let environments = EnvironmentsFolder::personal(other.path());
    let done = import.write(&requests, &environments, SecretsGo::Nowhere, &NoKeychain);
    assert!(done.is_ok());
    let all = |collections: &Collections| {
        let mut found = BTreeMap::new();
        let mut folders: Vec<&Folder> = collections.collections.iter().collect();
        while let Some(folder) = folders.pop() {
            folders.extend(&folder.folders);
            for one in &folder.requests {
                let resolved = collections.resolve(&one.id).unwrap();
                found.insert(one.name().to_owned(), sent(resolved));
            }
        }
        found
    };
    let ours = CollectionsFolder::new(&person.at("shop/.spelaion"), FileOf::Team).load();
    let (ours, theirs) = (all(&ours), all(&requests.load()));
    assert_eq!(ours.len(), theirs.len());
    for (name, ours) in &ours {
        assert_eq!(Some(ours), theirs.get(name), "{name}");
    }
    export
}

#[test]
fn a_request_is_sent_the_same_whatever_its_folders_give_it() {
    let person = Person::new(&[
        (
            "apis/api/_folder.toml",
            r#"
base_url = "https://api.example:8443/v1/"
headers = [
    { name = "X-Team", value = "shop" },
    { name = "X-Off", value = "yes" },
    { name = "X-Never", value = "no", enabled = false },
]
[auth]
type = "bearer"
token = "{{token}}"
"#,
        ),
        (
            "apis/api/inside/_folder.toml",
            r#"
base_url = "{{other}}/api"
headers = [{ name = "X-Team", value = "inside" }]
[auth]
type = "bearer"
token = "{{other_token}}"
"#,
        ),
        (
            "apis/api/a.toml",
            r#"
method = "GET"
url = "/a:b/:c/{id}"
headers = [{ name = "X-Off", value = "", enabled = false }]
[path]
id = "a/b"
"#,
        ),
        (
            "apis/api/inside/b.toml",
            "method = \"POST\"\nurl = \"/b\"\nheaders = [{ name = \"X-Own\", value = \"1\" }]",
        ),
        (
            "apis/api/inside/c.toml",
            "method = \"DELETE\"\nurl = \"{{host}}:8080/c\"\n[auth]\ntype = \"none\"",
        ),
        (
            "apis/api/d.toml",
            "method = \"GET\"\nurl = \"https://[::1]:80/d\"\n[auth]\ntype = \"none\"",
        ),
        (
            "apis/api/by-hand.toml",
            r#"
method = "GET"
url = "http://api.example"
headers = [{ name = "Authorization", value = "Digest {{digest}}" }]
[auth]
type = "none"
"#,
        ),
    ]);
    let export = assert_sent_the_same(&person);
    let told = told(&export);
    assert_eq!(
        told,
        [
            ("api".into(), What::FolderHeaders),
            ("api / inside".into(), What::FolderHeaders),
        ]
    );
}

#[test]
fn what_a_folder_says_of_who_sends_goes_to_no_other_server() {
    let person = Person::new(&[
        (
            "apis/api/_folder.toml",
            r#"
base_url = "https://api.example"
headers = [{ name = "X-Api-Key", value = "{{key}}" }, { name = "X-Plain", value = "1" }]
[auth]
type = "bearer"
token = "{{token}}"
"#,
        ),
        (
            "apis/api/elsewhere.toml",
            "method = \"GET\"\nurl = \"https://other.example/a\"",
        ),
    ]);
    for format in [Format::Postman, Format::Http, Format::OpenApi] {
        let export = person.export(&[], format);
        assert!(
            whats(&export).contains(&&What::CredentialElsewhere),
            "{format:?}"
        );
        let name = export.files()[0].clone();
        let text = text_of(&export, &name);
        assert!(!text.contains("X-Api-Key"), "{text}");
        assert!(text.contains("X-Plain"), "{text}");
        match format {
            Format::Postman => {
                let says: serde_json::Value = serde_json::from_str(&text).unwrap();
                let auth = &says["item"][0]["request"]["auth"];
                assert_eq!(auth, &serde_json::json!({ "type": "noauth" }));
            }
            _ => assert!(!text.to_lowercase().contains("bearer"), "{text}"),
        }
    }
}

#[test]
fn what_postman_cannot_say_is_told() {
    let person = Person::new(&[
        (
            "apis/api/a.toml",
            r#"
method = "GET"
url = "/files/{name}.pdf"
[path]
name = "a b"
[capture]
id = { on = "json", at = "$.id" }
other = { on = "status" }
[options]
timeout = 5
"#,
        ),
        (
            "apis/api/b.toml",
            r#"
method = "POST"
url = "https://a.example/b"
[body]
type = "text"
text = "{{sent}} as it is"
variables = false
"#,
        ),
        ("apis/api/broken.toml", "method = 1"),
        (
            "environments/live.toml",
            r#"
env = "prod"
tunnel = "office"
hosts = ["*.example"]
[variables]
home = "${user.home}"
"#,
        ),
    ]);
    let export = person.export(&["live"], Format::Postman);
    let text = text_of(&export, "api.postman_collection.json");
    assert!(text.contains("{{base_url}}/files/a%20b.pdf"), "{text}");
    let own: Vec<_> = told(&export);
    for (place, what) in [
        ("api / a", What::NoBaseUrl),
        ("api / a", What::Captures(2)),
        ("api / a", What::Timeouts),
        ("api / a", What::PathValue("name".into())),
        ("api / b", What::Braces),
        ("live", What::EnvironmentType("prod".into())),
        ("live", What::Tunnel("office".into())),
        ("live", What::Hosts),
        ("live", What::EachPersons("home".into())),
    ] {
        assert!(own.contains(&(place.into(), what.clone())), "{what:?}");
    }
    let is_broken =
        |(place, what): &(String, What)| place == "api / broken" && matches!(what, What::Broken(_));
    assert!(own.iter().any(is_broken), "{own:?}");
    assert_eq!(own.len(), 10, "{own:?}");
}
