//! `spelaionapi list` and `spelaionapi send`, over a personal folder of the test's own: what they
//! write, how they end, and that what has to be asked is not sent.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use spelaion_files::keychain_names::FolderRoot;
use spelaionapi_core::folders::Folders;
use spelaionapi_core::history::History;
use spelaionapi_core::trust::TrustedFolders;

/// A server that answers the same to each connection, and keeps what each one asked.
struct Server {
    port: u16,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn new(answer: impl Into<Vec<u8>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let (kept, answer) = (asked.clone(), answer.into());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                attend(stream.unwrap(), &answer, &kept);
            }
        });
        Self { port, asked }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

fn attend(mut stream: TcpStream, answer: &[u8], asked: &Mutex<Vec<String>>) {
    let wait = Some(Duration::from_secs(20));
    stream.set_read_timeout(wait).unwrap();
    let mut head = Vec::new();
    let mut piece = [0; 1024];
    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
        match stream.read(&mut piece) {
            Ok(read @ 1..) => head.extend(&piece[..read]),
            Ok(0) | Err(_) => return,
        }
    }
    let head = String::from_utf8(head).unwrap();
    asked.lock().unwrap().push(head);
    // Whoever asked may be gone.
    let _ = stream.write_all(answer);
}

fn answer(body: &[u8]) -> Vec<u8> {
    let length = body.len();
    let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n");
    [head.as_bytes(), body].concat()
}

struct Person {
    dir: tempfile::TempDir,
}

impl Person {
    fn new() -> Self {
        let person = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        // Whoever runs the tests may have one.
        let settings = spelaionapi_core::settings_path(&person.personal());
        write(&settings, "schema_version = 1\n[proxy]\nmode = \"none\"");
        person
    }

    fn personal(&self) -> PathBuf {
        self.dir.path().join("personal")
    }

    fn own(&self, file: &str, text: &str) {
        write(&self.personal().join(file), text);
    }

    fn repository(&self) -> PathBuf {
        self.dir.path().join("shop")
    }

    fn teams(&self, file: &str, text: &str) {
        write(&self.repository().join(".spelaion").join(file), text);
    }

    fn trust(&self) {
        let trusted = TrustedFolders::new(&self.personal());
        // By where it really is, as the app does: on macOS the folder for what is temporary is
        // behind a link.
        let root = FolderRoot::of(&self.repository().join(".spelaion")).unwrap();
        let review = trusted.review(Path::new(root.as_str()));
        trusted.trust(&review.unwrap()).unwrap();
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_spelaionapi"));
        command
            .args(arguments)
            .current_dir(self.dir.path())
            .env(spelaionapi_core::USER_DIR_VARIABLE, self.personal())
            .stdin(Stdio::null());
        command
    }

    fn run(&self, arguments: &[&str]) -> Ended {
        self.command(arguments).output().unwrap().into()
    }

    /// The method and the outcome of each send of the history, and its request.
    fn history(&self) -> Vec<(String, String, Option<String>)> {
        let history = History::open(&self.personal()).unwrap();
        let listed = history.list(None, 10).unwrap().into_iter();
        listed
            .map(|one| (one.method, format!("{:?}", one.outcome), one.request))
            .collect()
    }
}

fn write(file: &Path, text: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

struct Ended {
    code: Option<i32>,
    out: Vec<u8>,
    said: String,
}

impl From<Output> for Ended {
    fn from(output: Output) -> Self {
        Self {
            code: output.status.code(),
            out: output.stdout,
            said: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

impl Ended {
    fn text(&self) -> &str {
        str::from_utf8(&self.out).unwrap()
    }

    /// It ended with 2, wrote nothing of what was asked for, and said `why`.
    fn refused(&self, why: &str) {
        assert_eq!(self.code, Some(2), "{}", self.said);
        assert!(self.out.is_empty());
        assert!(self.said.contains(why), "{why}: {}", self.said);
    }
}

fn request(method: &str, url: &str) -> String {
    format!("schema_version = 1\nmethod = \"{method}\"\nurl = \"{url}\"\n")
}

#[test]
fn what_is_saved_is_listed() {
    let person = Person::new();
    let named = format!(
        "name = \"A\\tb\\u001b[2J\"\n{}",
        request("GET", "https://a.test")
    );
    person.own("apis/shop/orders/list.toml", &named);
    person.own("apis/shop/new.toml", &request("POST", "https://a.test"));
    person.own(
        "environments/dev.toml",
        "schema_version = 1\nname = \"Tests\"",
    );
    let listed = person.run(&["list"]);
    assert_eq!(listed.code, Some(0), "{}", listed.said);
    assert_eq!(listed.said, "");
    let mut lines: Vec<&str> = listed.text().lines().collect();
    lines.sort_unstable();
    assert_eq!(lines[0], "environment\t\tdev\tTests");
    // What a name has that a terminal obeys, or that would be another field, is shown.
    assert!(
        lines[1].starts_with("request\tGET\tshop/orders/list\tA"),
        "{lines:?}"
    );
    assert_eq!(lines[1].matches('\t').count(), 3, "{lines:?}");
    assert!(!listed.text().contains('\x1b'));
    assert_eq!(lines[2], "request\tPOST\tshop/new\tnew");
    assert_eq!(lines.len(), 3);

    // One that does not load is said, and the rest is there.
    person.own("apis/shop/bad.toml", "= nonsense");
    let listed = person.run(&["list"]);
    assert_eq!(listed.code, Some(1));
    assert_eq!(listed.text().lines().count(), 3);
    assert!(listed.said.contains("bad.toml"), "{}", listed.said);
    assert_eq!(listed.said.lines().count(), 1, "{}", listed.said);
}

#[test]
fn the_body_is_written_as_it_came_and_the_rest_apart() {
    let body: Vec<u8> = (0..300_000_u32).map(|n| (n % 251) as u8).collect();
    let server = Server::new(answer(&body));
    let person = Person::new();
    let url = format!("http://127.0.0.1:{}/{{{{what}}}}", server.port);
    person.own("apis/shop/list.toml", &request("GET", &url));
    let dev = "schema_version = 1\n[variables]\nwhat = \"orders\"";
    person.own("environments/dev.toml", dev);

    let sent = person.run(&["send", "shop/list", "--environment", "dev"]);
    assert_eq!(sent.code, Some(0), "{}", sent.said);
    assert!(sent.out == body);
    assert!(
        sent.said.starts_with("spelaionapi send: 200 OK, in "),
        "{}",
        sent.said
    );
    // Once, and it is in the history as one of the app's.
    let asked = server.asked();
    assert_eq!(asked.len(), 1);
    assert!(
        asked[0].starts_with("GET /orders HTTP/1.1\r\n"),
        "{asked:?}"
    );
    let [(method, _, request)] = &person.history()[..] else {
        panic!("{:?}", person.history());
    };
    assert_eq!(
        (method.as_str(), request.as_deref()),
        ("GET", Some("shop/list"))
    );

    // In no environment the variable is worth nothing, and nothing goes.
    person
        .run(&["send", "shop/list"])
        .refused("nothing was sent");
    assert_eq!(server.asked().len(), 1);
    assert_eq!(person.history().len(), 1);
}

#[test]
fn whoever_reads_the_start_of_a_body_can_leave() {
    let server = Server::new(answer(&vec![b'a'; 8 * 1024 * 1024]));
    let person = Person::new();
    let url = format!("http://127.0.0.1:{}", server.port);
    person.own("apis/shop/list.toml", &request("GET", &url));
    let mut command = person.command(&["send", "shop/list"]);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut running = command.spawn().unwrap();
    let mut out = running.stdout.take().unwrap();
    out.read_exact(&mut [0; 10]).unwrap();
    drop(out);
    let ended: Ended = running.wait_with_output().unwrap().into();
    assert_eq!(ended.code, Some(0), "{}", ended.said);
    assert!(!ended.said.contains("panicked"), "{}", ended.said);
}

/// Only where another program can be told what Ctrl+C tells it.
#[test]
fn what_had_come_of_a_stream_is_written_when_it_is_stopped() {
    if !cfg!(unix) {
        return;
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let person = Person::new();
    let url = format!("http://{}", listener.local_addr().unwrap());
    person.own("apis/shop/events.toml", &request("GET", &url));
    let mut command = person.command(&["send", "shop/events"]);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let running = command.spawn().unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    assert!(stream.read(&mut [0; 1024]).unwrap() > 0);
    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n";
    stream
        .write_all(format!("{head}data: one\n\n").as_bytes())
        .unwrap();
    // It has to take it, and nothing outside says when it has.
    std::thread::sleep(Duration::from_secs(1));
    let mut told = Command::new("kill");
    told.args(["-INT", &running.id().to_string()]);
    assert!(told.status().unwrap().success());
    let ended: Ended = running.wait_with_output().unwrap().into();
    assert_eq!(
        (ended.code, ended.text()),
        (Some(1), "data: one\n\n"),
        "{}",
        ended.said
    );
    assert!(ended.said.contains("it was stopped"), "{}", ended.said);
    assert_eq!(person.history().len(), 1);
}

#[test]
fn how_it_went_is_in_how_it_ends() {
    let person = Person::new();
    let not_there = Server::new("HTTP/1.1 404 Not Found\r\ncontent-length: 4\r\n\r\nnone");
    // Its answer says more than what comes.
    let cut = Server::new("HTTP/1.1 200 OK\r\ncontent-length: 400\r\n\r\nstart");
    let url = |port: u16| format!("http://127.0.0.1:{port}");
    person.own("apis/c/404.toml", &request("GET", &url(not_there.port)));
    person.own("apis/c/cut.toml", &request("GET", &url(cut.port)));
    // A name that no system has.
    person.own(
        "apis/c/nobody.toml",
        &request("GET", "http://nobody.invalid"),
    );

    let sent = person.run(&["send", "c/404"]);
    assert_eq!((sent.code, sent.text()), (Some(0), "none"));
    assert!(sent.said.contains("404 Not Found"), "{}", sent.said);

    let sent = person.run(&["send", "c/cut"]);
    assert_eq!((sent.code, sent.text()), (Some(1), ""), "{}", sent.said);
    // Not a second time.
    assert_eq!(cut.asked().len(), 1);

    let sent = person.run(&["send", "c/nobody"]);
    assert_eq!((sent.code, sent.text()), (Some(1), ""), "{}", sent.said);
    assert!(sent.said.contains("was not sent"), "{}", sent.said);
    assert_eq!(person.history().len(), 3);
}

#[test]
fn what_the_app_would_ask_about_is_not_sent() {
    let server = Server::new(answer(b"ok"));
    let person = Person::new();
    let url = format!("http://127.0.0.1:{}", server.port);
    person.own("apis/shop/list.toml", &request("GET", &url));
    person.own("apis/shop/new.toml", &request("POST", &url));
    let hidden = format!(
        "{}[[headers]]\nname = \"X-HTTP-Method-Override\"\nvalue = \"DELETE\"",
        request("GET", &url)
    );
    person.own("apis/shop/hidden.toml", &hidden);
    let asks = format!(
        "{}[[headers]]\nname = \"X-Key\"\nvalue = \"{{{{key}}}}\"",
        request("GET", &url)
    );
    person.own("apis/shop/asks.toml", &asks);
    let live = "schema_version = 1\nenv = \"prod\"\nhosts = [\"127.0.0.1\"]\n[variables]\n\
                key = { secret = \"prompt\" }";
    person.own("environments/live.toml", live);
    let send = |request: &str, more: &[&str]| {
        let arguments = [&["send", request, "--environment", "live"], more].concat();
        person.run(&arguments)
    };
    for request in ["shop/new", "shop/hidden"] {
        send(request, &[]).refused("Send it in the app");
    }
    send("shop/asks", &[]).refused("it needs `key`");
    // There is no way to say yes to it.
    for yes in ["--yes", "-y", "--force", "--allow-changes-in"] {
        send("shop/new", &[yes]).refused("is not an option of send");
    }
    assert!(server.asked().is_empty());
    assert!(person.history().is_empty());
    // What only reads is not asked about.
    assert_eq!(send("shop/list", &[]).code, Some(0));
    assert_eq!(server.asked().len(), 1);
}

#[test]
fn nothing_of_a_team_is_sent_until_it_is_trusted_as_it_is() {
    let server = Server::new(answer(b"ok"));
    let person = Person::new();
    let url = format!("http://127.0.0.1:{}/{{{{who}}}}", server.port);
    person.teams("apis/shop/list.toml", &request("GET", &url));
    let says = |who: &str| format!("schema_version = 1\n[variables]\nwho = \"{who}\"");
    person.teams("environments/dev.toml", &says("team"));
    person.own("environments/dev.toml", &says("own"));
    person.own("environments/mine.toml", &says("mine"));
    let beside = [
        "send",
        "shop/list",
        "--repository",
        "shop",
        "--environment",
        "dev",
    ];

    person.run(&beside).refused("is not open in SpelaionAPI");
    person
        .run(&["list", "--repository", "shop"])
        .refused("is not open");
    let open = Folders::new(&person.personal());
    let team = open.open(&person.repository()).unwrap();
    // Open is not trusted.
    person.run(&beside).refused("Review it in the app");
    assert!(server.asked().is_empty());

    person.trust();
    let listed = person.run(&["list", "--repository", "shop/.spelaion"]);
    let lines: Vec<&str> = listed.text().lines().collect();
    assert_eq!(
        lines,
        ["request\tGET\tshop/list\tlist", "environment\t\tdev\tdev"]
    );
    assert_eq!(person.run(&beside).code, Some(0));
    // The person's of the same name is another one, and has to be said.
    let own = [
        "send",
        "shop/list",
        "--repository",
        "shop",
        "--own-environment",
        "dev",
    ];
    assert_eq!(person.run(&own).code, Some(0));
    let asked = server.asked();
    assert!(asked[0].starts_with("GET /team "), "{asked:?}");
    assert!(asked[1].starts_with("GET /own "), "{asked:?}");
    let not_there = [
        "send",
        "shop/list",
        "--repository",
        "shop",
        "--environment",
        "mine",
    ];
    person
        .run(&not_there)
        .refused("there is no environment `mine`");

    // It is told by where it is, and not by the id that it has inside the app.
    let whole = team.id_of("shop/list");
    person.run(&["send", &whole]).refused("there is no request");
    person
        .run(&["send", "shop/list"])
        .refused("there is no request");

    // A pull brings another address.
    person.teams("environments/dev.toml", &says("changed"));
    person.run(&beside).refused("Review it in the app");
    assert_eq!(server.asked().len(), 2);
    open.close(&team.id()).unwrap();
    person.trust();
    person.run(&beside).refused("is not open in SpelaionAPI");
    assert_eq!(server.asked().len(), 2);
}

#[test]
fn only_what_is_saved_can_be_named() {
    let person = Person::new();
    person.own(
        "apis/shop/list.toml",
        &request("GET", "http://nobody.invalid"),
    );
    write(
        &person.dir.path().join("out.toml"),
        &request("GET", "http://nobody.invalid"),
    );
    write(&person.dir.path().join("env.toml"), "schema_version = 1");
    for id in [
        "../../out",
        "shop/../../../out",
        "shop",
        "",
        "/shop/list",
        "shop/",
    ] {
        person.run(&["send", id]).refused("there is no request");
    }
    for id in ["../../env", "", "/env", "dev"] {
        let sent = person.run(&["send", "shop/list", "--environment", id]);
        sent.refused("there is no environment");
    }
    assert!(person.history().is_empty());
}

#[test]
fn what_is_not_understood_does_nothing() {
    let person = Person::new();
    for (arguments, why) in [
        (&["send"][..], "Say which request to send"),
        (&["send", "a", "b"], "sends one request"),
        (&["send", "a", "--environment"], "needs a value"),
        (
            &["send", "a", "--environment", "b", "--environment", "c"],
            "is there twice",
        ),
        (
            &["send", "a", "--own-environment", "b"],
            "is for a request of a --repository",
        ),
        (
            &[
                "send",
                "a",
                "--repository",
                ".",
                "--environment",
                "b",
                "--own-environment",
                "c",
            ],
            "in one environment",
        ),
        (&["list", "a"], "list takes no request"),
        (&["list", "--environment", "a"], "is not an option of list"),
        (&["list", "--repository", "nowhere"], "cannot be read"),
    ] {
        person.run(arguments).refused(why);
    }
    for arguments in [["list", "--help"], ["send", "-h"]] {
        assert_eq!(person.run(&arguments).code, Some(0));
    }
}
