//! Requests and folders as files: ADR-002's example (`fixtures/apis`), what a file cannot say,
//! what a folder gives, and that saving changes only what changed.

mod real_folder;

use std::fs;
use std::path::{Path, PathBuf};

use spelaion_files::FileOf;
use spelaionapi_core::collections::{
    ApiKeyPlace, Auth, Body, Capture, CaptureFrom, Collections, CollectionsFolder, Content,
    Defaults, Edited, Folder, FolderDefaults, GraphQl, GraphQlDocument, InvalidRequest, Origin,
    Part, Request, RequestProblem, ResolveError, Row, SaveError, Times, TreeItem, described,
};
use spelaionapi_core::folders::Folders;
use spelaionapi_core::{FileProblem, ProblemReason};

/// A `.spelaion/` of its own for each test.
struct Team {
    dir: tempfile::TempDir,
}

impl Team {
    fn empty() -> Self {
        let dir = real_folder::real_folder();
        Self { dir }
    }

    /// With ADR-002's example.
    fn example() -> Self {
        let team = Self::empty();
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/apis");
        for file in [
            "shop/_folder.toml",
            "shop/orders/search.toml",
            "shop/orders/create.toml",
            "shop/orders/import.toml",
            "shop/orders/import.body.json",
        ] {
            // Whatever git wrote.
            let text = fs::read_to_string(from.join(file)).unwrap();
            team.write(file, &text.replace("\r\n", "\n"));
        }
        team
    }

    fn path(&self, file: &str) -> PathBuf {
        self.dir.path().join("apis").join(file)
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path(file)).unwrap()
    }

    fn folder(&self) -> CollectionsFolder {
        CollectionsFolder::new(self.dir.path(), FileOf::Team)
    }

    fn load(&self) -> Collections {
        self.folder().load()
    }

    fn request(&self, id: &str) -> Request {
        let all = self.load();
        all.request(id).unwrap().content.clone().unwrap()
    }

    /// Changes a request as a person would: reads it, changes it, saves it.
    fn change(&self, id: &str, change: impl FnOnce(&mut Request)) -> Result<(), SaveError> {
        let was = self.request(id);
        let mut now = was.clone();
        change(&mut now);
        self.folder().save_request(id, Some(&was), &now)
    }
}

/// The problem of a request with this text, in the collection `c`.
fn problem_of(text: &str) -> Option<FileProblem> {
    let team = Team::empty();
    team.write("c/r.toml", text);
    let all = team.load();
    all.request("c/r").unwrap().content.clone().err()
}

fn folder_problem_of(text: &str) -> Option<FileProblem> {
    let team = Team::empty();
    team.write("c/_folder.toml", text);
    match &team.load().collections[0].defaults {
        Defaults::Broken(problem) => Some(problem.clone()),
        Defaults::Loaded { .. } => None,
        Defaults::None => panic!("it was not read"),
    }
}

/// The lines of `new` that are not in `old`, and the ones of `old` that are not in `new`.
fn diff(old: &str, new: &str) -> (Vec<String>, Vec<String>) {
    let without = |a: &str, b: &str| -> Vec<String> {
        let mut left: Vec<&str> = b.lines().collect();
        a.lines()
            .filter(|line| match left.iter().position(|other| other == line) {
                Some(at) => {
                    left.remove(at);
                    false
                }
                None => true,
            })
            .map(str::to_owned)
            .collect()
    };
    (without(old, new), without(new, old))
}

fn names(folders: &[Folder]) -> Vec<&str> {
    folders.iter().map(Folder::name).collect()
}

const GET: &str = "schema_version = 1\nmethod = \"GET\"\nurl = \"https://a.example\"\n";

/// One of each place of an answer.
const CAPTURES: &str = r#"
[capture]
# For every request after this one.
api_token = { on = "json", at = "$.token", secret = true }
session = { on = "cookie", at = "sid", secret = true, description = "The old API's." }
order_id = { on = "json", at = "$.last_order.id" }
order_ref = { on = "header", at = "Location", matches = "/orders/([0-9]+)$" }
total = { on = "xml", at = "/order/total" }
ticket = { on = "body", matches = "ticket: (.+)" }
status = { on = "status" }
"#;

// Reading.

#[test]
fn the_example_of_the_decision_loads_whole() {
    let all = Team::example().load();
    assert!(all.problems.is_empty(), "{:?}", all.problems);
    assert_eq!(names(&all.collections), ["Shop"]);
    let shop = &all.collections[0];
    let Defaults::Loaded { says, .. } = &shop.defaults else {
        panic!("{:?}", shop.defaults)
    };
    assert_eq!(
        **says,
        FolderDefaults {
            name: Some("Shop".into()),
            base_url: Some("{{base_url}}".into()),
            headers: vec![
                Row::new("Accept", "application/json"),
                Row::new("X-Requested-By", "{{api_user}}"),
            ],
            auth: Some(Auth::Bearer {
                token: "{{api_token}}".into()
            }),
            ..FolderDefaults::default()
        }
    );
    let orders = &shop.folders[0];
    assert_eq!(
        (orders.id.as_str(), orders.name()),
        ("shop/orders", "orders")
    );
    let shown: Vec<&str> = orders.requests.iter().map(|r| r.name()).collect();
    assert_eq!(shown, ["Create an order", "Import orders", "Search orders"]);

    let search = all.request("shop/orders/search").unwrap();
    let search = search.content.as_ref().unwrap();
    assert_eq!(search.url, "/customers/{customer}/orders");
    assert_eq!(search.path["customer"], "42");
    assert_eq!(search.options.timeout, Some(30));
    assert_eq!(search.query[0], Row::new("status", "open"));
    assert_eq!(search.query[1], Row::new("status", "paid"));
    assert!(!search.query[2].enabled);
    assert_eq!(search.query[3].value, None);

    let create = all.request("shop/orders/create").unwrap();
    let text = "{\n  \"customer\": 42,\n  \"requested_by\": \"{{api_user}}\"\n}\n";
    assert_eq!(
        create.content.as_ref().unwrap().body,
        Some(Body::Json(Content::Text {
            text: text.into(),
            variables: true
        }))
    );
    let import = all.request("shop/orders/import").unwrap();
    assert_eq!(
        import.content.as_ref().unwrap().body,
        Some(Body::Json(Content::File {
            file: "import.body.json".into()
        }))
    );
}

#[test]
fn a_file_that_does_not_load_is_there_beside_the_rest() {
    let team = Team::example();
    team.write(
        "shop/orders/search.toml",
        "schema_version = 1\nmethod = GET\n",
    );
    let all = team.load();
    let search = all.request("shop/orders/search").unwrap();
    let problem = search.content.as_ref().unwrap_err();
    assert_eq!(problem.line, Some(2));
    assert_eq!(*problem.reason, ProblemReason::Syntax);
    assert_eq!(search.name(), "search");
    assert!(all.request("shop/orders/create").unwrap().content.is_ok());
}

#[test]
fn only_requests_and_folders_are_read() {
    let team = Team::empty();
    for file in [
        "c/r.toml",
        "c/_other.toml",
        "c/_drafts/x.toml",
        "c/.hidden.toml",
        "c/.git/x.toml",
        "c/r.body.json",
        "c/notes.md",
        "c/_folder.json",
    ] {
        team.write(file, GET);
    }
    let all = team.load();
    assert!(all.problems.is_empty(), "{:?}", all.problems);
    let c = &all.collections[0];
    assert_eq!(c.requests.len(), 1);
    assert_eq!(c.requests[0].id, "c/r");
    assert!(c.folders.is_empty());
    assert!(matches!(c.defaults, Defaults::None));
}

#[test]
fn with_no_folder_there_are_no_requests_and_no_problem() {
    let all = Team::empty().load();
    assert!(all.collections.is_empty() && all.problems.is_empty());
}

#[test]
fn what_is_outside_a_collection_is_a_problem() {
    let team = Team::empty();
    team.write("r.toml", GET);
    team.write("_folder.toml", "schema_version = 1\n");
    let all = team.load();
    let files: Vec<_> = all.problems.iter().map(|p| p.file.clone()).collect();
    assert_eq!(files, [team.path("_folder.toml"), team.path("r.toml")]);
    for problem in &all.problems {
        let ProblemReason::Request(invalid) = problem.reason.as_ref() else {
            panic!("{problem}")
        };
        assert_eq!(invalid.problem, RequestProblem::NotInCollection);
    }
}

#[test]
fn the_tree_is_in_alphabetical_order_of_what_people_see() {
    let team = Team::empty();
    let named = |name: &str| format!("name = \"{name}\"\n{GET}");
    team.write("c/3.toml", &named("alpha"));
    team.write("c/1.toml", &named("Zulu"));
    team.write("c/2.toml", &named("Beta"));
    team.write("c/B/r.toml", GET);
    team.write("c/a/r.toml", GET);
    let all = team.load();
    let c = &all.collections[0];
    let shown: Vec<&str> = c.requests.iter().map(|r| r.name()).collect();
    assert_eq!(shown, ["alpha", "Beta", "Zulu"]);
    assert_eq!(names(&c.folders), ["a", "B"]);
}

#[test]
fn the_names_spelaionssh_reads_are_refused_in_any_case() {
    for name in ["agents", "Tools"] {
        let team = Team::empty();
        team.write(&format!("c/{name}.toml"), GET);
        let all = team.load();
        let problem = all.collections[0].requests[0].content.clone().unwrap_err();
        assert!(
            matches!(problem.reason.as_ref(), ProblemReason::Request(invalid)
                if invalid.problem == RequestProblem::ReservedFile),
            "{problem}"
        );
        let id = format!("c/{name}2/{name}");
        let new = Request::new("GET", "https://a.example");
        let error = team.folder().save_request(&id, None, &new).unwrap_err();
        assert!(matches!(error, SaveError::Invalid(_)), "{error}");
    }
}

#[test]
fn the_version_is_checked_first() {
    let newer = "schema_version = 2\nmethod = \"GET\"\nurl = \"/\"\nanything = 1\n";
    let problem = problem_of(newer).unwrap();
    assert_eq!(
        *problem.reason,
        ProblemReason::NewerVersion { found: 2, reads: 1 }
    );
    assert_eq!(problem.line, Some(1));
    let missing = problem_of("method = \"GET\"\nurl = \"/\"\n").unwrap();
    assert_eq!(
        *missing.reason,
        ProblemReason::MissingSchemaVersion { expected: 1 }
    );
    let wrong = folder_problem_of("schema_version = 0\n").unwrap();
    assert_eq!(
        *wrong.reason,
        ProblemReason::WrongSchemaVersion {
            expected: 1,
            found: 0
        }
    );
}

/// What each request with a wrong value says, and in which line.
#[test]
fn what_a_request_cannot_say_has_its_place_and_its_line() {
    use RequestProblem as P;
    let (value, file) = ("value", "file");
    let head = "schema_version = 1\n";
    let get = "method = \"GET\"\n";
    let url = "url = \"/x\"\n";
    let both = P::Both {
        first: value,
        second: file,
    };
    let neither = P::Neither {
        first: value,
        second: file,
    };
    for (text, field, problem, line) in [
        (
            format!("method = \"{{{{m}}}}\"\n{url}"),
            "method",
            P::NotMethod,
            2,
        ),
        (format!("method = \"\"\n{url}"), "method", P::NotMethod, 2),
        (format!("{get}url = \"x/y\""), "url", P::NotAddress, 3),
        (format!("{get}url = \"\""), "url", P::NotAddress, 3),
        (format!("{get}url = \"ftp://a\""), "url", P::NotAddress, 3),
        (
            format!("{get}url = \"https:///x\""),
            "url",
            P::NotAddress,
            3,
        ),
        (format!("{get}url = \"/x?a=1\""), "url", P::QueryInUrl, 3),
        (
            format!("{get}url = \"https://a/#b\""),
            "url",
            P::QueryInUrl,
            3,
        ),
        (
            format!("{get}url = \"https://{{{{u}}}}:x@a/\""),
            "url",
            P::CredentialsInUrl,
            3,
        ),
        (
            format!("{get}url = \"{{{{s}}}}://u@a/\""),
            "url",
            P::CredentialsInUrl,
            3,
        ),
        (format!("{get}url = \"/a/{{b\""), "url", P::Braces, 3),
        (format!("{get}url = \"/a/b}}\""), "url", P::Braces, 3),
        (
            format!("{get}url = \"/a/{{{{ b }}}}\""),
            "url",
            P::Braces,
            3,
        ),
        (
            format!("{get}url = \"https://{{b}}/x\"\npath.b = \"1\""),
            "url",
            P::Braces,
            3,
        ),
        (
            format!("{get}url = \"/a/{{b}}\""),
            "url",
            P::NoPathValue { name: "b".into() },
            3,
        ),
        (
            format!("{get}{url}[path]\n# why\nb = \"1\""),
            "path.b",
            P::UnusedPathValue { name: "b".into() },
            6,
        ),
        (
            format!("{get}{url}query = [\n  {{ name = \"a\" }},\n  {{ name = \"\" }},\n]"),
            "query[2].name",
            P::EmptyName,
            6,
        ),
        (
            format!("{get}{url}query = [{{ name = \"{{{{a}}}}\" }}]"),
            "query[1].name",
            P::VariableInName,
            4,
        ),
        (
            format!("{get}{url}headers = [\n  {{ name = \"a b\", value = \"\" }},\n]"),
            "headers[1].name",
            P::NotHeaderName,
            5,
        ),
        (
            format!("{get}{url}headers = [\n  {{ name = \"a\" }},\n]"),
            "headers[1]",
            P::NoValue,
            5,
        ),
        (
            format!(
                "{get}{url}[[headers]]\nname = \"a\"\nvalue = \"\"\n[[headers]]\nname = \"b:\""
            ),
            "headers[2].name",
            P::NotHeaderName,
            8,
        ),
        (
            format!(
                "{get}{url}[auth]\ntype = \"api_key\"\nname = \"k k\"\nin = \"header\"\nvalue = \"{{{{a}}}}\""
            ),
            "auth.name",
            P::NotHeaderName,
            6,
        ),
        (
            format!("{get}{url}[body]\ntype = \"graphql\"\noperation = \"A\""),
            "body",
            P::Neither {
                first: "query",
                second: "file",
            },
            4,
        ),
        (
            format!("{get}{url}[body]\ntype = \"graphql\"\nquery = \"\"\nfile = \"a\""),
            "body.file",
            P::Both {
                first: "query",
                second: "file",
            },
            7,
        ),
        (
            format!(
                "{get}{url}[body]\ntype = \"graphql\"\nquery = \"\"\noperation = \"{{{{a}}}}\""
            ),
            "body.operation",
            P::VariableInName,
            7,
        ),
        (
            format!("{get}{url}[body]\ntype = \"graphql\"\nquery = \"\"\noperation = \"\""),
            "body.operation",
            P::EmptyName,
            7,
        ),
        (
            format!("{get}{url}[body]\ntype = \"json\""),
            "body",
            P::Neither {
                first: "text",
                second: file,
            },
            4,
        ),
        (
            format!("{get}{url}[body]\ntype = \"json\"\ntext = \"\"\nfile = \"a\""),
            "body.file",
            P::Both {
                first: "text",
                second: file,
            },
            7,
        ),
        (
            format!("{get}{url}[body]\ntype = \"form\"\nfields = [{{ name = \"a\" }}]"),
            "body.fields[1]",
            P::NoValue,
            6,
        ),
        (
            format!(
                "{get}{url}[body]\ntype = \"multipart\"\nparts = [\n{{ name = \"a\", value = \"\", file = \"b\" }}]"
            ),
            "body.parts[1].file",
            both,
            7,
        ),
        (
            format!("{get}{url}[body]\ntype = \"multipart\"\nparts = [\n{{ name = \"a\" }}]"),
            "body.parts[1]",
            neither,
            7,
        ),
        (
            format!("{get}{url}[body]\ntype = \"file\"\nfile = \"x/Agents.toml\""),
            "body.file",
            P::ReservedFile,
            6,
        ),
        (
            format!("{get}{url}[options]\ntimeout = 0"),
            "options.timeout",
            P::NoTime,
            5,
        ),
        (
            format!("{get}{url}[capture]\n\"a b\" = {{ on = \"status\" }}"),
            "capture.a b",
            P::NotVariableName,
            5,
        ),
        (
            format!("{get}{url}[capture]\na = {{ on = \"json\", at = \"$.\" }}"),
            "capture.a.at",
            P::NotPath,
            5,
        ),
        (
            format!(
                "{get}{url}[capture]\na = {{ on = \"xml\", at = \"//a[ends-with(@b, 'c')]\" }}"
            ),
            "capture.a.at",
            P::NoSuchFunction,
            5,
        ),
        (
            format!("{get}{url}[capture]\na = {{ on = \"xml\", at = \"//{{{{b}}}}\" }}"),
            "capture.a.at",
            P::VariableInCapture,
            5,
        ),
        (
            format!("{get}{url}[capture]\na = {{ on = \"header\", at = \"{{{{b}}}}\" }}"),
            "capture.a.at",
            P::VariableInCapture,
            5,
        ),
        (
            format!("{get}{url}[capture]\na = {{ on = \"header\", at = \"X-Id:\" }}"),
            "capture.a.at",
            P::NotHeaderName,
            5,
        ),
        (
            format!("{get}{url}[capture]\na = {{ on = \"cookie\", at = \"\" }}"),
            "capture.a.at",
            P::NotCookieName,
            5,
        ),
        (
            format!("{get}{url}[capture.a]\non = \"body\"\nmatches = \"(\""),
            "capture.a.matches",
            P::NotPattern,
            6,
        ),
        // It would go back on what it read, without end.
        (
            format!("{get}{url}[capture.a]\non = \"body\"\nmatches = '(a)\\1'"),
            "capture.a.matches",
            P::NotPattern,
            6,
        ),
        (
            format!("{get}{url}[capture.a]\non = \"body\"\nmatches = '\\w{{500}}{{500}}'"),
            "capture.a.matches",
            P::NotPattern,
            6,
        ),
        (
            format!("{get}{url}[capture.a]\non = \"body\"\nmatches = \"[{{{{b}}}}]\""),
            "capture.a.matches",
            P::VariableInCapture,
            6,
        ),
    ] {
        let text = format!("{head}{text}");
        let found = problem_of(&text).unwrap_or_else(|| panic!("it loads:\n{text}"));
        let field = field.to_owned();
        assert_eq!(
            *found.reason,
            ProblemReason::Request(InvalidRequest { field, problem }),
            "{text}"
        );
        assert_eq!(found.line, Some(line), "{found}\n{text}");
    }
}

#[test]
fn a_field_of_another_type_is_an_unknown_one_and_a_missing_one_is_named() {
    let unknown = |field: &str| ProblemReason::UnknownField {
        field: field.into(),
    };
    let missing = |field: &str| ProblemReason::MissingField {
        field: field.into(),
    };
    for (text, reason, line) in [
        ("header = []\n", unknown("header"), 4),
        ("query = [\n{ nam = \"a\" }]\n", unknown("nam"), 5),
        (
            "[auth]\ntype = \"none\"\ntoken = \"{{a}}\"\n",
            unknown("token"),
            6,
        ),
        ("[auth]\ntype = \"bearer\"\n", missing("token"), 4),
        (
            "[auth]\ntype = \"bearer\"\ntokn = \"{{a}}\"\n",
            unknown("tokn"),
            6,
        ),
        ("[auth]\ntoken = \"{{a}}\"\n", missing("type"), 4),
        (
            "[auth]\ntype = \"aws\"\naccess_key = \"{{a}}\"\nsecret_key = \"{{a}}\"\n\
             service = \"s3\"\n",
            missing("region"),
            4,
        ),
        (
            "[auth]\ntype = \"aws\"\naccess_key = \"{{a}}\"\nsecret_key = \"{{a}}\"\n\
             service = \"s3\"\nregion = \"r\"\nprofile = \"work\"\n",
            unknown("profile"),
            10,
        ),
        (
            "[body]\ntype = \"graphql\"\nquery = \"\"\ntext = \"\"\n",
            unknown("text"),
            7,
        ),
        (
            "[body]\ntype = \"json\"\ntext = \"\"\noperation = \"A\"\n",
            unknown("operation"),
            7,
        ),
        (
            "[body]\ntype = \"form\"\ntext = \"a\"\n",
            unknown("text"),
            6,
        ),
        ("[body]\ntype = \"form\"\n", missing("fields"), 4),
        (
            "[body]\ntype = \"json\"\nfile = \"a\"\nvariables = true\n",
            unknown("variables"),
            7,
        ),
        ("[capture]\na = { at = \"$\" }\n", missing("on"), 5),
        ("[capture]\na = { on = \"json\" }\n", missing("at"), 5),
        (
            "[capture]\na = { on = \"status\", at = \"$\" }\n",
            unknown("at"),
            5,
        ),
        (
            "[capture]\na = { on = \"body\", regex = \".\" }\n",
            unknown("regex"),
            5,
        ),
    ] {
        let problem = problem_of(&format!("{GET}{text}")).unwrap();
        assert_eq!(*problem.reason, reason, "{text}");
        assert_eq!(problem.line, Some(line), "{text}");
    }
    let other = problem_of(&format!("{GET}[auth]\ntype = \"oauth2\"\n")).unwrap();
    assert_eq!(
        *other.reason,
        ProblemReason::UnknownValue {
            expected: ["none", "basic", "bearer", "api_key", "aws"]
                .map(String::from)
                .into()
        }
    );
    let other = problem_of(&format!("{GET}[capture]\na = {{ on = \"time_ms\" }}\n")).unwrap();
    assert_eq!(
        *other.reason,
        ProblemReason::UnknownValue {
            expected: ["json", "xml", "header", "cookie", "body", "status"]
                .map(String::from)
                .into()
        }
    );
}

#[test]
fn what_a_request_can_say_loads() {
    for text in [
        "url = \"{{base}}/x\"",
        "url = \"HTTPS://a.example:8443/{{v}}/x\"",
        "url = \"https://[::1]:8080\"",
        "url = \"{{scheme}}://{{host}}/a@b\"",
        "url = \"/{a}/{{b}}/{c.d}\"\npath = { a = \"\", \"c.d\" = \"{{x}}\" }",
        "url = \"/\"\nquery = [{ name = \"a\" }, { name = \"a b\", value = \"{{ no\" }]",
        "url = \"/\"\nheaders = [{ name = \"a\", enabled = false }]",
        "url = \"/\"\nauth = { type = \"basic\", username = \"\", password = \"x{{p}}\" }",
        "url = \"/\"\nbody = { type = \"text\", text = \"{{ $\", variables = false }",
        "url = \"/\"\nbody = { type = \"form\", fields = [] }",
        "url = \"/\"\nbody = { type = \"graphql\", query = \"{ a }\" }",
        "url = \"/\"\nbody = { type = \"graphql\", file = \"a.graphql\", query_variables = \"{ {{\", operation = \"A\", variables = false }",
        "url = \"/\"\nbody = { type = \"multipart\", parts = [{ name = \"a\", file = \"b/../c\", content_type = \"image/png\" }, { name = \"b\", enabled = false }] }",
        "url = \"/\"\n[capture]\n\"a.b-1\" = { on = \"json\", at = \"$['a b'][0]\", matches = \"\", secret = false, description = \"A\" }\nc = { on = \"xml\", at = \"//a/@b\" }",
        "url = \"/\"\ncapture = {}",
    ] {
        let text = format!("schema_version = 1\nmethod = \"QUERY\"\n{text}\n");
        assert_eq!(problem_of(&text), None, "{text}");
    }
}

#[test]
fn a_request_says_what_it_takes_of_its_answer() {
    let team = Team::empty();
    team.write("c/r.toml", &format!("{GET}{CAPTURES}"));
    let secret = |capture| Capture {
        secret: true,
        ..capture
    };
    let expected = [
        (
            "api_token",
            secret(Capture::new(CaptureFrom::Json {
                at: "$.token".into(),
            })),
        ),
        (
            "session",
            Capture {
                description: Some("The old API's.".into()),
                ..secret(Capture::new(CaptureFrom::Cookie { at: "sid".into() }))
            },
        ),
        (
            "order_id",
            Capture::new(CaptureFrom::Json {
                at: "$.last_order.id".into(),
            }),
        ),
        (
            "order_ref",
            Capture {
                matches: Some("/orders/([0-9]+)$".into()),
                ..Capture::new(CaptureFrom::Header {
                    at: "Location".into(),
                })
            },
        ),
        (
            "total",
            Capture::new(CaptureFrom::Xml {
                at: "/order/total".into(),
            }),
        ),
        (
            "ticket",
            Capture {
                matches: Some("ticket: (.+)".into()),
                ..Capture::new(CaptureFrom::Body)
            },
        ),
        ("status", Capture::new(CaptureFrom::Status)),
    ];
    let expected = expected.map(|(name, capture)| (name.to_owned(), capture));
    assert_eq!(team.request("c/r").capture, expected.into());
    // It is the answer of one request: a folder gives none.
    let problem = folder_problem_of(&format!("schema_version = 1\n{CAPTURES}")).unwrap();
    let field = "capture".to_owned();
    assert_eq!(*problem.reason, ProblemReason::UnknownField { field });
}

#[test]
fn the_example_of_the_documentation_loads() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/capture.md");
    let docs = fs::read_to_string(docs).unwrap().replace("\r\n", "\n");
    let (_, example) = docs.split_once("```toml\n").unwrap();
    let (example, _) = example.split_once("```").unwrap();
    let team = Team::empty();
    team.write("shop/login.toml", example);
    let captures = team.request("shop/login").capture;
    let secret: Vec<&str> = captures
        .iter()
        .filter_map(|(name, capture)| capture.secret.then_some(name.as_str()))
        .collect();
    assert_eq!((captures.len(), secret), (7, vec!["api_token", "session"]));
}

#[test]
fn what_a_folder_cannot_say() {
    for (text, field, problem) in [
        ("base_url = \"/v1\"", "base_url", RequestProblem::NotAddress),
        (
            "base_url = \"https://a/{v}\"",
            "base_url",
            RequestProblem::Braces,
        ),
        (
            "base_url = \"https://{{$guid}}.a/v1\"",
            "base_url",
            RequestProblem::MadeUpInServer,
        ),
        (
            "base_url = \"https://a/?k=1\"",
            "base_url",
            RequestProblem::QueryInUrl,
        ),
        (
            "base_url = \"https://a:b@c\"",
            "base_url",
            RequestProblem::CredentialsInUrl,
        ),
        (
            "headers = [{ name = \"\", value = \"\" }]",
            "headers[1].name",
            RequestProblem::NotHeaderName,
        ),
        (
            "options = { connect_timeout = 0 }",
            "options.connect_timeout",
            RequestProblem::NoTime,
        ),
    ] {
        let found = folder_problem_of(&format!("schema_version = 1\n{text}\n")).unwrap();
        let field = field.to_owned();
        assert_eq!(
            *found.reason,
            ProblemReason::Request(InvalidRequest { field, problem })
        );
        assert_eq!(found.line, Some(2));
    }
    // A request's fields are not a folder's.
    let problem = folder_problem_of("schema_version = 1\nquery = []\n").unwrap();
    assert!(matches!(
        *problem.reason,
        ProblemReason::UnknownField { .. }
    ));
}

/// A secret written where none goes, or a line of the file, is never in what is shown.
#[test]
fn no_problem_repeats_what_the_file_says() {
    let secret = "s3cr3t-value";
    for text in [
        format!("[auth]\ntype = \"{secret}\"\n"),
        format!("[auth]\ntype = \"none\"\ntoken = \"{secret}\"\n"),
        format!("[auth]\ntype = \"bearer\"\ntoken = {secret}\n"),
        format!("[options]\ntimeout = \"{secret}\"\n"),
        format!("headers = [{{ name = \"Token: {secret}\", value = \"\" }}]\n"),
        format!("[capture]\na = {{ on = \"{secret}\" }}\n"),
        format!("[capture]\na = {{ on = \"json\", at = \"$.a[?{secret}(@)]\" }}\n"),
        "[capture]\na = { on = \"json\", at = \"$.a[?s3cr3t(@)]\" }\n".to_owned(),
        format!("[capture]\na = {{ on = \"cookie\", at = \"{secret};\" }}\n"),
        format!("[capture]\na = {{ on = \"body\", matches = \"{secret}(\" }}\n"),
        format!("[capture]\na = \"{secret}\"\n"),
    ] {
        let problem = problem_of(&format!("{GET}{text}")).unwrap();
        // The name of a function has no `-`: a part of it says as much.
        assert!(
            !format!("{problem} {problem:?}").contains("s3cr3t"),
            "{problem:?}"
        );
    }
    let url = format!("schema_version = 1\nmethod = \"GET\"\nurl = \"https://u:{secret}@a\"\n");
    let problem = problem_of(&url).unwrap();
    assert!(
        !format!("{problem} {problem:?}").contains(secret),
        "{problem:?}"
    );
}

// What the folders give.

#[test]
fn each_value_says_the_file_it_is_from() {
    let team = Team::example();
    team.write(
        "shop/orders/_folder.toml",
        "schema_version = 1\n[options]\nconnect_timeout = 5\ntimeout = 60\n",
    );
    let all = team.load();
    let create = all.resolve("shop/orders/create").unwrap();
    let request = Some(team.path("shop/orders/create.toml"));
    let shop = Some(team.path("shop/_folder.toml"));
    let orders = Some(team.path("shop/orders/_folder.toml"));

    assert_eq!(Some(create.file.clone()), request);
    let base = create.base_url.unwrap();
    assert_eq!(
        (base.value.as_str(), base.origin.file()),
        ("{{base_url}}", shop.clone())
    );
    let headers: Vec<_> = create
        .headers
        .iter()
        .map(|h| (h.value.name.as_str(), h.origin.file()))
        .collect();
    // `X-Requested-By` is turned off by the request, the folder's too.
    assert_eq!(
        headers,
        [("Accept", shop.clone()), ("Idempotency-Key", request)]
    );
    assert!(matches!(create.auth.value, Auth::Bearer { .. }));
    assert_eq!(create.auth.origin.file(), shop);
    let Origin::Folder(folder) = &create.auth.origin else {
        panic!("{:?}", create.auth.origin)
    };
    assert_eq!(folder.base_url.as_deref(), Some("{{base_url}}"));
    assert_eq!(create.options.connect_timeout.value, Some(5));
    assert_eq!(create.options.connect_timeout.origin.file(), orders);
    assert!(create.options.follow_redirects.value);
    assert_eq!(create.options.follow_redirects.origin, Origin::Default);

    let search = all.resolve("shop/orders/search").unwrap();
    assert_eq!(search.options.timeout.value, Some(30));
    assert_eq!(
        search.options.timeout.origin.file(),
        Some(team.path("shop/orders/search.toml"))
    );
}

#[test]
fn the_nearest_credential_wins_whole_and_none_stops_it() {
    let team = Team::empty();
    team.write(
        "c/_folder.toml",
        "schema_version = 1\nbase_url = \"https://outer\"\nauth = { type = \"basic\", username = \"a\", password = \"{{p}}\" }\n",
    );
    team.write(
        "c/in/_folder.toml",
        "schema_version = 1\nauth = { type = \"bearer\", token = \"{{t}}\" }\n",
    );
    team.write("c/in/r.toml", GET);
    team.write(
        "c/in/open.toml",
        &format!("{GET}auth = {{ type = \"none\" }}\n"),
    );
    let all = team.load();
    let inherited = all.resolve("c/in/r").unwrap();
    assert_eq!(
        inherited.auth.value,
        Auth::Bearer {
            token: "{{t}}".into()
        }
    );
    // The folder with the token has no `base_url`: the token goes where the one above says.
    let Origin::Folder(folder) = inherited.auth.origin else {
        panic!()
    };
    assert_eq!(folder.file, team.path("c/in/_folder.toml"));
    assert_eq!(folder.base_url.as_deref(), Some("https://outer"));
    // A whole url does not use the folder's, and what says so is not lost.
    assert_eq!(inherited.base_url, None);

    let open = all.resolve("c/in/open").unwrap();
    assert_eq!(open.auth.value, Auth::None);
    assert_eq!(open.auth.origin.file(), Some(team.path("c/in/open.toml")));
}

#[test]
fn a_levels_rows_replace_every_inherited_one_of_the_name() {
    let team = Team::empty();
    let folder = |rows: &str| format!("schema_version = 1\nheaders = [{rows}]\n");
    team.write(
        "c/_folder.toml",
        &folder(r#"{ name = "X-A", value = "1" }, { name = "x-a", value = "2" }, { name = "X-B", value = "b" }, { name = "X-C", value = "c" }"#),
    );
    team.write(
        "c/in/_folder.toml",
        &folder(r#"{ name = "X-B", enabled = false }"#),
    );
    team.write(
        "c/in/r.toml",
        &format!(
            r#"{GET}headers = [{{ name = "x-A", value = "3" }}, {{ name = "X-A", value = "4" }}]"#
        ),
    );
    team.write(
        "c/in/back.toml",
        &format!(r#"{GET}headers = [{{ name = "X-B", value = "again" }}]"#),
    );
    let all = team.load();
    let sent = |id: &str| -> Vec<String> {
        let headers = all.resolve(id).unwrap().headers.into_iter();
        headers
            .map(|h| format!("{}={}", h.value.name, h.value.value.unwrap()))
            .collect()
    };
    assert_eq!(sent("c/in/r"), ["X-C=c", "x-A=3", "X-A=4"]);
    assert_eq!(sent("c/in/back"), ["X-A=1", "x-a=2", "X-C=c", "X-B=again"]);
}

#[test]
fn two_credentials_in_one_header_name_both_files() {
    let team = Team::example();
    team.change("shop/orders/create", |request| {
        request
            .headers
            .push(Row::new("authorization", "Basic {{x}}"));
    })
    .unwrap();
    let error = team.load().resolve("shop/orders/create").unwrap_err();
    assert_eq!(
        error,
        ResolveError::TwoCredentials {
            header: team.path("shop/orders/create.toml"),
            auth: team.path("shop/_folder.toml"),
        }
    );
    // Turned off, or with no other credential, there is one at most.
    team.change("shop/orders/create", |request| {
        request.headers.last_mut().unwrap().enabled = false;
    })
    .unwrap();
    assert!(team.load().resolve("shop/orders/create").is_ok());
    team.change("shop/orders/create", |request| {
        request.headers.last_mut().unwrap().enabled = true;
        request.auth = Some(Auth::None);
    })
    .unwrap();
    assert!(team.load().resolve("shop/orders/create").is_ok());
}

#[test]
fn nothing_below_a_folder_that_does_not_load_resolves() {
    let team = Team::example();
    team.write("shop/_folder.toml", "schema_version = 1\nbase_ur = \"\"\n");
    team.write("other/r.toml", GET);
    let all = team.load();
    for id in ["shop/orders/search", "shop/orders/create"] {
        let error = all.resolve(id).unwrap_err();
        assert!(
            matches!(&error, ResolveError::Folder(problem) if problem.line == Some(2)),
            "{error}"
        );
    }
    assert!(all.resolve("other/r").is_ok());
}

#[test]
fn a_request_that_cannot_be_sent_says_why() {
    let team = Team::empty();
    team.write(
        "c/relative.toml",
        "schema_version = 1\nmethod = \"GET\"\nurl = \"/x\"\n",
    );
    team.write("c/broken.toml", "schema_version = 1\n");
    let all = team.load();
    let file = team.path("c/relative.toml");
    assert_eq!(
        all.resolve("c/relative"),
        Err(ResolveError::NoBaseUrl { file })
    );
    assert!(matches!(
        all.resolve("c/broken"),
        Err(ResolveError::Request(_))
    ));
    for id in ["c", "c/none", "none/r", "", "c/relative/x"] {
        let expected = ResolveError::NoRequest { id: id.into() };
        assert_eq!(all.resolve(id), Err(expected));
    }
}

// Saving.

#[test]
fn saving_what_was_read_does_not_touch_the_file() {
    let team = Team::example();
    let ids = [
        "shop/orders/search",
        "shop/orders/create",
        "shop/orders/import",
    ];
    for id in ids {
        let file = format!("{id}.toml");
        let before = team.read(&file);
        let modified = fs::metadata(team.path(&file)).unwrap().modified().unwrap();
        team.change(id, |_| {}).unwrap();
        assert_eq!(team.read(&file), before);
        let after = fs::metadata(team.path(&file)).unwrap().modified().unwrap();
        assert_eq!(after, modified, "{file} was written again");
    }
}

#[test]
fn a_changed_row_is_one_line_of_the_diff() {
    let team = Team::example();
    let file = "shop/orders/search.toml";
    let before = team.read(file);
    team.change("shop/orders/search", |request| {
        request.query[1].value = Some("sent".into());
        request.query[2].enabled = true;
        request.query.insert(1, Row::new("limit", "5"));
        request.options.follow_redirects = Some(false);
    })
    .unwrap();
    let (removed, added) = diff(&before, &team.read(file));
    assert_eq!(
        removed,
        [
            r#"  { name = "status", value = "paid" },"#,
            r#"  { name = "from", value = "2026-01-01", enabled = false, description = "Inclusive" },"#,
        ]
    );
    assert_eq!(
        added,
        [
            r#"  { name = "limit", value = "5" },"#,
            r#"  { name = "status", value = "sent" },"#,
            r#"  { name = "from", value = "2026-01-01", description = "Inclusive" },"#,
            "follow_redirects = false",
        ]
    );
}

#[test]
fn comments_and_order_stay() {
    let team = Team::empty();
    let before = r#"#:schema https://spelaion.dev/schema/api/request.schema.json
# Ours.

url    = "https://a.example"   # the old one
method = 'GET'
schema_version = 1
headers = [ # all of them
  # First.
  { name = "A", value = "1" }, # one
  { value = "2", name = "B" }, # two
  # Before C.
  { name = "C", value = "3", enabled = true }, # three
  # The end.
]

# Who.
[auth]
type = "bearer" # always
token = "{{t}}"

[options]   # slow
timeout = 5
# Last.
"#;
    team.write("c/r.toml", before);
    team.change("c/r", |request| {
        request.url = "https://b.example".into();
        request.headers.remove(1);
        request.headers[1].value = Some("4".into());
        request.headers.push(Row::new("D", "5"));
        request.auth = Some(Auth::ApiKey {
            name: "k".into(),
            value: "{{t}}".into(),
            place: ApiKeyPlace::Header,
        });
        request.name = Some("R".into());
    })
    .unwrap();
    assert_eq!(
        team.read("c/r.toml"),
        r#"#:schema https://spelaion.dev/schema/api/request.schema.json
# Ours.

url    = "https://b.example"   # the old one
method = 'GET'
schema_version = 1
headers = [ # all of them
  # First.
  { name = "A", value = "1" }, # one
  # Before C.
  { name = "C", value = "4", enabled = true }, # three
  { name = "D", value = "5" },
  # The end.
]
name = "R"

# Who.
[auth]
type = "api_key" # always
name = "k"
value = "{{t}}"
in = "header"

[options]   # slow
timeout = 5
# Last.
"#
    );
}

#[test]
fn each_time_that_a_folder_gives_says_which_one_gives_it() {
    let team = Team::empty();
    let options = |options: &str| format!("schema_version = 1\n[options]\n{options}\n");
    team.write(
        "c/_folder.toml",
        &options("connect_timeout = 5\ntimeout = 60"),
    );
    team.write("c/d/_folder.toml", &options("timeout = 7"));
    team.write("e/r.toml", GET);
    let folder = team.folder();
    let times = |id: &str| {
        let given = folder.given_in(id).unwrap();
        let said = [given.connect_timeout(), given.timeout()];
        said.map(|time| time.map(|time| (time.value, time.origin.file().unwrap())))
    };
    let (outer, inner) = (team.path("c/_folder.toml"), team.path("c/d/_folder.toml"));
    assert_eq!(
        times("c"),
        [Some((5, outer.clone())), Some((60, outer.clone()))]
    );
    assert_eq!(times("c/d"), [Some((5, outer)), Some((7, inner))]);
    assert_eq!(times("e"), [None, None]);
}

#[test]
fn the_times_of_a_tab_change_only_their_own_lines() {
    let team = Team::empty();
    let before = "# Ours.\nmethod = 'GET'\nurl    = \"https://a.example\"   # the old one\nschema_version = 1\n\n[options]   # slow\n# It has to read a tape.\ntimeout = 5     # seconds\nfollow_redirects = false\n# Last.\n";
    team.write("c/r.toml", before);
    let save = |times: Times| {
        let was = team.request("c/r");
        let now = times.over(Edited::of(&was).over(Some(&was)));
        team.folder().save_request("c/r", Some(&was), &now)
    };
    assert_eq!(
        Times::of(&team.request("c/r")),
        Times {
            connect_timeout: None,
            timeout: Some(5)
        }
    );
    save(Times::of(&team.request("c/r"))).unwrap();
    assert_eq!(team.read("c/r.toml"), before);

    save(Times {
        connect_timeout: Some(2),
        timeout: Some(90),
    })
    .unwrap();
    let both = team.read("c/r.toml");
    let (removed, added) = diff(before, &both);
    assert_eq!(removed, ["timeout = 5     # seconds"]);
    assert_eq!(added, ["timeout = 90     # seconds", "connect_timeout = 2"]);

    // Without either, its folder says it: each goes with what is written of it, and no more.
    save(Times::default()).unwrap();
    let neither = team.read("c/r.toml");
    let (removed, added) = diff(before, &neither);
    assert!(added.is_empty(), "{added:?}");
    assert_eq!(
        removed,
        ["# It has to read a tape.", "timeout = 5     # seconds"]
    );

    // Zero is no time, and the file is as it was.
    let refused = save(Times {
        connect_timeout: Some(0),
        timeout: None,
    });
    assert!(matches!(refused, Err(SaveError::Invalid(_))), "{refused:?}");
    assert_eq!(team.read("c/r.toml"), neither);
}

/// Each line of a documentation is one of the file, and of a diff (ADR-015).
#[test]
fn a_documentation_is_written_line_by_line() {
    let team = Team::empty();
    team.write("c/r.toml", &format!("# Ours.\n{GET}"));
    let describe = |text: Option<&str>| {
        let was = team.request("c/r");
        let now = described(was.clone(), text.map(str::to_owned));
        team.folder().save_request("c/r", Some(&was), &now).unwrap();
        team.read("c/r.toml")
    };
    let first = describe(Some("Creates an order.\r\n\r\n| a |\r\n|---|\r\n| 1 |\r\n"));
    let block = "description = '''\nCreates an order.\n\n| a |\n|---|\n| 1 |\n'''\n";
    assert!(
        first.starts_with("# Ours.\n") && first.contains(block),
        "{first}"
    );

    let second = describe(Some("Creates an order.\n\n| a |\n|---|\n| 2 |\n"));
    let (removed, added) = diff(&first, &second);
    assert_eq!(removed, ["| 1 |"]);
    assert_eq!(added, ["| 2 |"]);

    // An empty one is none, unless the file says so: then it stays as it is.
    let none = describe(Some(""));
    assert!(!none.contains("description"), "{none}");
    let empty = format!("description = \"\"\n{GET}");
    team.write("c/r.toml", &empty);
    assert_eq!(describe(None), empty);
}

#[test]
fn a_row_that_moves_or_is_renamed_keeps_its_comment() {
    let team = Team::empty();
    team.write(
        "c/r.toml",
        &format!("{GET}query = [\n  {{ name = \"a\" }}, # A\n  {{ name = \"b\" }}, # B\n  # On C.\n  {{ name = \"c\" }}\n]\n"),
    );
    team.change("c/r", |request| {
        let c = request.query.pop().unwrap();
        request.query.insert(0, c);
    })
    .unwrap();
    team.change("c/r", |request| request.query[2].name = "renamed".into())
        .unwrap();
    assert_eq!(
        team.read("c/r.toml"),
        format!(
            "{GET}query = [\n  # On C.\n  {{ name = \"c\" }},\n  {{ name = \"a\" }}, # A\n  {{ name = \"renamed\" }} # B\n]\n"
        )
    );
}

/// However the rows are written, they say what was saved, and the file still loads.
#[test]
fn rows_written_another_way_are_kept_so() {
    let row = |name: &str| Row::new(name, "1");
    let edits: [fn(&mut Vec<Row>); 7] = [
        |rows| rows.push(Row::new("new", "")),
        |rows| rows.insert(0, Row::new("new", "")),
        |rows| rows.reverse(),
        |rows| {
            rows.remove(0);
        },
        |rows| {
            rows.pop();
        },
        |rows| rows.clear(),
        |rows| {
            rows[1].description = Some("#".into());
            rows[1].enabled = false;
        },
    ];
    for written in [
        r#"headers = [{ name = "a", value = "1" }, { name = "b", value = "1" }, { name = "c", value = "1" }]"#,
        r#"headers = [ {name="a",value="1"},{name="b",value="1"} , {name="c",value="1"}, ]"#,
        "headers = [{ name = \"a\", value = \"1\" }, # a\n{ name = \"b\", value = \"1\" }\n, { name = \"c\", value = \"1\" } # c\n# end\n]",
        "headers = [{ name = \"a\", value = \"1\", enabled = true },\n\t{ name = \"b\", value = \"1\" },{ name = \"c\", value = \"1\" }]",
        "[[headers]]\nname = \"a\"\nvalue = \"1\"\n\n# b\n[[headers]] # b\nname = \"b\"\nvalue = \"1\"\n[[headers]]\nname = \"c\"\nvalue = \"1\"",
        "[[headers]]\nname = \"a\"\nvalue = \"1\"\n[options]\ntimeout = 1\n[[headers]]\nname = \"b\"\nvalue = \"1\"\n[[headers]]\nname = \"c\"\nvalue = \"1\"",
    ] {
        for (n, edit) in edits.iter().enumerate() {
            let team = Team::empty();
            team.write("c/r.toml", &format!("{GET}{written}\n"));
            let mut expected = vec![row("a"), row("b"), row("c")];
            assert_eq!(team.request("c/r").headers, expected);
            edit(&mut expected);
            team.change("c/r", |request| request.headers.clone_from(&expected))
                .unwrap_or_else(|error| panic!("edit {n} of\n{written}\n{error}"));
            assert_eq!(
                team.request("c/r").headers,
                expected,
                "edit {n} of\n{written}"
            );
        }
    }
}

#[test]
fn a_row_on_the_line_of_the_others_goes_there() {
    let team = Team::empty();
    team.write("c/r.toml", &format!("{GET}query = [{{ name = \"a\" }}]\n"));
    team.change("c/r", |request| {
        request.query[0].value = Some("1".into());
        request.query.push(Row::new("b", "2"));
    })
    .unwrap();
    assert_eq!(
        team.read("c/r.toml"),
        format!(
            "{GET}query = [{{ name = \"a\", value = \"1\" }}, {{ name = \"b\", value = \"2\" }}]\n"
        )
    );
}

#[test]
fn what_need_not_be_written_stays_when_it_is() {
    let team = Team::empty();
    let text = format!(
        "{GET}headers = [] # none\nquery = [\n  # none yet\n]\n\n[path]\n\n[body]\ntype = \"json\"\ntext = \"1\"\nvariables = true\n\n[options]\n"
    );
    team.write("c/r.toml", &text);
    team.change("c/r", |request| request.method = "PUT".into())
        .unwrap();
    assert_eq!(team.read("c/r.toml"), text.replace("GET", "PUT"));
    team.change("c/r", |request| request.query.push(Row::new("a", "b")))
        .unwrap();
    let expected = "query = [\n  { name = \"a\", value = \"b\" },\n  # none yet\n]\n";
    assert!(
        team.read("c/r.toml").contains(expected),
        "{}",
        team.read("c/r.toml")
    );
    // It has no meaning with a file.
    team.change("c/r", |request| {
        request.body = Some(Body::Json(Content::File { file: "a".into() }));
    })
    .unwrap();
    assert!(!team.read("c/r.toml").contains("variables"));
}

#[test]
fn a_capture_is_one_line_and_changes_alone() {
    let team = Team::empty();
    let before = format!("{GET}{CAPTURES}");
    team.write("c/r.toml", &before);
    team.change("c/r", |request| {
        request.capture.get_mut("order_id").unwrap().secret = true;
        let status = Capture::new(CaptureFrom::Status);
        request.capture.insert("again".into(), status);
        request.capture.remove("total");
    })
    .unwrap();
    let (gone, added) = diff(&before, &team.read("c/r.toml"));
    assert_eq!(
        gone,
        [
            r#"order_id = { on = "json", at = "$.last_order.id" }"#,
            r#"total = { on = "xml", at = "/order/total" }"#
        ]
    );
    assert_eq!(
        added,
        [
            r#"order_id = { on = "json", at = "$.last_order.id", secret = true }"#,
            r#"again = { on = "status" }"#
        ]
    );

    // As a new file writes them.
    let request = team.request("c/r");
    team.folder().save_request("c/new", None, &request).unwrap();
    let new = team.read("c/new.toml");
    assert!(
        new.contains("\n[capture]\nagain = { on = \"status\" }\n"),
        "{new}"
    );
    assert_eq!(team.request("c/new"), request);
}

#[test]
fn a_capture_goes_on_saying_that_it_is_no_secret() {
    let team = Team::empty();
    for written in [
        "[capture]\na = { on = \"status\", secret = false }\n",
        "[capture.a]\non = \"status\"\nsecret = false # why\n",
        "[capture]\n",
    ] {
        let text = format!("{GET}{written}");
        team.write("c/r.toml", &text);
        team.change("c/r", |request| request.method = "PUT".into())
            .unwrap();
        assert_eq!(team.read("c/r.toml"), text.replace("GET", "PUT"));
    }
}

#[test]
fn the_first_comment_stays_when_the_first_field_goes() {
    let team = Team::empty();
    team.write(
        "c/r.toml",
        &format!("#:schema x\n\nname = \"R\"\n# Version.\n{GET}"),
    );
    team.change("c/r", |request| request.name = None).unwrap();
    assert_eq!(
        team.read("c/r.toml"),
        format!("#:schema x\n\n# Version.\n{GET}")
    );
}

#[test]
fn a_file_git_wrote_with_crlf_stays_so_and_its_body_has_lf() {
    let team = Team::example();
    let id = "shop/orders/create";
    let file = "shop/orders/create.toml";
    let crlf = team.read(file).replace('\n', "\r\n");
    team.write(file, &crlf);
    let Some(Body::Json(Content::Text { text, .. })) = team.request(id).body else {
        panic!()
    };
    assert!(text.contains('\n') && !text.contains('\r'));
    team.change(id, |_| {}).unwrap();
    assert_eq!(team.read(file), crlf);
    team.change(id, |request| {
        request.name = Some("Create".into());
        // As a page's text field may give it.
        request.body = Some(Body::Json(Content::Text {
            text: "[\r\n  1\r\n]\r\n".into(),
            variables: true,
        }));
    })
    .unwrap();
    let saved = team.read(file);
    assert_eq!(saved.matches('\n').count(), saved.matches("\r\n").count());
    assert!(
        saved.contains("text = '''\r\n[\r\n  1\r\n]\r\n'''\r\n"),
        "{saved}"
    );
    let Some(Body::Json(Content::Text { text, .. })) = team.request(id).body else {
        panic!()
    };
    assert_eq!(text, "[\n  1\n]\n");
}

#[test]
fn a_new_request_is_written_as_the_decision_writes_them() {
    let team = Team::example();
    let create = team.request("shop/orders/create");
    team.folder()
        .save_request("shop/orders/create 2", None, &create)
        .unwrap();
    let comment = "  # Not sent, and neither is the folder's.\n";
    assert_eq!(
        team.read("shop/orders/create 2.toml"),
        team.read("shop/orders/create.toml").replace(comment, "")
    );
    let search = team.request("shop/orders/search");
    team.folder()
        .save_request("shop/new/deep/search", None, &search)
        .unwrap();
    assert_eq!(
        team.read("shop/new/deep/search.toml"),
        team.read("shop/orders/search.toml")
    );
    let folder = FolderDefaults {
        name: Some("New".into()),
        ..FolderDefaults::default()
    };
    team.folder()
        .save_folder("shop/new", None, &folder)
        .unwrap();
    assert_eq!(
        team.read("shop/new/_folder.toml"),
        "schema_version = 1\nname = \"New\"\n"
    );
}

#[test]
fn a_graphql_body_is_written_as_somebody_would() {
    let team = Team::empty();
    let mut asked = Request::new("POST", "https://a.example/graphql");
    asked.body = Some(Body::Graphql(GraphQl {
        document: GraphQlDocument::Query {
            query: "query Order($id: ID!) {\n  order(id: $id) { total }\n}\n".into(),
        },
        query_variables: Some("{\n  \"id\": \"{{order}}\"\n}\n".into()),
        operation: Some("Order".into()),
        variables: true,
    }));
    team.folder().save_request("c/r", None, &asked).unwrap();
    let text = team.read("c/r.toml");
    let body = "[body]\ntype = \"graphql\"\nquery = '''\nquery Order($id: ID!) {\n  order(id: $id) { total }\n}\n'''\n\
                query_variables = '''\n{\n  \"id\": \"{{order}}\"\n}\n'''\noperation = \"Order\"\n";
    assert!(text.ends_with(body), "{text}");
    assert_eq!(team.request("c/r"), asked);
    // In a file, the rest stays as it is.
    team.change("c/r", |request| {
        let Some(Body::Graphql(says)) = &mut request.body else {
            panic!("{request:?}");
        };
        says.document = GraphQlDocument::File {
            file: "order.graphql".into(),
        };
    })
    .unwrap();
    let text = team.read("c/r.toml");
    assert!(!text.contains("query Order"), "{text}");
    assert!(text.contains("file = \"order.graphql\"\n"), "{text}");
    assert!(text.contains("query_variables = '''\n{\n"), "{text}");
}

/// Every body and every text, however hard to quote, reads back as it was.
#[test]
fn every_text_reads_back() {
    let texts = [
        "",
        " ",
        "a",
        "\n",
        "\n\na\n",
        "a\n'''\nb",
        "a\n''",
        "'''\n\"\"\"",
        "\"\"\"\n\\",
        "\ttab\n\u{1}\u{7f}",
        "á€😀\n",
        "ends in \\",
        "a\\\nb",
        "# [x]\ny = 1\n",
    ];
    let team = Team::empty();
    let mut was = None;
    for text in texts {
        let mut now = Request::new("POST", "https://a.example");
        now.description = Some(text.into());
        now.query = vec![Row::new(format!("a{text}"), text)];
        now.headers = vec![Row::new("A", text)];
        for body in [
            Body::Json(Content::Text {
                text: text.into(),
                variables: true,
            }),
            Body::Text(Content::Text {
                text: text.into(),
                variables: false,
            }),
            Body::Graphql(GraphQl {
                document: GraphQlDocument::Query { query: text.into() },
                query_variables: Some(text.into()),
                operation: Some("A".into()),
                variables: false,
            }),
            Body::Form {
                fields: vec![Row::new("a", text)],
            },
            Body::Multipart {
                parts: vec![Part {
                    name: "p".into(),
                    value: Some(text.into()),
                    file: None,
                    content_type: Some("text/plain".into()),
                    enabled: true,
                    description: Some(text.into()),
                }],
            },
        ] {
            now.body = Some(body);
            team.folder()
                .save_request("c/r", was.as_ref(), &now)
                .unwrap_or_else(|error| panic!("{text:?}: {error}"));
            assert_eq!(team.request("c/r"), now, "{text:?}");
            was = Some(now.clone());
        }
    }
}

#[test]
fn a_folder_is_saved_like_a_request() {
    let team = Team::example();
    let before = team.read("shop/_folder.toml");
    let Defaults::Loaded { says: was, .. } = team.load().collections[0].defaults.clone() else {
        panic!()
    };
    let mut now = was.clone();
    now.base_url = Some("https://api.shop.example".into());
    now.headers[1].value = Some("me".into());
    team.folder().save_folder("shop", Some(&was), &now).unwrap();
    let (removed, added) = diff(&before, &team.read("shop/_folder.toml"));
    assert_eq!((removed.len(), added.len()), (2, 2));
    now.base_url = Some("/v2".into());
    let error = team.folder().save_folder("shop", Some(&was), &now);
    assert!(matches!(error, Err(SaveError::Invalid(_))));
}

#[test]
fn a_file_that_does_not_load_is_never_rewritten() {
    let request = Request::new("GET", "https://a.example");
    for text in [
        GET.replace("= 1", "= 2"),
        format!("{GET}unknown = 1\n"),
        "not toml".to_owned(),
        String::new(),
    ] {
        let team = Team::empty();
        team.write("c/r.toml", &text);
        let error = team.folder().save_request("c/r", Some(&request), &request);
        assert!(matches!(error, Err(SaveError::DoesNotLoad(_))), "{error:?}");
        assert_eq!(team.read("c/r.toml"), text);
        // Nor as a new one.
        let error = team.folder().save_request("c/r", None, &request);
        assert!(matches!(error, Err(SaveError::Exists { .. })), "{error:?}");
        assert_eq!(team.read("c/r.toml"), text);
    }
}

#[test]
fn a_file_changed_since_it_was_read_is_not_overwritten() {
    let team = Team::example();
    let id = "shop/orders/search";
    let was = team.request(id);
    let mut now = was.clone();
    now.method = "POST".into();
    // Someone else's change arrives in between.
    team.change(id, |request| request.options.timeout = Some(5))
        .unwrap();
    let theirs = team.read("shop/orders/search.toml");
    let error = team.folder().save_request(id, Some(&was), &now);
    assert!(matches!(error, Err(SaveError::Changed { .. })), "{error:?}");
    assert_eq!(team.read("shop/orders/search.toml"), theirs);
    fs::remove_file(team.path("shop/orders/search.toml")).unwrap();
    let error = team.folder().save_request(id, Some(&was), &now);
    assert!(matches!(error, Err(SaveError::Changed { .. })), "{error:?}");
    assert!(!team.path("shop/orders/search.toml").exists());
}

#[test]
fn an_invalid_request_is_not_saved() {
    let team = Team::example();
    let before = team.read("shop/orders/create.toml");
    let changes: [fn(&mut Request); 3] = [
        |request| request.method = "{{method}}".into(),
        |request| request.url = "/x?y".into(),
        |request| request.headers.push(Row::new("A\r\nB", "")),
    ];
    for change in changes {
        let error = team.change("shop/orders/create", change).unwrap_err();
        assert!(matches!(error, SaveError::Invalid(_)), "{error}");
    }
    assert_eq!(team.read("shop/orders/create.toml"), before);
}

#[test]
fn a_new_file_has_a_name_every_system_can_have_and_is_in_a_collection() {
    let team = Team::empty();
    let request = Request::new("GET", "https://a.example");
    let long = "x".repeat(201);
    for name in [
        "",
        ".",
        "..",
        "a:b",
        "a\\b",
        "a?",
        "a*",
        "CON",
        "nul.x",
        "com1",
        "LPT9",
        "a.",
        "a ",
        " a",
        "_a",
        ".a",
        "a\nb",
        "a\u{202e}b",
        &long,
    ] {
        for id in [format!("c/{name}"), format!("{name}/r")] {
            let error = team.folder().save_request(&id, None, &request);
            assert!(
                matches!(error, Err(SaveError::BadName { .. })),
                "{id:?}: {error:?}"
            );
        }
        let error =
            team.folder()
                .save_folder(&format!("c/{name}"), None, &FolderDefaults::default());
        assert!(
            matches!(error, Err(SaveError::BadName { .. })),
            "{name:?}: {error:?}"
        );
    }
    let error = team.folder().save_request("r", None, &request);
    assert!(
        matches!(error, Err(SaveError::NotInCollection)),
        "{error:?}"
    );
    assert!(!team.path("").exists());
    for name in ["añadir pedido", "a.b", "COM10", "console", "日本"] {
        let id = format!("c/{name}");
        team.folder().save_request(&id, None, &request).unwrap();
        assert_eq!(team.request(&id), request);
    }
}

// What a person does with the tree.

fn a_request(id: &str) -> TreeItem {
    TreeItem::Request(id.to_owned())
}

fn a_folder(id: &str) -> TreeItem {
    TreeItem::Folder(id.to_owned())
}

/// Every id, in the tree's order, with what people see. Folders end in `/`.
fn whole(team: &Team) -> Vec<(String, String)> {
    fn add(folder: &Folder, all: &mut Vec<(String, String)>) {
        all.push((format!("{}/", folder.id), folder.name().to_owned()));
        for inner in &folder.folders {
            add(inner, all);
        }
        for request in &folder.requests {
            all.push((request.id.clone(), request.name().to_owned()));
        }
    }
    let mut all = Vec::new();
    for collection in &team.load().collections {
        add(collection, &mut all);
    }
    all
}

fn ids(team: &Team) -> Vec<String> {
    whole(team).into_iter().map(|(id, _)| id).collect()
}

fn body_file(team: &Team, id: &str) -> String {
    match team.request(id).body {
        Some(Body::Json(Content::File { file })) => file,
        other => panic!("{other:?}"),
    }
}

#[test]
fn what_is_made_has_the_name_it_was_given_and_a_file_of_its_own() {
    let team = Team::empty();
    let folder = team.folder();
    let get = Request::new("GET", "https://a.example");
    assert_eq!(folder.create_folder(None, " Tienda ").unwrap(), "tienda");
    assert_eq!(
        folder
            .create_folder(Some("tienda"), "Pedidos: 2026")
            .unwrap(),
        "tienda/pedidos-2026"
    );
    for (name, id) in [
        ("Buscar", "tienda/buscar"),
        ("buscar", "tienda/buscar-2"),
        ("Pedidos 2026", "tienda/pedidos-2026-2"),
        ("Agents", "tienda/agents-2"),
        ("CON", "tienda/con-2"),
        ("../../x", "tienda/x"),
    ] {
        assert_eq!(
            folder.create_request("tienda", name, &get, None).unwrap(),
            id
        );
    }
    let names: Vec<(String, String)> = whole(&team);
    let named = |id: &str| names.iter().find(|(one, _)| one == id).unwrap().1.clone();
    assert_eq!(named("tienda/"), "Tienda");
    assert_eq!(named("tienda/pedidos-2026/"), "Pedidos: 2026");
    assert_eq!(named("tienda/buscar-2"), "buscar");
    // A name the file already says is not written.
    folder
        .create_request("tienda", "plain", &get, None)
        .unwrap();
    assert!(!team.read("tienda/plain.toml").contains("name"));
    for name in ["", "  "] {
        let error = folder.create_folder(None, name);
        assert!(matches!(error, Err(SaveError::NoName)), "{error:?}");
    }
}

#[test]
fn a_new_name_is_the_files_too_unless_somebody_gave_it_another() {
    let team = Team::example();
    let folder = team.folder();
    let before = team.read("shop/orders/search.toml");
    // `search.toml` is called "Search orders".
    let id = folder
        .rename(&a_request("shop/orders/search"), "Find orders")
        .unwrap();
    assert_eq!(id, "shop/orders/search");
    let after = team.read("shop/orders/search.toml");
    assert_eq!(
        diff(&before, &after),
        (
            vec!["name = \"Search orders\"".into()],
            vec!["name = \"Find orders\"".into()]
        )
    );
    let get = Request::new("GET", "https://a.example");
    folder.create_request("shop", "First", &get, None).unwrap();
    let id = folder
        .rename(&a_request("shop/first"), "Second one")
        .unwrap();
    assert_eq!(id, "shop/second-one");
    assert_eq!(team.request(&id).name.as_deref(), Some("Second one"));
    assert!(!team.path("shop/first.toml").exists());

    let id = folder.rename(&a_folder("shop"), "Billing").unwrap();
    assert_eq!(id, "billing");
    assert!(ids(&team).contains(&"billing/orders/search".to_owned()));
    // One with no `_folder.toml` gets it only when its own name does not say it.
    assert_eq!(
        folder.rename(&a_folder("billing/orders"), "sales").unwrap(),
        "billing/sales"
    );
    assert!(!team.path("billing/sales/_folder.toml").exists());
    assert_eq!(
        folder.rename(&a_folder("billing/sales"), "Sales!").unwrap(),
        "billing/sales"
    );
    assert_eq!(
        folder.rename(&a_folder("billing/sales"), "Sales!").unwrap(),
        "billing/sales"
    );
    assert!(
        team.read("billing/sales/_folder.toml")
            .contains("name = \"Sales!\"")
    );
}

#[test]
fn a_copy_has_its_comments_and_a_folders_all_that_is_in_it() {
    let team = Team::example();
    let folder = team.folder();
    let id = folder
        .duplicate(&a_request("shop/orders/create"), "Create (copy)")
        .unwrap();
    assert_eq!(id, "shop/orders/create-copy");
    let (gone, added) = diff(
        &team.read("shop/orders/create.toml"),
        &team.read("shop/orders/create-copy.toml"),
    );
    assert_eq!(gone, ["name = \"Create an order\""]);
    assert_eq!(added, ["name = \"Create (copy)\""]);

    let id = folder.duplicate(&a_folder("shop"), "Shop 2").unwrap();
    assert_eq!(id, "shop-2");
    let all = ids(&team);
    let of = |of: &str| -> Vec<String> {
        let inside = all.iter().filter_map(|id| id.strip_prefix(of));
        inside.map(str::to_owned).collect()
    };
    assert_eq!(of("shop/"), of("shop-2/"));
    assert_eq!(
        team.read("shop-2/orders/import.body.json"),
        team.read("shop/orders/import.body.json")
    );
}

#[test]
fn what_moves_goes_on_naming_its_body_file() {
    let team = Team::example();
    let folder = team.folder();
    folder.create_folder(Some("shop"), "Old").unwrap();
    let id = folder
        .move_to(&a_request("shop/orders/import"), Some("shop/old"))
        .unwrap();
    assert_eq!(id, "shop/old/import");
    assert_eq!(body_file(&team, &id), "../orders/import.body.json");
    // The folder of the file moves, and not the request.
    let id = folder
        .move_to(&a_folder("shop/orders"), Some("shop/old"))
        .unwrap();
    assert_eq!(id, "shop/old/orders");
    assert_eq!(
        body_file(&team, "shop/old/import"),
        "orders/import.body.json"
    );
    // Both.
    folder
        .move_to(&a_folder("shop/old/orders"), Some("shop"))
        .unwrap();
    folder.rename(&a_folder("shop/orders"), "Sales").unwrap();
    assert_eq!(
        body_file(&team, "shop/old/import"),
        "../sales/import.body.json"
    );
    let id = folder
        .move_to(&a_request("shop/old/import"), Some("shop/sales"))
        .unwrap();
    assert_eq!(body_file(&team, &id), "import.body.json");

    // A team's body file does not leave its collection: nothing moves.
    folder.create_folder(None, "Other").unwrap();
    let before = ids(&team);
    let error = folder.move_to(&a_request(&id), Some("other")).unwrap_err();
    assert!(matches!(error, SaveError::Invalid(_)), "{error}");
    assert_eq!(ids(&team), before);
}

#[test]
fn what_moves_goes_on_naming_the_file_of_its_query() {
    let team = Team::example();
    let folder = team.folder();
    team.write("shop/orders/a.graphql", "{ a }");
    let body = "[body]\ntype = \"graphql\"\nfile = \"orders/a.graphql\"\n";
    team.write("shop/ask.toml", &format!("{GET}{body}"));
    let named = |id: &str| match team.request(id).body {
        Some(Body::Graphql(GraphQl {
            document: GraphQlDocument::File { file },
            ..
        })) => file,
        other => panic!("{other:?}"),
    };
    folder.rename(&a_folder("shop/orders"), "Sales").unwrap();
    assert_eq!(named("shop/ask"), "sales/a.graphql");
    let id = folder
        .move_to(&a_request("shop/ask"), Some("shop/sales"))
        .unwrap();
    assert_eq!(named(&id), "a.graphql");
}

#[test]
fn what_moves_takes_a_name_that_is_free_and_never_goes_inside_itself() {
    let team = Team::example();
    let folder = team.folder();
    team.write("shop/search.toml", GET);
    let id = folder
        .move_to(&a_request("shop/search"), Some("shop/orders"))
        .unwrap();
    assert_eq!(id, "shop/orders/search-2");
    assert_eq!(
        folder
            .move_to(&a_request(&id), Some("shop/orders"))
            .unwrap(),
        id
    );
    for inside in ["shop", "shop/orders"] {
        let error = folder.move_to(&a_folder("shop"), Some(inside)).unwrap_err();
        assert!(matches!(error, SaveError::IntoItself), "{error}");
    }
    let error = folder.move_to(&a_request(&id), None).unwrap_err();
    assert!(matches!(error, SaveError::NotInCollection), "{error}");
    let id = folder.move_to(&a_folder("shop/orders"), None).unwrap();
    assert_eq!(id, "orders");
    // One that does not load moves as it is.
    team.write("orders/broken.toml", "what?");
    let id = folder
        .move_to(&a_request("orders/broken"), Some("shop"))
        .unwrap();
    assert_eq!(team.read(&format!("{id}.toml")), "what?");
    let error = folder.rename(&a_request(&id), "Whole").unwrap_err();
    assert!(matches!(error, SaveError::DoesNotLoad(_)), "{error}");
}

#[test]
fn only_what_is_deleted_goes() {
    let team = Team::example();
    let folder = team.folder();
    folder.delete(&a_request("shop/orders/import")).unwrap();
    assert!(team.path("shop/orders/import.body.json").exists());
    // Again: it is not there, which is what was asked for.
    folder.delete(&a_request("shop/orders/import")).unwrap();
    folder.delete(&a_folder("shop/orders")).unwrap();
    assert_eq!(ids(&team), ["shop/"]);
    for item in [
        a_folder(".."),
        a_folder("shop/.."),
        a_folder(""),
        a_request("shop/../x"),
    ] {
        let error = folder.delete(&item).unwrap_err();
        assert!(
            matches!(error, SaveError::BadName { .. }),
            "{item:?}: {error}"
        );
    }
    assert_eq!(ids(&team), ["shop/"]);
}

/// What a tab that shows all of `request` has.
fn in_a_tab(request: &Request) -> Edited {
    // It tells no value from an empty one only in the query, where they are sent otherwise.
    let some = |value: &Option<String>| Some(value.clone().unwrap_or_default());
    let headers = request.headers.iter().map(|row| Row {
        value: some(&row.value),
        ..row.clone()
    });
    let mut body = request.body.clone();
    match &mut body {
        Some(Body::Form { fields }) => {
            fields
                .iter_mut()
                .for_each(|row| row.value = some(&row.value));
        }
        Some(Body::Multipart { parts }) => {
            for part in parts.iter_mut().filter(|part| part.file.is_none()) {
                part.value = some(&part.value);
            }
        }
        Some(Body::Graphql(says)) => {
            says.query_variables =
                (says.query_variables.take()).filter(|text| !text.trim().is_empty());
        }
        Some(Body::Json(_) | Body::Xml(_) | Body::Text(_) | Body::File { .. }) | None => {}
    }
    Edited {
        method: request.method.clone(),
        url: request.url.clone(),
        query: request.query.clone(),
        path: request.path.clone(),
        headers: headers.collect(),
        auth: request.auth.clone(),
        body,
        follow_redirects: request.options.follow_redirects,
    }
}

#[test]
fn a_tab_that_changed_nothing_makes_the_same_request() {
    let team = Team::example();
    team.write(
        "shop/blank.toml",
        &format!("{GET}[body]\ntype = \"json\"\ntext = \"\"\n"),
    );
    let rows = "[{ name = \"a\", value = \"1\" }, { name = \"b\", enabled = false }]";
    team.write(
        "shop/form.toml",
        &format!("{GET}[body]\ntype = \"form\"\nfields = {rows}\n"),
    );
    team.write(
        "shop/parts.toml",
        &format!("{GET}[body]\ntype = \"multipart\"\nparts = {rows}\n"),
    );
    let graphql = "type = \"graphql\"\nquery_variables = \"{}\"";
    team.write(
        "shop/query.toml",
        &format!("{GET}[body]\n{graphql}\nquery = \"{{ a }}\"\n"),
    );
    team.write(
        "shop/query_file.toml",
        &format!("{GET}[body]\n{graphql}\nfile = \"a.graphql\"\noperation = \"A\"\n"),
    );
    team.write(
        "shop/query_blank.toml",
        &format!("{GET}[body]\ntype = \"graphql\"\nquery = \"{{ a }}\"\nquery_variables = \"\"\n"),
    );
    for id in [
        "shop/orders/search",
        "shop/orders/create",
        "shop/orders/import",
        "shop/blank",
        "shop/form",
        "shop/parts",
        "shop/query",
        "shop/query_file",
        "shop/query_blank",
    ] {
        let was = team.request(id);
        assert!(in_a_tab(&was).over(Some(&was)) == was, "{id}");
    }
}

#[test]
fn a_tab_changes_one_line_and_keeps_what_it_does_not_show() {
    let team = Team::example();
    let id = "shop/orders/search";
    let before = team.read("shop/orders/search.toml");
    let was = team.request(id);
    let mut edited = in_a_tab(&was);
    edited.query[1].value = Some("sent".into());
    let now = edited.over(Some(&was));
    assert_eq!(
        (&now.description, &now.options),
        (&was.description, &was.options)
    );
    team.folder().save_request(id, Some(&was), &now).unwrap();
    let (gone, added) = diff(&before, &team.read("shop/orders/search.toml"));
    assert_eq!((gone.len(), added.len()), (1, 1), "{gone:?} {added:?}");

    // A body with nothing written is none.
    let text = |text: &str| {
        let (text, variables) = (text.to_owned(), true);
        Some(Body::Xml(Content::Text { text, variables }))
    };
    let mut edited = in_a_tab(&was);
    edited.body = text("");
    assert_eq!(edited.clone().over(None).body, None);
    edited.body = text("<a/>");
    assert!(edited.clone().over(None).body.is_some());
    let file = String::new();
    for nothing in [
        Body::Form { fields: vec![] },
        Body::Multipart { parts: vec![] },
        Body::Json(Content::File { file: file.clone() }),
        Body::File { file },
    ] {
        edited.body = Some(nothing);
        assert_eq!(edited.clone().over(None).body, None);
    }
}

#[test]
fn the_authentication_of_a_tab_is_saved_and_a_secret_typed_in_it_is_not() {
    let team = Team::example();
    let id = "shop/orders/search";
    let was = team.request(id);
    let before = team.read("shop/orders/search.toml");
    let save = |auth| {
        let mut edited = in_a_tab(&was);
        edited.auth = auth;
        let now = edited.over(Some(&was));
        team.folder().save_request(id, Some(&was), &now)
    };
    let key = |value: &str| Auth::ApiKey {
        name: "k".into(),
        value: value.into(),
        place: ApiKeyPlace::Query,
    };
    for typed in [
        Auth::Bearer {
            token: "hunter2".into(),
        },
        Auth::Basic {
            username: "ana".into(),
            password: "hunter2".into(),
        },
        key("hunter2"),
    ] {
        let told = save(Some(typed)).unwrap_err();
        assert!(matches!(told, SaveError::Invalid(_)), "{told}");
        assert!(!told.to_string().contains("hunter2"), "{told}");
        assert_eq!(team.read("shop/orders/search.toml"), before);
    }
    save(Some(key("{{key}}"))).unwrap();
    assert_eq!(team.request(id).auth, Some(key("{{key}}")));
}

/// Links a folder: on Windows with a junction, which needs no permission.
fn link_folder(link: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([link, to].map(|path| path.to_str().unwrap().replace('/', "\\")))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

/// Though it goes nowhere: a team's link is not followed to see whether something is there.
#[test]
fn a_teams_link_in_the_place_of_what_a_folder_says_is_refused() {
    let team = Team::example();
    let file = team.path("shop/orders/_folder.toml");
    let _ = std::fs::remove_file(&file);
    assert!(team.folder().given_in("shop/orders").is_ok());
    link_folder(&file, &team.path("nowhere"));
    let refused = team.folder().given_in("shop/orders").map(|_| ());
    assert!(
        matches!(refused, Err(ResolveError::Folder(_))),
        "{refused:?}"
    );
}

#[test]
fn nothing_behind_a_link_is_moved_copied_nor_deleted() {
    let team = Team::example();
    let outside = Team::example();
    let before = ids(&outside);
    link_folder(&team.path("shop/linked"), &outside.path("shop"));
    let folder = team.folder();
    let inside = a_request("shop/linked/orders/search");
    let item = a_folder("shop/linked");
    for (what, done) in [
        ("rename", folder.rename(&inside, "x").map(drop)),
        ("duplicate", folder.duplicate(&inside, "x").map(drop)),
        ("move out", folder.move_to(&inside, Some("shop")).map(drop)),
        (
            "move in",
            folder
                .move_to(&a_request("shop/orders/search"), Some("shop/linked"))
                .map(drop),
        ),
        ("delete", folder.delete(&inside)),
        ("delete the link", folder.delete(&item)),
        ("rename the link", folder.rename(&item, "x").map(drop)),
        ("copy the link", folder.duplicate(&item, "x").map(drop)),
        (
            "make in it",
            folder.create_folder(Some("shop/linked"), "x").map(drop),
        ),
    ] {
        assert!(
            matches!(done, Err(SaveError::Link { .. })),
            "{what}: {done:?}"
        );
    }
    assert_eq!(ids(&outside), before);

    // What holds a link is copied without it, and deleted with what is behind left there.
    folder.duplicate(&a_folder("shop"), "Copy").unwrap();
    assert!(!team.path("copy/linked").exists());
    folder.delete(&a_folder("shop")).unwrap();
    assert_eq!(ids(&outside), before);
}

// The order that a team chooses (ADR-010).

/// What is in `folder`, in its order, without its path. Folders end in `/`.
fn inside(team: &Team, folder: &str) -> Vec<String> {
    let all = team.load();
    let mut found = None;
    let mut looked: Vec<&Folder> = all.collections.iter().collect();
    while let Some(one) = looked.pop() {
        looked.extend(&one.folders);
        if one.id == folder {
            found = Some(one);
        }
    }
    let own = |id: String| id.rsplit('/').next().unwrap().to_owned();
    let items = found.unwrap().in_order().into_iter();
    items
        .map(|item| match item {
            TreeItem::Request(id) => own(id),
            TreeItem::Folder(id) => format!("{}/", own(id)),
        })
        .collect()
}

/// `c`, with the requests `a`, `b` and `d` and the folder `x`, which has none of its own.
fn unordered() -> Team {
    let team = Team::empty();
    for file in ["c/a.toml", "c/b.toml", "c/d.toml", "c/x/in.toml"] {
        team.write(file, &format!("# mine\n{GET}"));
    }
    assert_eq!(inside(&team, "c"), ["x/", "a", "b", "d"]);
    team
}

fn texts(team: &Team) -> Vec<String> {
    ["a", "b", "d"]
        .map(|own| team.read(&format!("c/{own}.toml")))
        .to_vec()
}

#[test]
fn folders_and_requests_are_in_one_sequence_by_their_number() {
    let team = Team::empty();
    let with = |order: &str| GET.replacen('\n', &format!("\n{order}\n"), 1);
    team.write("c/last.toml", &with("order = 300"));
    team.write("c/Same.toml", &with("order = 100"));
    team.write("c/first.toml", &with("order = -5"));
    team.write("c/none.toml", GET);
    team.write("c/broken.toml", "nothing");
    team.write("c/plain/r.toml", GET);
    team.write("c/also/_folder.toml", "schema_version = 1\norder = 100\n");
    team.write("c/middle/_folder.toml", "schema_version = 1\norder = 200\n");
    assert_eq!(
        inside(&team, "c"),
        [
            "first", "also/", "Same", "middle/", "last", "plain/", "broken", "none"
        ]
    );
    let problem = problem_of(&with("order = 1.5")).unwrap();
    assert_eq!(problem.line, Some(2), "{problem}");
}

#[test]
fn the_first_that_is_moved_numbers_its_folder_and_the_next_only_itself() {
    let team = unordered();
    let folder = team.folder();
    let (d, a, x) = (a_request("c/d"), a_request("c/a"), a_folder("c/x"));
    // Where it already was: nobody chose anything.
    folder.place(&d, Some("c"), None).unwrap();
    folder
        .place(&a, Some("c"), Some(&a_request("c/b")))
        .unwrap();
    assert!(!team.load().collections[0].has_order());

    assert_eq!(folder.place(&d, Some("c"), Some(&a)).unwrap(), "c/d");
    assert_eq!(inside(&team, "c"), ["x/", "d", "a", "b"]);
    assert!(team.load().collections[0].has_order());
    let was = texts(&team);
    let (gone, added) = diff(&format!("# mine\n{GET}"), &was[2]);
    assert_eq!((gone.len(), added), (0, vec!["order = 200".to_owned()]));

    folder
        .place(&x, Some("c"), Some(&a_request("c/b")))
        .unwrap();
    assert_eq!(inside(&team, "c"), ["d", "a", "x/", "b"]);
    assert_eq!(texts(&team), was, "a file of another changed");
    assert!(team.read("c/x/_folder.toml").contains("order = 350"));

    folder.alphabetical(Some("c")).unwrap();
    assert_eq!(inside(&team, "c"), ["x/", "a", "b", "d"]);
    assert_eq!(team.read("c/d.toml"), format!("# mine\n{GET}"));
    assert!(!team.load().collections[0].has_order());
}

#[test]
fn collections_have_an_order_too() {
    let team = Team::empty();
    for id in ["a", "b", "c"] {
        team.write(&format!("{id}/r.toml"), GET);
    }
    let folder = team.folder();
    folder
        .place(&a_folder("c"), None, Some(&a_folder("a")))
        .unwrap();
    assert_eq!(names(&team.load().collections), ["c", "a", "b"]);
    assert!(team.load().has_order());
    let error = folder.place(&a_request("a/r"), None, None).unwrap_err();
    assert!(matches!(error, SaveError::NotInCollection), "{error}");
    folder.alphabetical(None).unwrap();
    assert_eq!(names(&team.load().collections), ["a", "b", "c"]);
}

#[test]
fn what_is_new_goes_last_where_there_is_an_order_and_has_none_where_there_is_not() {
    let team = unordered();
    let folder = team.folder();
    let get = Request::new("GET", "https://a.example");
    folder.create_request("c", "0", &get, None).unwrap();
    assert_eq!(team.request("c/0").order, None);
    folder.delete(&a_request("c/0")).unwrap();

    folder
        .place(&a_request("c/d"), Some("c"), Some(&a_folder("c/x")))
        .unwrap();
    folder.create_request("c", "0", &get, None).unwrap();
    folder.create_folder(Some("c"), "00").unwrap();
    assert_eq!(inside(&team, "c"), ["d", "x/", "a", "b", "0", "00/"]);
    // A copy is just after what it is of, and what is moved here is the last one.
    folder.duplicate(&a_request("c/a"), "zz").unwrap();
    folder.move_to(&a_request("c/x/in"), Some("c")).unwrap();
    let all = ["d", "x/", "a", "zz", "b", "0", "00/", "in"];
    assert_eq!(inside(&team, "c"), all);
    // A number is of its folder: it is not one where nobody chose.
    folder.move_to(&a_request("c/a"), Some("c/00")).unwrap();
    assert_eq!(team.request("c/00/a").order, None);
    // Moved to a place of another folder.
    let before = a_request("c/zz");
    let id = folder
        .place(&a_request("c/00/a"), Some("c"), Some(&before))
        .unwrap();
    assert_eq!(id, "c/a");
    assert_eq!(inside(&team, "c"), all);
}

#[test]
fn what_does_not_load_is_not_written_by_an_order() {
    let team = unordered();
    team.write("c/broken.toml", "nothing");
    let folder = team.folder();
    folder
        .place(&a_request("c/d"), Some("c"), Some(&a_request("c/a")))
        .unwrap();
    assert_eq!(inside(&team, "c"), ["x/", "d", "a", "b", "broken"]);
    let was = texts(&team);
    let error = folder.place(&a_request("c/broken"), Some("c"), Some(&a_request("c/a")));
    assert!(matches!(error, Err(SaveError::DoesNotLoad(_))), "{error:?}");
    assert_eq!(
        (team.read("c/broken.toml").as_str(), texts(&team)),
        ("nothing", was)
    );
    // It can go to another folder all the same.
    let id = folder.place(
        &a_request("c/broken"),
        Some("c/x"),
        Some(&a_request("c/x/in")),
    );
    assert_eq!(id.unwrap(), "c/x/broken");
    // One that is not there any more says where nothing goes.
    let gone = folder.place(&a_request("c/d"), Some("c"), Some(&a_request("c/gone")));
    assert!(matches!(gone, Err(SaveError::Changed { .. })), "{gone:?}");
}

/// The folder `id`, in which nothing can be written while `work` is done.
fn with_no_writing_in(team: &Team, id: &str, work: impl FnOnce()) {
    team.write(&format!("{id}/_folder.toml"), "schema_version = 1\n");
    with_no_writing_of(team, &format!("{id}/_folder.toml"), work);
}

/// The same with one of its files, `file`.
fn with_no_writing_of(team: &Team, file: &str, work: impl FnOnce()) {
    // What stops it is the file on Windows and the folder elsewhere.
    let (id, _) = file.rsplit_once('/').unwrap();
    let stops = [file, id].map(|one| team.path(one));
    let was = stops
        .each_ref()
        .map(|one| fs::metadata(one).unwrap().permissions());
    for (one, was) in stops.iter().zip(&was) {
        let mut now = was.clone();
        now.set_readonly(true);
        fs::set_permissions(one, now).unwrap();
    }
    work();
    for (one, was) in stops.iter().zip(was) {
        fs::set_permissions(one, was).unwrap();
    }
}

#[test]
fn what_was_moved_says_so_when_something_beside_it_gets_no_number() {
    let team = unordered();
    team.write("e/r.toml", GET);
    let folder = team.folder();
    with_no_writing_in(&team, "c/x", || {
        let (r, b) = (a_request("e/r"), a_request("c/b"));
        match folder.place(&r, Some("c"), Some(&b)) {
            Err(SaveError::MovedOnly { id, problem }) => {
                assert_eq!(id, "c/r");
                assert!(matches!(*problem, SaveError::Io { .. }), "{problem}");
            }
            other => panic!("{other:?}"),
        }
        assert!(team.path("c/r.toml").exists() && !team.path("e/r.toml").exists());
        // Its own is the first: with one that cannot be written, no other is.
        let was = texts(&team);
        folder.alphabetical(Some("c")).unwrap();
        let error = folder.place(&a_folder("c/x"), Some("c"), None);
        assert!(matches!(error, Err(SaveError::Io { .. })), "{error:?}");
        assert_eq!(texts(&team), was);
        assert!(!team.load().collections[0].has_order());
    });
}

/// With only some of the numbers it would be the first one, where nobody asked for it.
#[test]
fn what_cannot_be_put_in_its_place_stays_where_it_was() {
    let team = unordered();
    let folder = team.folder();
    with_no_writing_in(&team, "c/x", || {
        let was = texts(&team);
        let error = folder.place(&a_request("c/d"), Some("c"), Some(&a_request("c/b")));
        assert!(matches!(error, Err(SaveError::Io { .. })), "{error:?}");
        assert_eq!(inside(&team, "c"), ["x/", "a", "b", "d"]);
        assert_eq!(texts(&team), was);
    });
}

#[test]
fn what_is_not_put_in_its_place_leaves_its_files_to_the_last_byte() {
    let team = unordered();
    // No line break at the end, and a folder before `x` that has no file of its own.
    let d = format!("# mine\n{}", GET.trim_end());
    team.write("c/d.toml", &d);
    team.write("c/w/in.toml", GET);
    let folder = team.folder();
    with_no_writing_in(&team, "c/x", || {
        let error = folder.place(&a_request("c/d"), Some("c"), Some(&a_request("c/b")));
        assert!(matches!(error, Err(SaveError::Io { .. })), "{error:?}");
        assert_eq!(team.read("c/d.toml"), d);
        assert!(!team.path("c/w/_folder.toml").exists());
    });
}

#[test]
fn an_order_is_taken_out_of_all_or_of_none() {
    let team = unordered();
    let folder = team.folder();
    let in_order = ["d", "a", "b", "x/"];
    folder.place(&a_folder("c/x"), Some("c"), None).unwrap();
    let (d, a) = (a_request("c/d"), a_request("c/a"));
    folder.place(&d, Some("c"), Some(&a)).unwrap();
    assert_eq!(inside(&team, "c"), in_order);
    with_no_writing_of(&team, "c/x/_folder.toml", || {
        let was = texts(&team);
        let error = folder.alphabetical(Some("c"));
        assert!(matches!(error, Err(SaveError::Io { .. })), "{error:?}");
        assert_eq!(inside(&team, "c"), in_order);
        assert_eq!(texts(&team), was);
    });
}

/// `file`, which nobody can read nor delete while `work` is done. Elsewhere than on Windows it is its
/// folder that keeps it.
fn with_nobody_opening(team: &Team, file: &str, work: impl FnOnce()) {
    let file = team.path(file);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        let mut options = fs::File::options();
        let held = options.read(true).share_mode(0).open(&file).unwrap();
        work();
        drop(held);
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |file: &Path, mode| {
            fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
        };
        let folder = file.parent().unwrap();
        mode(&file, 0o000);
        mode(folder, 0o555);
        work();
        mode(folder, 0o755);
        mode(&file, 0o644);
    }
}

#[test]
fn with_no_copy_the_order_is_as_it_was() {
    let team = Team::empty();
    let with = |order: i64| format!("order = {order}\n{GET}");
    team.write("c/a.toml", &with(1));
    team.write("c/b.toml", &with(3));
    let x = "schema_version = 1\norder = 2";
    team.write("c/x/_folder.toml", x);
    team.write("c/x/y/in.toml", GET);
    with_nobody_opening(&team, "c/x/y/in.toml", || {
        let error = team.folder().duplicate(&a_folder("c/x"), "zz");
        assert!(matches!(error, Err(SaveError::Io { .. })), "{error:?}");
        assert_eq!(inside(&team, "c"), ["a", "x/", "b"]);
        assert_eq!(team.read("c/a.toml"), with(1));
        assert_eq!(team.read("c/b.toml"), with(3));
        assert_eq!(team.read("c/x/_folder.toml"), x);
    });
}

#[test]
fn a_folder_that_lost_only_some_of_its_files_says_so() {
    let team = Team::empty();
    for file in ["c/x/a.toml", "c/x/b.toml", "c/x/z/in.toml"] {
        team.write(file, GET);
    }
    with_nobody_opening(&team, "c/x/z/in.toml", || {
        let deleted = team.folder().delete(&a_folder("c/x"));
        assert!(team.path("c/x/z/in.toml").exists());
        // The system chooses which one goes first.
        let lost = ["a", "b"].map(|own| !team.path(&format!("c/x/{own}.toml")).exists());
        assert!(lost[0] || cfg!(not(windows)));
        match deleted {
            Err(SaveError::DeletedInPart { .. }) => assert!(lost.contains(&true)),
            Err(SaveError::Io { .. }) => assert!(!lost.contains(&true)),
            other => panic!("{other:?}"),
        }
        // There is nothing more that it can lose.
        for own in ["a", "b"] {
            fs::remove_file(team.path(&format!("c/x/{own}.toml"))).ok();
        }
        let deleted = team.folder().delete(&a_folder("c/x"));
        assert!(matches!(deleted, Err(SaveError::Io { .. })), "{deleted:?}");
    });
    team.folder().delete(&a_folder("c/x")).unwrap();
}

#[test]
fn a_file_that_cannot_be_written_keeps_no_other_from_finding_what_moved() {
    let team = unordered();
    team.write("c/x/body.json", "{}");
    let sends = "schema_version = 1\nmethod = \"POST\"\nurl = \"https://a.example\"\n[body]\ntype = \"json\"\nfile = \"../x/body.json\"\n";
    for id in ["n", "p", "q"] {
        team.write(&format!("c/{id}/r.toml"), sends);
    }
    // An order in the folder where it goes is of what has to be written too.
    team.write("c/e/r.toml", &format!("order = 7\n{GET}"));
    with_no_writing_of(&team, "c/p/r.toml", || {
        match team.folder().move_to(&a_folder("c/x"), Some("c/e")) {
            Err(SaveError::MovedOnly { id, problem }) => {
                assert_eq!(id, "c/e/x");
                assert!(problem.to_string().contains("r.toml"), "{problem}");
            }
            other => panic!("{other:?}"),
        }
        assert!(team.read("c/p/r.toml").contains("../x/body.json"));
        for id in ["n", "q"] {
            let says = team.read(&format!("c/{id}/r.toml"));
            assert!(says.contains("../e/x/body.json"), "{id}: {says}");
        }
        assert!(team.read("c/e/x/_folder.toml").contains("order = 107"));
    });
}

#[test]
fn an_order_goes_under_the_version() {
    let team = unordered();
    let text = "#:schema x.json\nschema_version = 1 # the first\n\n# where\nmethod = \"GET\"\nurl = \"https://a.example\"\n\n[path]\norder = \"1\"\n";
    let url = "url = \"https://a.example\"";
    let text = text.replace(url, "url = \"https://a.example/{order}\"");
    team.write("c/a.toml", &text);
    team.write("c/x/_folder.toml", "schema_version = 1\nname = \"X\"\n");
    // Its keys may be called as the others.
    let dotted =
        "method = \"GET\"\nschema_version = 1\nurl = \"https://a.example\"\noptions.timeout = 5\n";
    team.write("c/d.toml", dotted);
    let folder = team.folder();
    let (d, x) = (a_request("c/d"), a_folder("c/x"));
    folder.place(&d, Some("c"), Some(&x)).unwrap();
    assert_eq!(
        team.read("c/a.toml"),
        text.replace("the first\n", "the first\norder = 300\n")
    );
    assert_eq!(
        team.read("c/x/_folder.toml"),
        "schema_version = 1\norder = 200\nname = \"X\"\n"
    );
    let (gone, added) = diff(dotted, &team.read("c/d.toml"));
    assert_eq!((gone.len(), added), (0, vec!["order = 100".to_owned()]));
    folder.alphabetical(Some("c")).unwrap();
    assert_eq!(team.read("c/a.toml"), text);
}

#[test]
fn a_copy_has_its_own_number_and_makes_room_for_it() {
    let team = Team::empty();
    let with = |order: i64| format!("order = {order}\n{GET}");
    team.write("c/a.toml", &with(1));
    team.write("c/b.toml", &with(2));
    team.write("c/x/_folder.toml", "schema_version = 1\norder = 3\n");
    let folder = team.folder();
    folder.duplicate(&a_request("c/a"), "zz").unwrap();
    assert_eq!(inside(&team, "c"), ["a", "zz", "b", "x/"]);
    let order = |id: &str| team.request(id).order;
    let numbers = ["c/a", "c/zz", "c/b"].map(order);
    assert_eq!(numbers, [Some(100), Some(200), Some(300)]);
    folder.duplicate(&a_folder("c/x"), "yy").unwrap();
    assert!(team.read("c/yy/_folder.toml").contains("order = 500"));
    // What arrives has the last one, and not none.
    team.write("e/in.toml", GET);
    folder.move_to(&a_request("e/in"), Some("c")).unwrap();
    assert_eq!(team.request("c/in").order, Some(600));
}

#[test]
fn what_does_not_load_has_no_place_and_no_number() {
    let team = unordered();
    team.write("c/broken.toml", "nothing");
    team.write("c/y/_folder.toml", "order = 5\nnothing");
    let folder = team.folder();
    folder.place(&a_request("c/a"), Some("c"), None).unwrap();
    let order = |id: &str| team.request(id).order;
    let numbers = ["c/b", "c/d", "c/a"].map(order);
    assert_eq!(numbers, [Some(200), Some(300), Some(400)]);
    team.write("c/late.toml", &format!("order = 1\nnothing\n{GET}"));
    folder.alphabetical(Some("c")).unwrap();
    assert!(team.read("c/late.toml").starts_with("order = 1\n"));
    assert_eq!(team.read("c/broken.toml"), "nothing");
    assert_eq!(team.read("c/y/_folder.toml"), "order = 5\nnothing");
}

#[test]
fn an_order_of_folders_alone_is_an_order() {
    let team = unordered();
    team.write("c/x/_folder.toml", "schema_version = 1\norder = 1\n");
    assert!(team.load().collections[0].has_order());
    assert!(!team.load().has_order());
    // It is in no collection: it has no place among them.
    team.write("loose.toml", &format!("order = 1\n{GET}"));
    assert!(!team.load().has_order());
    team.write("b/r.toml", GET);
    let folder = team.folder();
    folder
        .place(&a_folder("c"), None, Some(&a_folder("b")))
        .unwrap();
    assert_eq!(names(&team.load().collections), ["c", "b"]);
    assert!(team.read("loose.toml").starts_with("order = 1\n"));
}

#[test]
fn two_people_who_add_a_request_each_touch_no_file_of_the_other() {
    let get = Request::new("GET", "https://a.example");
    let start = || {
        let team = unordered();
        let (d, x) = (a_request("c/d"), a_folder("c/x"));
        team.folder().place(&d, Some("c"), Some(&x)).unwrap();
        team
    };
    let (one, other) = (start(), start());
    let was = texts(&one);
    one.folder().create_request("c", "Pay", &get, None).unwrap();
    other
        .folder()
        .create_request("c", "Create", &get, None)
        .unwrap();
    assert_eq!((texts(&one), texts(&other)), (was.clone(), was));
    // What git does with both.
    one.write("c/create.toml", &other.read("c/create.toml"));
    assert_eq!(inside(&one, "c"), ["d", "x/", "a", "b", "create", "pay"]);
}

/// The one of a folder is in its `_folder.toml`, which keeps all else that it says.
#[test]
fn the_documentation_of_a_folder_is_written_over_what_was_read() {
    let personal = tempfile::tempdir().unwrap();
    let apis = personal.path().join("apis");
    std::fs::create_dir_all(apis.join("shop/orders")).unwrap();
    let file = apis.join("shop/_folder.toml");
    let text = "# Ours\nschema_version = 1\r\nname = \"Shop\"\ndescription = \"One\\r\\ntwo\"\n\n[auth]\ntype = \"none\"\n";
    std::fs::write(&file, text).unwrap();
    let folders = Folders::new(personal.path());
    let read = |id| folders.read_folder_description(id).unwrap();
    let save = |id, was, now| folders.save_folder_description(id, was, now);
    let on_disk = || std::fs::read_to_string(&file).unwrap();

    assert_eq!(read("shop").as_deref(), Some("One\ntwo"));
    // What was read, and nothing else, writes nothing.
    save("shop", Some("One\ntwo"), Some("One\r\ntwo")).unwrap();
    assert_eq!(on_disk(), text);
    let changed = save("shop", Some("One"), Some("Three"));
    assert!(matches!(changed, Err(SaveError::Changed { .. })));
    assert_eq!(on_disk(), text);

    save("shop", Some("One\ntwo"), Some("# A\n\nb\n")).unwrap();
    let now = on_disk();
    assert!(now.contains("description = '''\n# A\n\nb\n'''"), "{now}");
    assert!(now.starts_with("# Ours\n") && now.contains("[auth]\ntype = \"none\"\n"));
    save("shop", Some("# A\n\nb\n"), Some("")).unwrap();
    assert!(!on_disk().contains("description"));

    // One with no file has it then.
    assert_eq!(read("shop/orders"), None);
    save("shop/orders", None, Some("a")).unwrap();
    assert_eq!(read("shop/orders").as_deref(), Some("a"));
    // And one that is not there is not made.
    assert!(save("shop/gone", None, Some("a")).is_err());
    assert!(!apis.join("shop/gone").exists());
    assert!(folders.read_folder_description("").is_err());
}
