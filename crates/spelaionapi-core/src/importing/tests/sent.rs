use std::path::{Path, PathBuf};

use spelaion_files::FileOf;
use spelaion_files::Secret;
use spelaion_files::keychain::{Keychain, KeychainError};

use super::super::*;
use crate::collections::{Collections, CollectionsFolder, Request};
use crate::environments::EnvironmentsFolder;
use crate::postman::{SecretsGo, What};

/// Where nothing may go.
pub(crate) struct NoKeychain;

impl Keychain for NoKeychain {
    fn available(&self) -> bool {
        true
    }
    fn get(&self, _: &str) -> Result<Option<Secret>, KeychainError> {
        Ok(None)
    }
    fn set(&self, entry: &str, _: &Secret) -> Result<(), KeychainError> {
        panic!("a secret went to the keychain, as {entry}");
    }
    fn delete(&self, _: &str) -> Result<(), KeychainError> {
        Ok(())
    }
}

pub(crate) fn fixture(name: &str) -> PathBuf {
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/importing");
    own.join(name)
}

pub(crate) fn read(name: &str) -> ReadFiles {
    match read_files(&[fixture(name)], &Choices::default()) {
        Ok(read) => read,
        Err(error) => panic!("{error}"),
    }
}

/// What arrives when nobody says another thing.
pub(crate) fn at_first(read: &ReadFiles) -> BTreeSet<usize> {
    let sent = read.sent().into_iter().enumerate();
    sent.filter(|(_, one)| one.is_chosen)
        .map(|(at, _)| at)
        .collect()
}

pub(crate) fn all(read: &ReadFiles) -> BTreeSet<usize> {
    (0..read.sent().len()).collect()
}

pub(crate) struct Disk {
    dir: tempfile::TempDir,
}

impl Disk {
    /// Writes `import`, each secret asked for or, with `keychain`, kept there.
    pub fn with(import: &Import, secrets: SecretsGo, keychain: &dyn Keychain) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let personal = dir.path().join("personal");
        std::fs::create_dir(&personal).unwrap();
        let requests = CollectionsFolder::new(&personal, FileOf::Person);
        let environments = EnvironmentsFolder::personal(&personal);
        let written = import.write(&requests, &environments, secrets, keychain);
        written.unwrap();
        Self { dir }
    }

    pub fn of(import: &Import) -> Self {
        Self::with(import, SecretsGo::ToTheKeychain, &NoKeychain)
    }

    /// All that is there: the path of each file and folder, from the top, and what it says.
    pub fn files(&self) -> Vec<(String, String)> {
        let mut found = Vec::new();
        let mut folders = vec![self.dir.path().to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let own = path.strip_prefix(self.dir.path()).unwrap();
                let own = own.display().to_string().replace('\\', "/");
                if path.is_dir() {
                    found.push((own, String::new()));
                    folders.push(path);
                } else {
                    let says = std::fs::read(&path).unwrap();
                    found.push((own, String::from_utf8(says).unwrap()));
                }
            }
        }
        found
    }

    pub fn collections(&self) -> Collections {
        let personal = self.dir.path().join("personal");
        let all = CollectionsFolder::new(&personal, FileOf::Person).load();
        assert!(all.problems.is_empty(), "{:?}", all.problems);
        all
    }

    pub fn environment(&self, id: &str) -> String {
        let end = format!("environments/{id}.toml");
        let mut files = self.files().into_iter();
        files.find(|(path, _)| path.ends_with(&end)).unwrap().1
    }
}

pub(crate) fn whats(import: &Import) -> Vec<&What> {
    import.left_out.iter().map(|one| &one.what).collect()
}

/// The requests, by their names, in the order in which they come.
pub(crate) fn requests(import: &Import) -> Vec<(String, Request)> {
    let mut found = Vec::new();
    let mut folders: Vec<_> = import.collections.iter().collect();
    while let Some(folder) = folders.pop() {
        let own = folder.requests.iter();
        found.extend(own.map(|one| (one.name.clone(), one.says.clone())));
        folders.extend(folder.folders.iter().rev());
    }
    found
}

#[test]
fn each_file_is_told_by_what_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, says: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, says).unwrap();
        path
    };
    let commands = file(
        "all.txt",
        "curl https://a.example/1\n\ncurl https://a.example/2 -d x=1 | jq .\n",
    );
    let one = file("one.sh", "#!/bin/sh\ncurl -k https://b.example/3\n");
    let postman = file("shop.json", r#"{"info": {"name": "Shop"}, "item": []}"#);
    let files = [
        commands,
        one,
        postman,
        fixture("vscode.http"),
        fixture("firefox.har"),
    ];
    let Ok(read) = read_files(&files, &Choices::default()) else {
        panic!("one of them is not read");
    };
    let import = read.import(&at_first(&read));
    let names: Vec<_> = import
        .collections()
        .into_iter()
        .map(|one| one.name)
        .collect();
    assert_eq!(names, ["Shop", "all", "one", "vscode", "firefox"]);
    assert!(whats(&import).contains(&&What::OtherCommand("jq".into())));
    assert!(whats(&import).contains(&&What::VerificationOff));

    let not_read = |path: PathBuf| match read_files(&[path], &Choices::default()) {
        Ok(_) => panic!("it is read"),
        Err(error) => error.problem,
    };
    assert_eq!(not_read(file("a.toml", "a = 1")), NotPostman::Neither);
    assert_eq!(not_read(file("a.http", "# nothing\n")), NotPostman::Neither);
    let deep = format!("{}{}", r#"{"log": {"entries": ["#, "[".repeat(100_000));
    assert!(matches!(
        not_read(file("deep.har", &deep)),
        NotPostman::NotJson { .. }
    ));
}

#[test]
fn a_file_with_more_requests_than_can_be_looked_at_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let most = MOST + 1;
    let entry = r#"{"request": {"method": "GET", "url": "https://a.example/"}},"#;
    let har = format!(r#"{{"log": {{"entries": [{}{{}}]}}}}"#, entry.repeat(MOST));
    let files = [
        ("a.har", har),
        ("a.http", "GET https://a.example/\n###\n".repeat(most)),
        ("a.sh", "curl https://a.example/\n".repeat(most)),
    ];
    for (name, says) in files {
        let path = dir.path().join(name);
        std::fs::write(&path, says).unwrap();
        match read_files(&[path], &Choices::default()) {
            Ok(_) => panic!("{name} is read"),
            Err(error) => assert_eq!(error.problem, NotPostman::TooManyRequests, "{name}"),
        }
    }
}

#[test]
fn what_is_pasted_is_a_collection_only_when_it_has_several() {
    let one = "curl https://a.example/1 | jq .";
    assert!(read_commands(one, None).unwrap().is_none());
    let two = format!("{one}\ncurl -H 'Authorization: Bearer pasted-token-1' https://a.example/2");
    let Some(read) = read_commands(&two, None).unwrap() else {
        panic!("it has two");
    };
    let import = read.import(&BTreeSet::new());
    assert_eq!(import.collections()[0].requests, 2);
    assert!(import.has_secrets_to_keep());
    let disk = Disk::with(&import, SecretsGo::Nowhere, &NoKeychain);
    for (path, says) in disk.files() {
        assert!(!says.contains("pasted-token-1"), "{path}: {says}");
    }
}

/// Each request of `import`, with its body when it is a text.
fn asked(import: &Import) -> Vec<String> {
    let one = |(_, says): (String, Request)| {
        let body = match says.body {
            Some(crate::collections::Body::Json(crate::collections::Content::Text {
                text,
                ..
            })) => text,
            Some(other) => format!("{other:?}"),
            None => String::new(),
        };
        let headers = says.headers.iter().filter(|row| row.name == "X-A");
        let headers: Vec<_> = headers.filter_map(|row| row.value.clone()).collect();
        format!("{} {} {}{body}", says.method, says.url, headers.concat())
    };
    requests(import).into_iter().map(one).collect()
}

fn in_a_file(name: &str, says: &str) -> Result<ReadFiles, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, says).unwrap();
    read_files(&[path], &Choices::default()).map_err(|error| error.problem.to_string())
}

/// `curl.exe` is of any shell, and what was read as another's lost requests.
#[test]
fn a_script_with_curl_exe_is_read_as_its_own_shell_does() {
    let cmd = ["a.bat", "a.CMD", "a.txt"].as_slice();
    let bash = ["a.sh", "a.bash", "a.txt"].as_slice();
    let json = r#"-H "Content-Type: application/json" -d"#;
    let brien = r#""{\"name\": \"O'Brien\"}""#;
    let cases = [
        (
            cmd,
            "if not exist x (\r\n  curl.exe -L -o \"a.zip\" \"https://a.example/1\"\r\n)\r\ncurl.exe \"https://a.example/2\"\r\n".to_owned(),
            ["GET /1 ", "GET /2 "],
        ),
        (
            cmd,
            "echo hola (uno\r\ncurl.exe https://a.example/1\r\ncurl.exe https://a.example/2\r\n"
                .to_owned(),
            ["GET /1 ", "GET /2 "],
        ),
        (
            cmd,
            format!("curl.exe https://a.example/1 {json} {brien}\r\ncurl.exe https://a.example/2 -H \"X-A: it's two\"\r\n"),
            [r#"POST /1 {"name": "O'Brien"}"#, "GET /2 it's two"],
        ),
        (
            bash,
            format!("#!/bin/bash\ncurl.exe https://a.example/1 \\\n  {json} \\\n  '{{\"a\": 1}}'\ncurl.exe https://a.example/2\n"),
            [r#"POST /1 {"a": 1}"#, "GET /2 "],
        ),
        // The same with no first line that says it.
        (
            bash,
            format!("curl.exe https://a.example/1 \\\n  {json} \\\n  '{{\"a\": 1}}'\ncurl.exe https://a.example/2\n"),
            [r#"POST /1 {"a": 1}"#, "GET /2 "],
        ),
    ];
    // All that is wrong, and not only the first.
    let mut wrong = Vec::new();
    for (files, says, expected) in cases {
        let mut check = |from: &str, read: Result<ReadFiles, String>| {
            let found = read.map(|read| asked(&read.import(&BTreeSet::new())));
            if found.as_ref().is_ok_and(|found| found == &expected) {
                return;
            }
            wrong.push(format!("{from}: {found:?}\n{says}"));
        };
        for name in files {
            check(name, in_a_file(name, &says));
        }
        if files == cmd {
            check("@echo", in_a_file("a.txt", &format!("@echo off\r\n{says}")));
        }
        let pasted = read_commands(&says, None).map_err(|error| error.to_string());
        check(
            "pasted",
            pasted.and_then(|read| read.ok_or_else(|| "not two".into())),
        );
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The key of each command is a secret variable, or it is nowhere.
#[test]
fn no_key_of_a_script_is_written_whatever_its_file_is_called() {
    let ends = ["txt", "sh", "ps1", "bat"];
    for (at, script) in crate::curl::scripts::scripts(61, 60).iter().enumerate() {
        for end in [ends[at % ends.len()], script.end()] {
            let read = in_a_file(&format!("a.{end}"), &script.text);
            let read = read.unwrap_or_else(|error| panic!("{error}\n{}", script.text));
            let import = read.import(&BTreeSet::new());
            let disk = Disk::with(&import, SecretsGo::Nowhere, &NoKeychain);
            let mut shown = disk.files();
            shown.push(("the report".into(), format!("{:?}", import.left_out)));
            for (path, says) in shown {
                for key in &script.keys {
                    let is_there = says.contains(key) || path.contains(key);
                    assert!(!is_there, "{end}, {path}:\n{says}\nOF\n{}", script.text);
                }
            }
        }
    }
}

/// What a file ends in says whose it is, whatever its text looks like.
#[test]
fn a_script_is_of_the_shell_that_its_name_says() {
    for (name, says, expected) in [
        (
            "a.bat",
            "echo it's one\r\ncurl https://a.example/1 -H \"X-A: b\"\r\n",
            "GET /1 b",
        ),
        (
            "a.cmd",
            "echo it's one\r\ncurl https://a.example/1 -H \"X-A: b\"\r\n",
            "GET /1 b",
        ),
        (
            "a.PS1",
            "curl https://a.example/1 -H 'X-A: it''s'\n",
            "GET /1 it's",
        ),
        (
            "a.sh",
            "curl.exe https://a.example/1 -H 'X-A: it'\\''s'\n",
            "GET /1 it's",
        ),
        (
            "a.zsh",
            "curl.exe https://a.example/1 -H 'X-A: it'\\''s'\n",
            "GET /1 it's",
        ),
    ] {
        let read = in_a_file(name, says).map(|read| asked(&read.import(&BTreeSet::new())));
        assert_eq!(read, Ok(vec![expected.to_owned()]), "{name}");
    }
}

#[test]
fn a_literal_segment_that_starts_with_a_colon_is_no_variable() {
    let import =
        commands::read("c", "curl https://a.example/v1/:batch", Whose::Unknown, 1).unwrap();
    let (_, says) = &requests(&import.unwrap())[0];
    assert_eq!(says.url, "/v1/%3Abatch");
    assert!(says.path.is_empty());
}

/// Each program says itself what it is: neither the commands in what an OpenAPI tells people, nor
/// what a YAML would make of a command, change it.
#[test]
fn a_command_and_a_yaml_are_told_from_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let names = |name: &str, says: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, says).unwrap();
        let read = read_files(&[path], &Choices::default()).map_err(|error| error.problem)?;
        let import = read.import(&BTreeSet::new());
        let all = import.collections().into_iter();
        Ok::<_, NotPostman>(all.map(|one| (one.name, one.requests)).collect::<Vec<_>>())
    };
    let openapi = "openapi: 3.1.0
info:
  title: Pets
  description: |
    curl https://a.example/1
    curl https://a.example/2
paths: { /pets: { get: { summary: All } } }
";
    for name in ["api.yaml", "api.txt"] {
        assert_eq!(
            names(name, openapi).unwrap(),
            [("Pets".into(), 1)],
            "{name}"
        );
    }
    let command = "curl -H 'Accept: text/plain' https://a.example/1\n";
    assert_eq!(names("one.txt", command).unwrap(), [("one".into(), 1)]);
    // Its name says that it is a YAML, and it is none that is known.
    let other = "steps:\n  - run: |\n      curl https://a.example/1\n";
    assert_eq!(names("ci.yml", other).unwrap_err(), NotPostman::Neither);
}

/// What a program exports has commands in what it says of a request, and a HAR has what a page of
/// one of those programs was sent: each one is read as what it is.
#[test]
fn what_each_program_has_is_taken_by_no_other() {
    let told = "\ncurl https://a.example/1\ncurl https://a.example/2\n";
    let yaak = serde_json::json!({ "yaakSchema": 4, "resources": {
        "workspaces": [{ "id": "wk_1", "name": "Shop", "description": told }],
        "httpRequests": [],
    }});
    let hoppscotch = serde_json::json!({
        "v": 11, "name": "Shop", "folders": [], "requests": [], "description": told,
    });
    let variables = serde_json::json!([{ "key": "told", "value": told }]);
    let har = serde_json::json!({ "log": { "entries": [{ "request": {
        "method": "POST", "url": "https://a.example/1", "headers": [],
        "postData": { "mimeType": "application/json", "text": yaak.to_string() },
    }, "response": { "content": { "text": hoppscotch.to_string() } } }] } });
    let added = |name: &str, text: &str| {
        let mut found = Files::default();
        let read = found.add(text, Some(Path::new(name)), &Choices::default());
        assert_eq!(read, Ok(()), "{name}\n{text}");
        found
    };
    let kinds = |found: &Files| {
        let postman = found.collections.len() + found.environments.len();
        let others = found.insomnia.len() + found.bruno.len() + found.openapi.len();
        let (yaak, hoppscotch) = (found.yaak.len(), found.hoppscotch.len());
        let ours = [found.recorded.len(), found.requests.len()];
        assert_eq!(postman + others, 0);
        [yaak, hoppscotch, ours[0], ours[1]]
    };
    for (says, is) in [
        (&yaak, [1, 0, 0, 0]),
        (&hoppscotch, [0, 1, 0, 0]),
        (&variables, [0, 1, 0, 0]),
        (&har, [0, 0, 1, 0]),
    ] {
        for text in [says.to_string(), format!("{says:#}")] {
            for name in ["shop.json", "shop.txt", "shop"] {
                assert_eq!(kinds(&added(name, &text)), is, "{name}\n{text}");
            }
        }
    }
    // The commands have lines of their own there.
    let told_in_yaml = "description: |\n  curl https://a.example/1\n  curl https://a.example/2\n";
    for (says, is) in [
        ("yaakSchema: 4\nresources: {}\n", [1, 0, 0, 0]),
        ("v: 11\nname: Shop\nrequests: []\n", [0, 1, 0, 0]),
    ] {
        let text = format!("{says}{told_in_yaml}");
        assert_eq!(kinds(&added("shop.txt", &text)), is, "{text}");
    }
    assert_eq!(kinds(&added("shop.txt", told)), [0, 0, 0, 1]);
}

/// What comes from a browser and from other programs at once: each with its own environment, and
/// what is chosen of one changes nothing of the others.
#[test]
fn a_har_arrives_with_the_files_of_other_programs() {
    let dir = tempfile::tempdir().unwrap();
    let openapi = dir.path().join("api.yaml");
    let says = "openapi: 3.1.0\ninfo: { title: chrome }\nservers: [{ url: 'https://o.example' }]\npaths: { /o: { get: { summary: One } } }\n";
    std::fs::write(&openapi, says).unwrap();
    let files = [fixture("chrome.har"), openapi];
    let Ok(read) = read_files(&files, &Choices::default()) else {
        panic!("one of them is not read");
    };
    assert!(read.described.is_some());
    let none = read.import(&BTreeSet::new());
    assert_eq!(none.collections().len(), 1);
    assert!(read.forgotten(&BTreeSet::new()).is_empty());
    let import = read.import(&at_first(&read));
    assert_eq!(import.collections().len(), 2);
    assert_eq!(import.environments().len(), 2);
    let disk = Disk::of(&import);
    assert_eq!(disk.collections().collections.len(), 2);
}
