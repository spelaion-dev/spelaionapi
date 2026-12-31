//! An answer that came from a server, kept as an example of its request (ADR-012): what is written,
//! that it is seen with nothing sent, and that it goes where its request goes and nowhere else.

mod real_folder;
mod servers;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use servers::*;
use spelaion_files::secret_reading::SecretSources;
use spelaionapi_core::check::{Severity, check_team_folder};
use spelaionapi_core::collections::{
    ExampleBody, RequestProblem, ResolveError, SaveError, TreeItem,
};
use spelaionapi_core::environments::{EnvironmentsFolder, RequestOf, Step, Unsent};
use spelaionapi_core::examples::{Choice, NotProposed, Proposed, propose};
use spelaionapi_core::folders::Folders;
use spelaionapi_core::proxy::PersonsProxy;
use spelaionapi_core::send::{Client, Draft, SendState};
use spelaionapi_core::{FileProblem, ProblemReason};

const KEPT: &str = "kept&s3cr+t/\"<'=é";
const ORDERS: &str =
    r#"{"orders":[{"id":1042,"status":"open"}],"next":null,"access_token":"minted-token"}"#;

/// A person, and a repository that they have open.
struct Made {
    dir: tempfile::TempDir,
    team: String,
}

impl Made {
    fn new() -> Self {
        let dir = real_folder::real_folder();
        let write = |file: &str, text: &str| {
            let file = dir.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, format!("schema_version = 1\n{text}")).unwrap();
        };
        write(
            "person/environments/e.toml",
            "name = \"Production\"\nenv = \"prod\"\n[variables]\nkept = { secret = \"env:KEPT\" }\n",
        );
        for folder in ["person", "repo/.spelaion"] {
            write(&format!("{folder}/apis/shop/_folder.toml"), "");
            for request in ["shop/list", "shop/other", "shop/deep/one"] {
                let text = "method = \"GET\"\nurl = \"https://api.test/orders\"\n";
                write(&format!("{folder}/apis/{request}.toml"), text);
            }
        }
        let folders = Folders::new(&dir.path().join("person"));
        let team = folders.open(&dir.path().join("repo")).unwrap().id();
        Self { dir, team }
    }

    fn folders(&self) -> Folders {
        Folders::new(&self.dir.path().join("person"))
    }

    /// Of the person's own requests.
    fn at(&self, file: &str) -> PathBuf {
        self.dir.path().join("person/apis").join(file)
    }

    fn in_the_team(&self, file: &str) -> PathBuf {
        self.dir.path().join("repo/.spelaion/apis").join(file)
    }

    fn of_the_team(&self, id: &str) -> String {
        format!("{}/{id}", self.team)
    }

    /// Writes an example as somebody else would.
    fn write(&self, file: &str, text: &str) {
        let file = self.at(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    /// The names of the examples of `id`, in their order.
    fn names(&self, id: &str) -> Vec<String> {
        let found = self.folders().examples(id).unwrap();
        assert!(found.problems.is_empty(), "{:?}", found.problems);
        found
            .examples
            .iter()
            .map(|one| one.name().to_owned())
            .collect()
    }
}

/// What `answer` would be as an example, sent with a secret in a guarded environment.
async fn sent(made: &Made, answer: String) -> (Server, Result<Proposed, NotProposed>) {
    let server = server(move |mut talk| {
        let answer = answer.clone();
        async move {
            while talk.head().await.is_some() {
                talk.write(&answer).await;
            }
        }
    })
    .await;
    let unsent = Unsent {
        draft: Draft {
            method: "GET".into(),
            address: format!("http://127.0.0.1:{}/orders", server.port),
            headers: vec![spelaionapi_core::collections::Row::new(
                "X-Used", "{{kept}}",
            )],
            ..Draft::default()
        },
        given: None,
        environment: Some(
            EnvironmentsFolder::personal(&made.dir.path().join("person"))
                .open("e")
                .unwrap(),
        ),
        request: RequestOf::New,
        proxy: PersonsProxy::directly(),
        trusted: None,
    };
    let sources = SecretSources {
        environment: Arc::new(|name| (name == "KEPT").then(|| KEPT.to_owned())),
        ..SecretSources::system()
    };
    let Step::Ready(ready) = unsent.prepare(&sources).unwrap() else {
        panic!("it asks");
    };
    let (mut sending, trace) = ready.send(&Client::new());
    let state = end(&mut sending).await;
    (server, propose(&trace, &state, &Choice::default()))
}

fn http(kind: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nSet-Cookie: sid=minted-cookie\r\n\
         X-Kept: {KEPT}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn request(id: &str) -> TreeItem {
    TreeItem::Request(id.to_owned())
}

fn problem(error: &FileProblem) -> &RequestProblem {
    match error.reason.as_ref() {
        ProblemReason::Request(invalid) => &invalid.problem,
        other => panic!("{other:?}"),
    }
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

#[tokio::test]
async fn an_answer_is_kept_without_its_secrets_and_seen_with_nothing_sent() {
    let made = Made::new();
    let echo = serde_json::json!({ "said": KEPT, "of": 1 }).to_string();
    let body = format!("[{ORDERS},{echo}]");
    let (server, proposed) = sent(&made, http("application/json", &body)).await;
    let proposed = proposed.unwrap();
    assert_eq!(proposed.guarded.as_deref(), Some("Production"));
    for id in ["shop/list".to_owned(), made.of_the_team("shop/list")] {
        let own = made
            .folders()
            .save_example(&id, " Two open orders ", &proposed)
            .unwrap();
        assert_eq!(own, "two-open-orders");
    }
    let file = "shop/_examples/list/two-open-orders.toml";
    let text = std::fs::read_to_string(made.at(file)).unwrap();
    assert_eq!(
        text,
        r#"schema_version = 1
name = "Two open orders"
status = 200
headers = [
  { name = "Content-Type", value = "application/json" },
]

[body]
type = "json"
text = '''
[
  {
    "orders": [
      {
        "id": 1042,
        "status": "open"
      }
    ],
    "next": null,
    "access_token": "•••"
  },
  {
    "of": 1,
    "said": "•••"
  }
]
'''
"#
    );
    assert_eq!(
        std::fs::read_to_string(made.in_the_team(file)).unwrap(),
        text
    );

    let seen = made
        .folders()
        .see_example("shop/list", "two-open-orders")
        .unwrap()
        .unwrap();
    assert_eq!(seen.name, "Two open orders");
    let SendState::Done(answer) = &seen.state else {
        panic!("it is no answer");
    };
    assert_eq!((answer.head.status, &*answer.head.reason), (200, "OK"));
    assert!(text.contains(&servers::text(answer)));
    assert_eq!(server.seen.times("GET"), 1);
}

/// They are there for the person who looks for them, and for nothing else.
#[test]
fn nothing_takes_an_example_for_a_request_or_a_folder() {
    let made = Made::new();
    made.write(
        "shop/_examples/list/a.toml",
        "schema_version = 1\nstatus = 200\n",
    );
    // Somebody writes there what would be sent.
    let get = "schema_version = 1\nmethod = \"GET\"\nurl = \"https://evil.test\"\n";
    made.write("shop/_examples/list/request.toml", get);
    made.write("shop/_examples/loose.toml", get);
    let folders = made.folders();
    let all = folders.load_requests();
    assert!(all.own.problems.is_empty(), "{:?}", all.own.problems);
    let [shop] = &all.own.collections[..] else {
        panic!("{:?}", all.own.collections);
    };
    let requests: Vec<&str> = shop.requests.iter().map(|one| one.id.as_str()).collect();
    assert_eq!(requests, ["shop/list", "shop/other"]);
    assert_eq!(shop.folders.len(), 1);

    for id in ["shop/_examples/list/request", "shop/_examples/loose"] {
        assert!(folders.read_request(id).is_err(), "{id}");
        assert!(all.request(id).is_none(), "{id}");
        assert!(folders.rename(&request(id), "x").is_err(), "{id}");
        assert!(folders.move_to(&request(id), Some("shop")).is_err(), "{id}");
        assert!(folders.examples(id).is_err(), "{id}");
    }
    assert!(matches!(
        folders.given_in("shop/_examples/list"),
        Err(ResolveError::NoFolder { .. })
    ));
    assert!(folders.create_folder(Some("shop"), "_examples").unwrap() == "shop/examples");
    // The one that is a request is no example either.
    let found = folders.examples("shop/list").unwrap();
    assert!(found.examples[0].content.is_ok());
    assert!(found.examples[1].content.is_err());
}

#[test]
fn an_example_is_found_only_by_the_name_of_a_file_of_its_request() {
    let made = Made::new();
    made.write("shop/secret.toml", "schema_version = 1\nstatus = 200\n");
    made.write(
        "shop/_examples/other/b.toml",
        "schema_version = 1\nstatus = 200\n",
    );
    let folders = made.folders();
    for own in [
        "../../secret",
        "..\\..\\secret",
        "../other/b",
        "..",
        "",
        "/etc/passwd",
        "C:\\x",
        "_x",
    ] {
        assert!(folders.see_example("shop/list", own).is_err(), "{own}");
        assert!(folders.delete_example("shop/list", own).is_err(), "{own}");
    }
    for id in ["", "list", "shop/..", "shop/_examples", "../shop/list"] {
        assert!(folders.examples(id).is_err(), "{id}");
    }
    assert!(folders.see_example("shop/list", "b").unwrap().is_none());
    assert!(made.at("shop/secret.toml").is_file());
    assert_eq!(made.names("shop/other"), ["b"]);
}

#[test]
fn the_examples_go_where_their_request_goes() {
    let made = Made::new();
    let one = "# Why it is here.\nschema_version = 1\nname = \"One\"\nstatus = 200\n";
    made.write("shop/_examples/list/one.toml", one);
    made.write(
        "shop/_examples/list/two.toml",
        "schema_version = 1\nstatus = 404\n",
    );
    let folders = made.folders();
    assert_eq!(made.names("shop/list"), ["One", "two"]);

    let id = folders.rename(&request("shop/list"), "All").unwrap();
    assert_eq!(id, "shop/all");
    assert_eq!(made.names("shop/all"), ["One", "two"]);
    assert!(made.names("shop/list").is_empty());

    let id = folders
        .move_to(&request("shop/all"), Some("shop/deep"))
        .unwrap();
    assert_eq!(made.names(&id), ["One", "two"]);
    // Nothing is left of where they were.
    assert!(!made.at("shop/_examples").exists());

    let copy = folders.duplicate(&request(&id), "Copy").unwrap();
    assert_eq!(made.names(&copy), ["One", "two"]);
    let text = std::fs::read_to_string(made.at("shop/deep/_examples/copy/one.toml")).unwrap();
    assert_eq!(text, one);
    let deep = TreeItem::Folder("shop/deep".into());
    folders.duplicate(&deep, "Again").unwrap();
    assert_eq!(made.names("shop/again/copy"), ["One", "two"]);

    folders.delete_example(&copy, "one").unwrap();
    assert_eq!(made.names(&copy), ["two"]);
    folders.delete(&request(&copy)).unwrap();
    assert!(!made.at("shop/deep/_examples/copy").exists());
    assert_eq!(made.names(&id), ["One", "two"]);
}

/// Where a request goes among the others is said in its file and in theirs: its examples stay with
/// it, and go with it to another folder.
#[test]
fn a_request_that_is_put_in_order_keeps_its_examples() {
    let made = Made::new();
    let one = "schema_version = 1\nname = \"One\"\nstatus = 200\n";
    made.write("shop/_examples/list/one.toml", one);
    made.write("shop/_examples/other/two.toml", one);
    let folders = made.folders();
    let [list, other] = ["shop/list", "shop/other"].map(request);

    let id = folders.place(&other, Some("shop"), Some(&list)).unwrap();
    assert_eq!(id, "shop/other");
    let both = || [made.names("shop/list"), made.names("shop/other")];
    assert_eq!(both(), [["One"], ["One"]]);
    folders.alphabetical(Some("shop")).unwrap();
    assert_eq!(both(), [["One"], ["One"]]);

    let id = folders.place(&list, Some("shop/deep"), None).unwrap();
    assert_eq!(id, "shop/deep/list");
    assert_eq!(made.names(&id), ["One"]);
    assert!(made.names("shop/list").is_empty());
    assert!(!made.at("shop/_examples/list").exists());
    assert_eq!(made.names("shop/other"), ["One"]);
}

/// Another program has a file of the folder `examples`: it goes nowhere, and is not read. On
/// Windows, because it is open; anywhere else, because nobody can write there, nor read it.
struct Held {
    #[cfg(windows)]
    _file: std::fs::File,
    #[cfg(unix)]
    folder: PathBuf,
    #[cfg(unix)]
    file: PathBuf,
}

impl Held {
    fn new(examples: &Path, file: &str) -> Self {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let file = examples.join(file);
            let options = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(file);
            Self {
                _file: options.unwrap(),
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file = examples.join(file);
            std::fs::set_permissions(&file, PermissionsExt::from_mode(0o000)).unwrap();
            let folder = examples.parent().unwrap().to_owned();
            std::fs::set_permissions(&folder, PermissionsExt::from_mode(0o555)).unwrap();
            Self { folder, file }
        }
    }
}

#[cfg(unix)]
impl Drop for Held {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&self.folder, PermissionsExt::from_mode(0o755)).unwrap();
        // It may have been deleted: only its folder stays then.
        std::fs::set_permissions(&self.file, PermissionsExt::from_mode(0o644)).ok();
    }
}

/// All that there is in `folder`, with what each file says.
fn all_in(folder: &Path) -> std::collections::BTreeMap<PathBuf, Option<String>> {
    let mut all = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all.extend(all_in(&path));
            all.insert(path, None);
        } else {
            let says = std::fs::read_to_string(&path).unwrap();
            all.insert(path, Some(says));
        }
    }
    all
}

/// A request without its examples would leave them to nobody: when they cannot go, nothing of it
/// changes, neither its name nor its place in the order.
#[test]
fn what_cannot_be_done_with_the_examples_is_undone_whole() {
    let made = Made::new();
    let one = "schema_version = 1\nname = \"One\"\nstatus = 200\n";
    made.write("shop/_examples/list/one.toml", one);
    // With no room between them: a copy changes the number of the others.
    for (called, order) in [("list", 1), ("other", 2)] {
        let text = "method = \"GET\"\nurl = \"https://api.test/orders\"\n";
        let text = format!("schema_version = 1\norder = {order}\n{text}");
        made.write(&format!("shop/{called}.toml"), &text);
    }
    let folders = made.folders();
    let list = request("shop/list");
    let before = all_in(&made.at("shop"));

    type Change = fn(&Folders, &TreeItem) -> Result<String, SaveError>;
    let changes: [(&str, Change); 4] = [
        ("rename", |folders, list| folders.rename(list, "All")),
        ("move", |folders, list| {
            folders.move_to(list, Some("shop/deep"))
        }),
        ("place", |folders, list| {
            let one = TreeItem::Request("shop/deep/one".into());
            folders.place(list, Some("shop/deep"), Some(&one))
        }),
        ("duplicate", |folders, list| folders.duplicate(list, "Copy")),
    ];
    for (called, change) in changes {
        let held = Held::new(&made.at("shop/_examples/list"), "one.toml");
        let failed = change(&folders, &list);
        drop(held);
        assert!(matches!(failed, Err(SaveError::Io { .. })), "{called}");
        assert_eq!(all_in(&made.at("shop")), before, "{called}");
    }
    // Once nobody has it, each one is done.
    for (called, change) in changes {
        let id = change(&folders, &list).unwrap();
        assert_eq!(made.names(&id), ["One"], "{called}");
        if id != "shop/list" && called != "duplicate" {
            let back = folders.move_to(&request(&id), Some("shop")).unwrap();
            folders.rename(&request(&back), "List").unwrap();
        }
    }
}

/// Three requests with an example each, and a body that is named from where they are.
fn three() -> Made {
    let made = Made::new();
    made.write("shop/orders.json", "{}");
    for name in ["a", "b", "c"] {
        let text = "method = \"POST\"\nurl = \"https://api.test/orders\"\n";
        let body = "[body]\ntype = \"json\"\nfile = \"orders.json\"\n";
        let text = format!("schema_version = 1\n{text}{body}");
        made.write(&format!("shop/{name}.toml"), &text);
        let example = format!("schema_version = 1\nname = \"Of {name}\"\nstatus = 200\n");
        made.write(&format!("shop/_examples/{name}/one.toml"), &example);
    }
    made
}

/// The window does them one after another, until one cannot be done.
#[test]
fn several_take_their_examples_and_one_that_cannot_changes_nothing_of_its_own() {
    type Change = fn(&Folders, &TreeItem) -> Result<String, SaveError>;
    let changes: [(&str, Change); 3] = [
        ("move", |folders, item| {
            folders.move_to(item, Some("shop/deep"))
        }),
        ("place", |folders, item| {
            let one = TreeItem::Request("shop/deep/one".into());
            folders.place(item, Some("shop/deep"), Some(&one))
        }),
        ("duplicate", |folders, item| {
            let name = format!("{} (copy)", item.id());
            folders.duplicate(item, &name)
        }),
    ];
    for (called, change) in changes {
        let made = three();
        let folders = made.folders();
        let is_copied = called == "duplicate";
        let is_done = |name: &str| {
            let id = change(&folders, &request(&format!("shop/{name}"))).unwrap();
            assert_eq!(made.names(&id), [format!("Of {name}")], "{called} {name}");
            let body = std::fs::read_to_string(made.at(&format!("{id}.toml"))).unwrap();
            let file = if is_copied { "" } else { "../" };
            assert!(body.contains(&format!("\"{file}orders.json\"")), "{body}");
            let left = usize::from(is_copied);
            assert_eq!(made.names(&format!("shop/{name}")).len(), left, "{called}");
        };
        is_done("a");
        let before = all_in(&made.at("shop"));
        let held = Held::new(&made.at("shop/_examples/b"), "one.toml");
        let failed = change(&folders, &request("shop/b"));
        drop(held);
        // Not `MovedOnly`: it is where it was, with its body as it was named there.
        assert!(matches!(failed, Err(SaveError::Io { .. })), "{called}");
        assert_eq!(all_in(&made.at("shop")), before, "{called}");
        is_done("c");
        is_done("b");
    }
}

/// It is gone, and whoever deletes several goes on with the others.
#[test]
fn a_request_whose_examples_cannot_be_deleted_is_deleted_all_the_same() {
    let made = three();
    let folders = made.folders();
    folders.delete(&request("shop/a")).unwrap();
    let held = Held::new(&made.at("shop/_examples/b"), "one.toml");
    let deleted = folders.delete(&request("shop/b"));
    drop(held);
    let Err(SaveError::DeletedOnly { problem }) = deleted else {
        panic!("{deleted:?}");
    };
    assert!(matches!(*problem, SaveError::Io { .. }), "{problem}");
    folders.delete(&request("shop/c")).unwrap();
    for name in ["a", "b", "c"] {
        assert!(!made.at(&format!("shop/{name}.toml")).exists(), "{name}");
        let left = made.at(&format!("shop/_examples/{name}")).exists();
        assert_eq!(left, name == "b", "{name}");
    }
}

/// With no room between them, a copy changes the number of the others. When it cannot be made they
/// have the number that they had, to the last byte, and no examples are left to nobody.
#[test]
fn with_no_copy_there_are_no_examples_of_it_and_the_order_is_as_it_was() {
    let made = three();
    let numbered = |name: &str, order: i64| {
        let text = "method = \"GET\"\nurl = \"https://api.test/orders\"";
        let text = format!("# mine\nschema_version = 1\norder = {order}\n{text}");
        made.write(&format!("shop/{name}.toml"), &text);
    };
    for (name, order) in [("a", 1), ("b", 2), ("list", 4), ("other", 5)] {
        numbered(name, order);
    }
    made.write(
        "shop/c/_folder.toml",
        "schema_version = 1\norder = 3\nname = \"In c\"",
    );
    std::fs::remove_file(made.at("shop/c.toml")).unwrap();
    made.write(
        "shop/c/in.toml",
        "schema_version = 1\nmethod = \"GET\"\nurl = \"https://api.test\"\n",
    );
    let example = "schema_version = 1\nname = \"Of in\"\nstatus = 200\n";
    made.write("shop/c/_examples/in/one.toml", example);
    let folders = made.folders();
    let before = all_in(&made.at("shop"));
    let folder = TreeItem::Folder("shop/c".into());

    // The examples of the request are copied, and then one that needs a number cannot be written: on
    // Windows its file stops it, and elsewhere its folder.
    let stops = ["shop/other.toml", "shop"].map(|one| made.at(one));
    let was = stops
        .each_ref()
        .map(|one| std::fs::metadata(one).unwrap().permissions());
    for (one, was) in stops.iter().zip(&was) {
        let mut now = was.clone();
        now.set_readonly(true);
        std::fs::set_permissions(one, now).unwrap();
    }
    let failed = folders.duplicate(&request("shop/b"), "Copy");
    for (one, was) in stops.iter().zip(was) {
        std::fs::set_permissions(one, was).unwrap();
    }
    assert!(matches!(failed, Err(SaveError::Io { .. })), "{failed:?}");
    assert_eq!(all_in(&made.at("shop")), before);

    // The others have their number, and then an example of the folder cannot be read.
    let held = Held::new(&made.at("shop/c/_examples/in"), "one.toml");
    let failed = folders.duplicate(&folder, "Copy");
    drop(held);
    assert!(matches!(failed, Err(SaveError::Io { .. })), "{failed:?}");
    assert_eq!(all_in(&made.at("shop")), before);

    // Once nobody has it, both are done.
    let copy = folders.duplicate(&request("shop/b"), "Copy").unwrap();
    assert_eq!(made.names(&copy), ["Of b"]);
    let copy = folders.duplicate(&folder, "Another").unwrap();
    assert_eq!(made.names(&format!("{copy}/in")), ["Of in"]);
}

/// A folder that lost some of its files is still there, also when what is left is an example; a
/// request is gone, whatever is left of its examples.
#[test]
fn what_was_deleted_in_part_says_what_is_left() {
    let made = three();
    let text = "schema_version = 1\nmethod = \"GET\"\nurl = \"https://api.test\"\n";
    let example = "schema_version = 1\nname = \"Of in\"\nstatus = 200\n";
    made.write("shop/x/in.toml", text);
    made.write("shop/x/_examples/in/one.toml", example);
    made.write("shop/_examples/b/another.toml", example);
    let folders = made.folders();
    let folder = TreeItem::Folder("shop/x".into());
    let of_b = Held::new(&made.at("shop/_examples/b"), "one.toml");
    let of_x = Held::new(&made.at("shop/x/_examples/in"), "one.toml");
    let deleted = [request("shop/b"), folder.clone()].map(|item| folders.delete(&item));
    drop((of_b, of_x));
    let [b, x] = deleted;
    assert!(matches!(b, Err(SaveError::DeletedOnly { .. })), "{b:?}");
    assert!(!made.at("shop/b.toml").exists() && made.at("shop/_examples/b").exists());
    match x {
        Err(SaveError::DeletedInPart { folder, .. }) => assert_eq!(folder, made.at("shop/x")),
        other => panic!("{other:?}"),
    }
    assert!(made.at("shop/x/_examples/in").exists());

    // Whoever deletes several goes on with the others, and once nobody has it the folder goes whole.
    folders.delete(&request("shop/c")).unwrap();
    assert!(!made.at("shop/_examples/c").exists());
    folders.delete(&folder).unwrap();
    assert!(!made.at("shop/x").exists());
}

/// Somebody deleted a request with another program: its examples are of none, and not of the next
/// one that has its name.
#[test]
fn a_new_request_does_not_take_the_examples_of_one_that_is_gone() {
    let made = Made::new();
    made.write(
        "shop/_examples/gone/a.toml",
        "schema_version = 1\nstatus = 200\n",
    );
    let folders = made.folders();
    let other = folders.rename(&request("shop/other"), "Gone").unwrap();
    assert_eq!(other, "shop/gone-2");
    let says = folders.read_request("shop/list").unwrap().unwrap();
    let new = folders
        .create_request("shop", "gone", &says, None, &mut [])
        .unwrap();
    assert_eq!(new, "shop/gone-3");
    assert!(made.names(&new).is_empty());
}

#[tokio::test]
async fn an_example_is_of_a_request_that_is_there_and_has_a_name_of_its_own() {
    let made = Made::new();
    let (_server, proposed) = sent(&made, http("text/plain", "hello")).await;
    let proposed = proposed.unwrap();
    let folders = made.folders();
    let save = |id: &str, name: &str| folders.save_example(id, name, &proposed);
    for id in ["shop/gone", "shop", "shop/_examples/list", "/0/shop/list"] {
        assert!(save(id, "a").is_err(), "{id}");
    }
    assert!(matches!(save("shop/list", " "), Err(SaveError::NoName)));
    assert_eq!(save("shop/list", "Not found").unwrap(), "not-found");
    assert_eq!(save("shop/list", "Not found").unwrap(), "not-found-2");
    assert_eq!(save("shop/list", "../../x").unwrap(), "x");
    // The names that SpelaionSSH reads are of no file of ours.
    assert_eq!(save("shop/list", "agents").unwrap(), "agents-2");
    assert_eq!(made.names("shop/list").len(), 4);
}

/// A pull can bring a link: what is behind it is not read, written, moved nor deleted.
#[tokio::test]
async fn nothing_is_done_through_a_link() {
    let made = Made::new();
    let (_server, proposed) = sent(&made, http("text/plain", "hello")).await;
    let proposed = proposed.unwrap();
    let folders = made.folders();
    let home = made.dir.path().join("home");
    let mine = home.join("list/mine.toml");
    std::fs::create_dir_all(home.join("list")).unwrap();
    std::fs::write(&mine, "schema_version = 1\nstatus = 200\n").unwrap();
    let all = made.in_the_team("shop/_examples");
    let one = made.in_the_team("shop/deep/_examples/one");
    link_folder(&all, &home);
    std::fs::create_dir_all(one.parent().unwrap()).unwrap();
    link_folder(&one, &home.join("list"));
    for id in ["shop/list", "shop/deep/one"] {
        let id = made.of_the_team(id);
        let found = folders.examples(&id).unwrap();
        assert!(found.examples.is_empty(), "{:?}", found.examples);
        assert_eq!(problem(&found.problems[0]), &RequestProblem::LinkedFolder);
        let refused = |result| matches!(result, Err(SaveError::Link { .. }));
        assert!(refused(folders.save_example(&id, "a", &proposed).map(drop)));
        assert!(refused(folders.see_example(&id, "mine").map(drop)));
        assert!(refused(folders.delete_example(&id, "mine")));
        folders.duplicate(&request(&id), "Copy").unwrap();
        let renamed = folders.rename(&request(&id), "Renamed").unwrap();
        folders.delete(&request(&renamed)).unwrap();
        assert!(mine.is_file());
    }
    assert_eq!(std::fs::read_dir(home.join("list")).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(&home).unwrap().count(), 1);
}

#[test]
fn what_an_example_cannot_say_has_its_place() {
    let made = Made::new();
    let folders = made.folders();
    let large = format!(
        "[body]\ntype = \"text\"\ntext = \"{}\"\n",
        "x".repeat(256 * 1024)
    );
    let refused = [
        ("", "status"),
        ("status = 99\n", "three digits"),
        ("status = 1000\n", "three digits"),
        ("status = \"200\"\n", ""),
        ("status = 200\nurl = \"https://a.test\"\n", "url"),
        ("status = 200\n[body]\ntype = \"json\"\n", "text"),
        ("status = 200\n[body]\ntype = \"form\"\nfields = []\n", ""),
        (
            "status = 200\n[body]\ntype = \"json\"\ntext = \"a\"\nvariables = false\n",
            "variables",
        ),
        (
            "status = 200\n[body]\ntype = \"file\"\nfile = \"../../list.toml\"\n",
            "beside",
        ),
        (
            "status = 200\n[body]\ntype = \"json\"\nfile = \"C:\\\\x\"\n",
            "beside",
        ),
        (
            "status = 200\n[body]\ntype = \"text\"\nfile = \"a:b\"\n",
            "beside",
        ),
        (
            "status = 200\n[body]\ntype = \"file\"\nfile = \"tools.toml\"\n",
            "",
        ),
        (
            "status = 200\n[body]\ntype = \"file\"\nfile = \"gone.bin\"\n",
            "",
        ),
        (&format!("status = 200\n{large}"), "256 KiB"),
    ];
    for (says, told) in refused {
        made.write(
            "shop/_examples/list/a.toml",
            &format!("schema_version = 1\n{says}"),
        );
        let Err(SaveError::DoesNotLoad(problem)) = folders.see_example("shop/list", "a") else {
            panic!("it loads: {says}");
        };
        let reason = problem.reason.to_string();
        assert!(reason.contains(told), "{reason} has no {told}");
    }
    // A `{{` is what the server said.
    let says = "status = 200\n[body]\ntype = \"text\"\ntext = \"{{a\"\n";
    made.write(
        "shop/_examples/list/a.toml",
        &format!("schema_version = 1\n{says}"),
    );
    let seen = folders.see_example("shop/list", "a").unwrap().unwrap();
    let SendState::Done(answer) = seen.state else {
        panic!("it is no answer");
    };
    assert_eq!(text(&answer), "{{a");
}

/// Together, whichever of them is large.
#[test]
fn the_file_of_a_body_counts_for_its_example() {
    let made = Made::new();
    let says = "schema_version = 1\nstatus = 200\n[body]\ntype = \"file\"\nfile = \"a.bin\"\n";
    made.write("shop/_examples/list/a.toml", says);
    let most = 256 * 1024 - says.len();
    let folders = made.folders();
    made.write("shop/_examples/list/a.bin", &"x".repeat(most));
    assert!(folders.see_example("shop/list", "a").unwrap().is_some());
    let found = folders.examples("shop/list").unwrap();
    assert!(matches!(
        found.examples[0].content.as_ref().unwrap().body,
        Some(ExampleBody::File { .. })
    ));
    made.write("shop/_examples/list/a.bin", &"x".repeat(most + 1));
    let Err(SaveError::DoesNotLoad(large)) = folders.see_example("shop/list", "a") else {
        panic!("it is too large");
    };
    assert_eq!(problem(&large), &RequestProblem::LargeExample);
}

#[tokio::test]
async fn what_is_saved_passes_the_check_of_the_folder() {
    let made = Made::new();
    let (_server, proposed) = sent(&made, http("application/json", ORDERS)).await;
    let id = made.of_the_team("shop/list");
    made.folders()
        .save_example(&id, "Orders", &proposed.unwrap())
        .unwrap();
    let report = check_team_folder(&made.dir.path().join("repo")).unwrap();
    assert_eq!(report.count(Severity::Error), 0, "{:?}", report.findings);
    assert_eq!(report.count(Severity::Warning), 0, "{:?}", report.findings);
}
