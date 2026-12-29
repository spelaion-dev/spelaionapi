use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use super::*;
use crate::collections::{CollectionsFolder, FolderDefaults, Request};
use crate::folders::Folders;

mod http_text;
mod openapi;
mod postman;
mod secrets;
mod writing;

const ALL: [Format; 4] = [
    Format::Postman,
    Format::OpenApi,
    Format::Http,
    Format::Files,
];

/// A person with the team's folder of a repository open.
struct Person {
    dir: tempfile::TempDir,
    /// How the ids of the team's folder start.
    team: String,
}

impl Person {
    /// With `files` in the team's folder, by their path in it.
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let person = Self {
            dir,
            team: String::new(),
        };
        std::fs::create_dir_all(person.at("shop/.spelaion/apis")).unwrap();
        for (file, text) in files {
            person.write(file, text);
        }
        let team = person.folders().open(&person.at("shop")).unwrap();
        Self {
            team: team.id(),
            ..person
        }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    /// A file of ours, without the line that all of them have.
    fn write(&self, file: &str, text: &str) {
        let is_ours = Path::new(file).extension().is_some_and(|own| own == "toml");
        let text = if is_ours {
            format!("schema_version = 1\n{text}")
        } else {
            text.to_owned()
        };
        self.write_bytes(file, text.as_bytes());
    }

    fn write_bytes(&self, file: &str, bytes: &[u8]) {
        let file = if let Some(own) = file.strip_prefix("personal/") {
            self.at("personal").join(own)
        } else {
            self.at("shop/.spelaion").join(file)
        };
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }

    fn folders(&self) -> Folders {
        Folders::new(&self.at("personal"))
    }

    fn id(&self, own: &str) -> String {
        format!("{}/{own}", self.team)
    }

    /// The collection `api` of the team, with its environments `chosen`.
    fn export(&self, chosen: &[&str], format: Format) -> Export {
        let chosen: Vec<String> = chosen.iter().map(|own| self.id(own)).collect();
        let done = self.folders().export(&self.id("api"), &chosen, format);
        done.unwrap_or_else(|error| panic!("{format:?}: {error}"))
    }
}

/// The files of an export, by their name: those of a zip are the ones that it has.
fn files_of(export: &Export) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    for file in &export.files {
        if !file.name.ends_with(".zip") {
            found.insert(file.name.clone(), file.bytes.clone());
            continue;
        }
        let read = std::io::Cursor::new(file.bytes.clone());
        let mut zip = zip::ZipArchive::new(read).unwrap();
        for at in 0..zip.len() {
            let mut one = zip.by_index(at).unwrap();
            let mut bytes = Vec::new();
            one.read_to_end(&mut bytes).unwrap();
            found.insert(one.name().unwrap().into_owned(), bytes);
        }
    }
    found
}

fn text_of(export: &Export, name: &str) -> String {
    let files = files_of(export);
    let bytes = files.get(name);
    let bytes = bytes.unwrap_or_else(|| panic!("{name}: {:?}", files.keys()));
    String::from_utf8(bytes.clone()).unwrap()
}

fn whats(export: &Export) -> Vec<&What> {
    export.left_out.iter().map(|one| &one.what).collect()
}

/// The place in lines, for what a test says that is told.
fn told(export: &Export) -> Vec<(String, What)> {
    let one = |one: &LeftOut| (one.place.join(" / "), one.what.clone());
    export.left_out.iter().map(one).collect()
}

/// A collection as the import of Postman's leaves one: all of its requests after one address.
const SHOP: &[(&str, &str)] = &[
    (
        "apis/api/_folder.toml",
        r#"
name = "Shop"
description = "What is **bought**"
base_url = "{{base}}"
[auth]
type = "bearer"
token = "{{token}}"
"#,
    ),
    (
        "apis/api/orders/_folder.toml",
        r#"
name = "Orders"
description = "Of the customers"
[auth]
type = "api_key"
name = "X-Api-Key"
value = "{{api_key}}"
in = "header"
[options]
follow_redirects = false
"#,
    ),
    (
        "apis/api/orders/search.toml",
        r#"
name = "Search"
description = "With *all* of it:\n\n- one\n- two"
method = "GET"
url = "/v2/customers/{customer}/orders/{{kind}}"
query = [
    { name = "status", value = "open & paid" },
    { name = "note", value = "a+b=100% #1" },
    { name = "name of it", value = "ñandú" },
    { name = "expand" },
    { name = "empty", value = "" },
    { name = "from", value = "{{from}}", enabled = false, description = "A date" },
]
headers = [
    { name = "Accept", value = "application/json" },
    { name = "X-Trace", value = "{{trace}}", enabled = false, description = "Of the day" },
]
[path]
customer = "{{customer}}"
"#,
    ),
    (
        "apis/api/orders/create.toml",
        r#"
name = "Create an order"
method = "POST"
url = "/v2/orders"
[auth]
type = "basic"
username = "ana"
password = "{{password}}"
[body]
type = "json"
text = '''
{
  "z": 1.10,
  "a": ["{{customer}}", {"b": null}]
}'''
[options]
follow_redirects = true
"#,
    ),
    (
        "apis/api/orders/search-body.toml",
        r#"
name = "Search with a body"
method = "GET"
url = "/v2/orders"
[auth]
type = "none"
[body]
type = "xml"
text = "<a>{{customer}}</a>"
"#,
    ),
    (
        "apis/api/login.toml",
        r#"
name = "Log in"
method = "POST"
url = "https://login.shop.example/token"
[auth]
type = "api_key"
name = "key"
value = "{{api_key}}"
in = "query"
[body]
type = "form"
fields = [
    { name = "user", value = "a&b=c d" },
    { name = "scope", value = "{{scope}}", description = "What for" },
    { name = "old", value = "1", enabled = false },
]
"#,
    ),
    (
        "apis/api/template.toml",
        r#"
name = "A template"
method = "PURGE"
url = "/v2/text"
[body]
type = "text"
text = "{{#if a}}\nyes\n"
variables = false
"#,
    ),
    (
        "apis/api/upload.toml",
        r#"
name = "Upload"
method = "PUT"
url = "/"
[body]
type = "multipart"
parts = [
    { name = "note", value = "{{note}}", content_type = "text/markdown" },
    { name = "photo", file = "photo.png", content_type = "image/png", description = "Of it" },
    { name = "none", value = "", enabled = false },
]
"#,
    ),
    ("apis/api/photo.png", "a photo"),
    (
        "environments/live.toml",
        r#"
name = "Live"
[variables]
base = "https://api.shop.example"
customer = "42"
price = "5 $$"
token = { secret = "keychain" }
password = { secret = "prompt" }
"#,
    ),
];

/// What a request says, but the name of its file.
fn without_name(says: &Request) -> Request {
    Request {
        name: None,
        ..says.clone()
    }
}

fn defaults_without_name(folder: &Folder) -> FolderDefaults {
    match &folder.defaults {
        crate::collections::Defaults::Loaded { says, .. } => FolderDefaults {
            name: None,
            ..says.clone()
        },
        crate::collections::Defaults::None => FolderDefaults::default(),
        crate::collections::Defaults::Broken(problem) => panic!("{problem}"),
    }
}
