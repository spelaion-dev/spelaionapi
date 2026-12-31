use std::fs::{self, File};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use super::*;

fn program() -> Program {
    Program {
        command: r"C:\Program Files\SpelaionAPI\spelaionapi.exe".to_owned(),
        args: vec!["mcp".to_owned()],
        is_found: true,
    }
}

/// What `client`'s file says after it is set up, when it said `before`.
fn after(client: McpClient, before: &str) -> Result<String, ClientFileError> {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("file");
    fs::write(&file, before).unwrap();
    let done = set_up(client, &file, &program());
    let now = fs::read_to_string(&file).unwrap();
    // Nothing is left beside it.
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    match done {
        Ok(()) => {
            assert_eq!(setup_of(client, &file, &program()), Setup::Ready);
            // Twice is as once.
            set_up(client, &file, &program()).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), now);
            Ok(now)
        }
        Err(error) => {
            assert_eq!(now, before, "it was changed and it failed");
            Err(error)
        }
    }
}

#[test]
fn a_client_with_no_file_gets_one_that_says_what_is_shown() {
    let home = tempfile::tempdir().unwrap();
    for system in [System::Windows, System::MacOs, System::Linux] {
        for client in McpClient::ALL {
            let folder = home.path().join(format!("{system:?}{client:?}"));
            let file = ClientFolders::under(&folder, system).file_of(client);
            // The folder of a client that is not there is not made.
            assert_eq!(setup_of(client, &file, &program()), Setup::NoClient);
            let error = set_up(client, &file, &program()).unwrap_err();
            assert_eq!(error, ClientFileError::NoFolder);
            assert!(!file.parent().unwrap().exists());
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            assert_eq!(setup_of(client, &file, &program()), Setup::NotThere);
            set_up(client, &file, &program()).unwrap();
            assert_eq!(setup_of(client, &file, &program()), Setup::Ready);
            let said = fs::read_to_string(&file).unwrap();
            assert_eq!(said, client.by_hand(&program()), "{client:?}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(&file).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o600);
            }
        }
    }
}

#[test]
fn what_is_written_by_hand_is_as_each_client_reads_it() {
    assert_eq!(
        McpClient::ClaudeCode.by_hand(&program()),
        r#"{
  "mcpServers": {
    "spelaionapi": {
      "type": "stdio",
      "command": "C:\\Program Files\\SpelaionAPI\\spelaionapi.exe",
      "args": [
        "mcp"
      ]
    }
  }
}
"#
    );
    assert!(!McpClient::Cursor.by_hand(&program()).contains("type"));
    let toml = McpClient::Codex.by_hand(&program());
    assert!(
        toml.starts_with("[mcp_servers.spelaionapi]\ncommand = "),
        "{toml}"
    );
}

#[test]
fn all_the_rest_of_a_json_stays_as_it_is_written() {
    let before = "\u{feff}{\r\n\t\"theme\" : \"dark\",\r\n\t\"n\": 1.50e3,\r\n\t\"mcpServers\": {\r\n\t\t\"other\": { \"env\": {\"KEY\": \"a \\\" } b\"} }\r\n\t},\r\n\t\"last\": [ 1,2 ]\r\n}\r\n";
    let now = after(McpClient::Cursor, before).unwrap();
    let ours = "\r\n\t\t\"spelaionapi\": {";
    let at = now.find(ours).unwrap() - 1;
    let end = at + now[at..].find("]\r\n\t\t}").unwrap() + "]\r\n\t\t}".len();
    assert_eq!(format!("{}{}", &now[..at], &now[end..]), before);
    assert!(!now.replace("\r\n", "").contains('\n'), "{now:?}");
}

#[test]
fn a_json_takes_our_entry_however_it_is_written() {
    for before in [
        "",
        " \n",
        "{}",
        "{ }\n",
        r#"{"mcpServers":{}}"#,
        r#"{"a":true,"mcpServers":{"b":{"command":"c"}}}"#,
        r#"{"a":[{"mcpServers":{}}],"b":null}"#,
        "{\n  \"mcpServers\": {\n  }\n}",
        // The last of two is the one that counts.
        r#"{"mcpServers":{"a":{}},"mcpServers":{"b":{}}}"#,
        r#"{"mcp\u0053ervers":{"b":{}}}"#,
        r#"{"mcpServers":{"spelaionapi":"none"}}"#,
        r#"{"mcpServers":{"spelaionapi":{"command":"old","args":[1]}}}"#,
    ] {
        after(McpClient::ClaudeCode, before).unwrap_or_else(|error| panic!("{before}: {error}"));
    }
}

#[test]
fn what_the_person_added_to_our_entry_stays() {
    let json = r#"{"mcpServers": {"spelaionapi": {"command": "old", "args": [], "env": {"SPELAION_USER_DIR": "x"}}}}"#;
    let now = after(McpClient::ClaudeDesktop, json).unwrap();
    let now: serde_json::Value = serde_json::from_str(&now).unwrap();
    let ours = &now["mcpServers"]["spelaionapi"];
    assert_eq!(ours["env"]["SPELAION_USER_DIR"], "x");

    // In the order and the lines that they had.
    let json = "{\n  \"mcpServers\": {\n    \"spelaionapi\": {\n      \"env\": { \"Z\": \"1\", \"A\": \"2\" },\n      \"command\": \"old\",\n      \"disabled\": false\n    }\n  }\n}\n";
    let now = after(McpClient::Windsurf, json).unwrap();
    let command = serde_json::to_string(&program().command).unwrap();
    let expected = json.replace("\"old\"", &command).replace(
        "false\n",
        "false,\n      \"args\": [\n        \"mcp\"\n      ]\n",
    );
    assert_eq!(now, expected);

    let toml =
        "[mcp_servers.spelaionapi]\ncommand = \"old\" # mine\nargs = []\nstartup_timeout_sec = 9\n";
    let now = after(McpClient::Codex, toml).unwrap();
    assert!(now.contains("spelaionapi.exe' # mine\n"), "{now}");
    assert!(now.contains("startup_timeout_sec = 9\n"), "{now}");
}

#[test]
fn all_the_rest_of_a_toml_stays_as_it_is_written() {
    let before = "# mine\r\nmodel = 'x'   # that one\r\n\r\n[mcp_servers.other]\r\ncommand = \"o\"\r\nenv = { KEY = \"v\" }\r\n\r\n[ui]\r\na=1\r\n";
    let now = after(McpClient::Codex, before).unwrap();
    let at = now.find("\r\n[mcp_servers.spelaionapi]").unwrap();
    let end = at + now[at..].find("[\"mcp\"]\r\n").unwrap() + "[\"mcp\"]\r\n".len();
    assert_eq!(format!("{}{}", &now[..at], &now[end..]), before);
    // Its servers in one line are servers too.
    after(
        McpClient::Codex,
        "mcp_servers = { other = { command = 'o' } }\n",
    )
    .unwrap();
}

#[test]
fn a_file_that_is_not_as_it_has_to_be_is_left_alone_and_not_quoted() {
    let secret = "sk-secret";
    for (client, before, line) in [
        (
            McpClient::Cursor,
            format!("{{\n\"a\": {secret}\n}}"),
            Some(2),
        ),
        (McpClient::Cursor, format!("{{\n// {secret}\n}}"), Some(2)),
        (McpClient::Cursor, format!("[\"{secret}\"]"), None),
        (
            McpClient::Cursor,
            format!("{{\"mcpServers\": [\"{secret}\"]}}"),
            None,
        ),
        (McpClient::Codex, format!("a = 1\nb = {secret}\n"), Some(2)),
        (
            McpClient::Codex,
            format!("mcp_servers = \"{secret}\""),
            None,
        ),
        (
            McpClient::Codex,
            format!("[[mcp_servers]]\na = \"{secret}\""),
            None,
        ),
    ] {
        let error = after(client, &before).unwrap_err();
        let expected = match line {
            Some(line) => ClientFileError::NotValid { line },
            None => ClientFileError::Unexpected,
        };
        assert_eq!(error, expected, "{before}");
        assert!(!format!("{error} {error:?}").contains(secret));
    }
}

#[test]
fn a_program_that_moved_is_told_from_one_that_is_right() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("file");
    for client in McpClient::ALL {
        let _ = fs::remove_file(&file);
        set_up(client, &file, &program()).unwrap();
        let mut moved = program();
        moved.command = "/opt/other/spelaionapi".to_owned();
        assert_eq!(setup_of(client, &file, &moved), Setup::Different);
        set_up(client, &file, &moved).unwrap();
        assert_eq!(setup_of(client, &file, &moved), Setup::Ready);
    }
}

#[test]
fn an_entry_that_was_turned_off_is_told_and_stays_so() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("file");
    for (client, off) in [
        (McpClient::Windsurf, "\"disabled\": true"),
        (McpClient::ClaudeDesktop, "\"enabled\": false"),
        (McpClient::Codex, "enabled = false"),
    ] {
        let says = if client == McpClient::Codex {
            format!("[mcp_servers.spelaionapi]\ncommand = 'old'\n{off}\n")
        } else {
            format!("{{\"mcpServers\": {{\"spelaionapi\": {{\"command\": \"old\", {off}}}}}}}")
        };
        fs::write(&file, says).unwrap();
        assert_eq!(setup_of(client, &file, &program()), Setup::Different);
        // It is not turned on by who only puts its program right.
        set_up(client, &file, &program()).unwrap();
        assert_eq!(setup_of(client, &file, &program()), Setup::TurnedOff);
        assert!(fs::read_to_string(&file).unwrap().contains(off));
    }
}

#[test]
fn a_file_that_can_only_be_read_is_left_alone() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("file");
    fs::write(&file, "{}").unwrap();
    let usual = fs::metadata(&file).unwrap().permissions();
    let mut only_read = usual.clone();
    only_read.set_readonly(true);
    fs::set_permissions(&file, only_read).unwrap();
    let error = set_up(McpClient::Cursor, &file, &program()).unwrap_err();
    assert!(matches!(error, ClientFileError::NotWritten(_)), "{error:?}");
    assert_eq!(fs::read_to_string(&file).unwrap(), "{}");
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    // Windows does not delete it as it is.
    fs::set_permissions(&file, usual).unwrap();
}

/// A new file of `file` that the app numbered `app` would be writing.
fn new_file_of(file: &Path, app: u32) -> PathBuf {
    let name = file.file_name().unwrap().to_str().unwrap();
    file.with_file_name(format!(".{name}.{app}-0.spelaion-tmp"))
}

/// As if it had been written two minutes ago: a recent one stays, but on Windows.
fn make_old(file: &Path) {
    let file = File::options().write(true).open(file).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(120))
        .unwrap();
}

/// Waits until `is_so`, for a time that no computer takes.
fn wait_until(is_so: &dyn Fn() -> bool) -> bool {
    let start = std::time::Instant::now();
    // Once it is so it is not looked at again: looking can be asking the app for something.
    while !is_so() {
        if start.elapsed() > Duration::from_secs(30) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Whether what `leave` leaves, `left`, goes the first time that it is asked for. On Windows an
/// antivirus opens each new file for a moment, and one that somebody has open stays until the next
/// time: there are a few tries, each a first time and with more time for whoever has it open.
fn goes_at_once(leave: &dyn Fn(), ask: &dyn Fn(), left: &Path) -> bool {
    let is_gone = || {
        ask();
        !left.exists()
    };
    (0..20).any(|before| {
        leave();
        std::thread::sleep(Duration::from_millis(50) * before);
        let is_at_once = is_gone();
        assert!(is_at_once || wait_until(&is_gone), "it stays");
        is_at_once
    })
}

/// It has all that the file says, keys too.
#[test]
fn what_an_app_that_ended_halfway_left_is_deleted() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("mcp.json");
    let (this, other) = (std::process::id(), std::process::id() + 1);
    let left = new_file_of(&file, other);
    let writing = new_file_of(&file, other + 1);
    let named = |name: &str| folder.path().join(name);
    let stay = [
        writing.clone(),
        // Of this app, which has not ended.
        new_file_of(&file, this),
        new_file_of(&named("other.json"), other),
        named(".mcp.json.mine.spelaion-tmp"),
        named(".mcp.json.2026-12-30.spelaion-tmp"),
        named(".mcp.json.12.spelaion-tmp"),
        named(".mcp.json.12-.spelaion-tmp"),
        named("mcp.json.bak"),
    ];
    for one in &stay {
        fs::write(one, "{}").unwrap();
        make_old(one);
    }
    let folder_there = new_file_of(&file, other + 3);
    fs::create_dir(&folder_there).unwrap();
    let link = new_file_of(&file, other + 2);
    #[cfg(unix)]
    std::os::unix::fs::symlink(named("mcp.json.bak"), &link).unwrap();
    // A link to a file asks for a permission there, and one to a folder does not.
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&link, &folder_there])
            .stdout(std::process::Stdio::null())
            .status();
        assert!(made.unwrap().success());
    }
    let stay = [stay.as_slice(), &[link, folder_there]].concat();
    let other_app = File::options().write(true).open(&writing).unwrap();
    #[cfg(not(windows))]
    other_app.lock().unwrap();

    let set_up = || set_up(McpClient::Cursor, &file, &program()).unwrap();
    let look = || assert_eq!(setup_of(McpClient::Cursor, &file, &program()), Setup::Ready);
    // The second one finds our entry as it has to be. After it nobody asks for it again, and the page
    // only looks.
    for (ask, has_ours) in [
        (&set_up as &dyn Fn(), false),
        (&set_up, true),
        (&look, true),
    ] {
        let leave = || {
            fs::write(&left, "{}").unwrap();
            if cfg!(not(windows)) {
                // It may be of an app that locks nothing.
                ask();
                assert!(left.exists());
                make_old(&left);
            }
            if !has_ours {
                fs::remove_file(&file).unwrap_or_default();
            }
        };
        assert!(goes_at_once(&leave, ask, &left));
        for one in &stay {
            assert!(one.exists(), "{}", one.display());
        }
    }
    drop(other_app);
    // The first try is with the one that the other app had open.
    let leave = || {
        if !writing.exists() {
            fs::write(&writing, "{}").unwrap();
            make_old(&writing);
        }
    };
    assert!(goes_at_once(&leave, &look, &writing));
}

/// On Windows and on macOS, `mcp.json` is the file that the disk calls `MCP.json`.
#[test]
fn what_was_left_goes_whatever_the_capitals_of_its_name_are() {
    let folder = tempfile::tempdir().unwrap();
    let named = |name: &str| folder.path().join(name);
    fs::write(named("MCP.json"), "{}").unwrap();
    let other = std::process::id() + 1;
    for (asked, left) in [
        ("mcp.json", "mcp.json"),
        ("mcp.json", "MCP.json"),
        ("MCP.json", "mcp.json"),
    ] {
        let left = new_file_of(&named(left), other);
        let leave = || {
            fs::write(&left, "{}").unwrap();
            make_old(&left);
        };
        let ask = || {
            setup_of(McpClient::Cursor, &named(asked), &program());
        };
        assert!(goes_at_once(&leave, &ask, &left), "{asked}");
    }
    assert!(named("MCP.json").exists());
}

/// A network disk can have no locks: then an app that is writing cannot be told from one that ended.
#[test]
fn what_is_recent_stays_longer_where_nothing_can_be_locked() {
    let no_locks = || Err(TryLockError::Error(io::ErrorKind::Unsupported.into()));
    let minutes = |n: u64| Duration::from_secs(n * 60);
    assert!(!nobody_has_it(no_locks(), minutes(0)));
    assert!(!nobody_has_it(no_locks(), minutes(59)));
    assert!(nobody_has_it(no_locks(), minutes(61)));
    assert!(!nobody_has_it(Ok(()), minutes(0)));
    assert!(nobody_has_it(Ok(()), minutes(2)));
    assert!(!nobody_has_it(Err(TryLockError::WouldBlock), minutes(600)));
}

/// Where the tests that need another app say which file it writes.
const WRITES: &str = "SPELAION_TEST_WRITES";

/// Another app, which runs only `test`: that one does nothing when this variable is not there. What
/// it fails with is seen.
fn other_app(test: &str, file: &Path) -> std::process::Child {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("mcp_clients::tests::{test}")])
        .arg("--nocapture")
        .env(WRITES, file)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn an_app_that_never_ends_writing() {
    let Some(file) = std::env::var_os(WRITES).map(PathBuf::from) else {
        return;
    };
    let _ = replace(&file, Some("{}"), "{\"new\": 1}", || {
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

#[test]
fn what_another_app_is_writing_is_left_alone_until_it_is_killed() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("mcp.json");
    fs::write(&file, "{}").unwrap();
    let mut other = other_app("an_app_that_never_ends_writing", &file);
    let left = new_file_of(&file, other.id());
    // It is locked before anything is written in it.
    let is_written = || fs::metadata(&left).is_ok_and(|left| left.len() > 0);
    let began = wait_until(&is_written);
    if began {
        make_old(&left);
    }
    let look = || setup_of(McpClient::Cursor, &file, &program());
    let (seen, stayed) = (look(), left.exists());
    other.kill().unwrap();
    other.wait().unwrap();
    assert!(began, "the other app wrote nothing");
    assert_eq!((seen, stayed), (Setup::NotThere, true));
    // The system may take a moment to close what it had open.
    let is_gone = || {
        look();
        !left.exists()
    };
    assert!(wait_until(&is_gone), "it stays");
    assert_eq!(fs::read_to_string(&file).unwrap(), "{}");
}

/// As SpelaionDB and SpelaionSSH do, which lock nothing.
#[test]
fn an_app_that_writes_all_the_time() {
    let Some(file) = std::env::var_os(WRITES).map(PathBuf::from) else {
        return;
    };
    let start = std::time::Instant::now();
    let (mut now, mut written) = ("{}".to_owned(), 0);
    for n in 0.. {
        if start.elapsed() > Duration::from_secs(3) {
            break;
        }
        let new = format!("{{\"n\": {n}}}");
        match atomic::replace(&file, new.as_bytes(), NewFileMode::OwnerOnly) {
            Ok(()) => (now, written) = (new, written + 1),
            // Whoever looks may have it open for an instant.
            Err(_) if cfg!(windows) => {}
            Err(error) => panic!("after {written}: {error}"),
        }
        let says = fs::read_to_string(&file);
        assert_eq!(says.ok(), Some(now.clone()), "after {written}");
    }
    assert!(written > 0);
}

#[test]
fn a_file_is_not_lost_by_looking_at_it_while_another_app_writes_it() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("mcp.json");
    fs::write(&file, "{}").unwrap();
    let mut other = other_app("an_app_that_writes_all_the_time", &file);
    let has_ended = AtomicBool::new(false);
    let ended = std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !has_ended.load(Ordering::Relaxed) {
                    setup_of(McpClient::Cursor, &file, &program());
                }
            });
        }
        let ended = other.wait();
        has_ended.store(true, Ordering::Relaxed);
        ended.unwrap()
    });
    assert!(ended.success(), "a write failed, or the file was lost");
    assert!(file.exists());
}

#[test]
fn a_file_that_changes_while_the_new_one_is_written_is_left_as_it_is_now() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("file");
    for (before, now) in [
        (Some("{}"), Some("{\"theirs\": 1}")),
        (None, Some("{}")),
        (Some("{}"), None),
    ] {
        let _ = fs::remove_file(&file);
        let says = |text: Option<&str>| match text {
            Some(text) => fs::write(&file, text).unwrap(),
            None => fs::remove_file(&file).unwrap_or_default(),
        };
        says(before);
        let error = replace(&file, before, "ours", || says(now)).unwrap_err();
        assert_eq!(error, ClientFileError::Changed);
        assert_eq!(fs::read_to_string(&file).ok().as_deref(), now);
        let beside = fs::read_dir(folder.path()).unwrap().count();
        assert_eq!(beside, usize::from(now.is_some()));
    }
    fs::write(&file, "{}").unwrap();
    replace(&file, Some("{}"), "ours", || {}).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "ours");
}

#[test]
fn a_program_that_was_not_found_is_not_written() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("file");
    let mut program = program();
    program.is_found = false;
    let error = set_up(McpClient::Cursor, &file, &program).unwrap_err();
    assert_eq!(error, ClientFileError::NoProgram);
    assert!(!file.exists());
}

#[cfg(unix)]
#[test]
fn a_file_that_is_a_link_stays_one_and_keeps_its_mode() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let folder = tempfile::tempdir().unwrap();
    let (real, link) = (folder.path().join("real"), folder.path().join("link"));
    fs::write(&real, "{}").unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
    symlink(&real, &link).unwrap();
    set_up(McpClient::Cursor, &link, &program()).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(
        fs::metadata(&real).unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert_eq!(setup_of(McpClient::Cursor, &real, &program()), Setup::Ready);
}

#[test]
fn the_claude_of_the_store_has_its_file_in_its_own_place() {
    let home = tempfile::tempdir().unwrap();
    let folders = ClientFolders::under(home.path(), System::Windows);
    let usual = folders.file_of(McpClient::ClaudeDesktop);
    assert!(usual.starts_with(home.path().join("AppData").join("Roaming")));
    let store = home
        .path()
        .join("AppData/Local/Packages/Claude_abc/LocalCache/Roaming/Claude");
    fs::create_dir_all(&store).unwrap();
    assert!(
        folders
            .file_of(McpClient::ClaudeDesktop)
            .starts_with(&store)
    );
}

#[test]
fn the_program_beside_the_app_goes_before_the_one_of_the_path() {
    let folder = tempfile::tempdir().unwrap();
    let (beside, other) = (folder.path().join("app"), folder.path().join("other"));
    fs::create_dir_all(&beside).unwrap();
    fs::create_dir_all(&other).unwrap();
    let app = beside.join("app.exe");
    let path = std::env::join_paths([Path::new("relative"), &other]).unwrap();
    let find = || find_program(Some(&app), None, Some(&path), System::Windows);
    let nothing = find();
    assert_eq!(
        (nothing.command.as_str(), nothing.is_found),
        ("spelaionapi", false)
    );
    fs::write(other.join("spelaionapi.exe"), "").unwrap();
    assert!(Path::new(&find().command).starts_with(&other));
    fs::write(beside.join("spelaionapi.exe"), "").unwrap();
    assert!(Path::new(&find().command).starts_with(&beside));
}

/// Its start puts its own folder first in the `PATH`, and the program is there too.
#[test]
fn the_program_inside_an_app_image_is_never_given() {
    let folder = tempfile::tempdir().unwrap();
    let mounted = folder.path().join("mount_1");
    let inside = mounted.join("usr/bin");
    // Its name only starts as the other's.
    let other = folder.path().join("mount_12");
    for one in [&inside, &other] {
        fs::create_dir_all(one).unwrap();
        fs::write(one.join("spelaionapi"), "").unwrap();
    }
    let app = inside.join("spelaionapi-desktop");
    let round = other.join("../mount_1/usr/bin");
    let find = |app: &Path, mounted: &Path, folders: &[&Path]| {
        let path = std::env::join_paths(folders).unwrap();
        find_program(Some(app), Some(mounted), Some(&path), System::Linux)
    };
    for folders in [&[&*inside][..], &[&*inside, &*round], &[]] {
        let found = find(&app, &mounted, folders);
        assert!(!found.is_found, "{found:?}");
        assert_eq!(found.command, "spelaionapi");
    }
    let found = find(&app, &mounted, &[&inside, &round, &other]);
    assert!(Path::new(&found.command).starts_with(&other), "{found:?}");
    // The AppImage is another program, which started this one: it stays where it is.
    let installed = other.join("spelaionapi-desktop");
    let found = find(&installed, &mounted, &[&inside]);
    assert!(Path::new(&found.command).starts_with(&other), "{found:?}");
    // One that says nothing takes nothing away.
    assert!(find(&installed, Path::new(""), &[]).is_found);
}

/// The new one inherits the `PATH` of the one before, whose folder is there while it is open.
#[test]
fn the_app_image_from_before_an_update_is_not_given_either() {
    let folder = tempfile::tempdir().unwrap();
    let [new, old, extracted, installed] = [
        ".mount_SpelaiNEW/usr/bin",
        ".mount_SpelaiOLD/usr/bin",
        "appimage_extracted_0123/usr/bin",
        "bin",
    ]
    .map(|one| {
        let one = folder.path().join(one);
        fs::create_dir_all(&one).unwrap();
        fs::write(one.join("spelaionapi"), "").unwrap();
        one
    });
    let find = |mounted: Option<&Path>, folders: &[&PathBuf]| {
        let path = std::env::join_paths(folders).unwrap();
        let app = new.join("spelaionapi-desktop");
        find_program(Some(&app), mounted, Some(&path), System::Linux)
    };
    let mounted = folder.path().join(".mount_SpelaiNEW");
    for mounted in [Some(&*mounted), None] {
        let found = find(mounted, &[&new, &old, &extracted]);
        assert!(!found.is_found, "{found:?}");
        let found = find(mounted, &[&new, &old, &extracted, &installed]);
        assert!(
            Path::new(&found.command).starts_with(&installed),
            "{found:?}"
        );
    }
}

#[test]
fn what_macos_has_only_while_the_app_is_open_is_known() {
    for (file, is_it) in [
        (
            "/Volumes/SpelaionAPI/SpelaionAPI.app/Contents/MacOS/spelaionapi",
            true,
        ),
        (
            "/private/var/folders/x/T/AppTranslocation/1-2/d/SpelaionAPI.app/Contents/MacOS/spelaionapi",
            true,
        ),
        (
            "/Applications/SpelaionAPI.app/Contents/MacOS/spelaionapi",
            false,
        ),
        (
            "/Volumes/Work/Applications/SpelaionAPI.app/Contents/MacOS/spelaionapi",
            false,
        ),
        ("/Volumes/Work/bin/spelaionapi", false),
        (
            "/Volumes/SpelaionAPI 1/SpelaionAPI.app/Contents/MacOS/spelaionapi",
            true,
        ),
        (
            "/Volumes/Work/SpelaionAPI.app/Contents/MacOS/spelaionapi",
            false,
        ),
        ("/usr/local/bin/spelaionapi", false),
    ] {
        assert_eq!(program::is_of_a_download(Path::new(file)), is_it, "{file}");
    }
}
