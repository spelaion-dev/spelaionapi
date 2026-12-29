//! `spelaionapi check` as a CI runs it: how it ends, and what it writes.

use std::path::Path;
use std::process::{Command, Output};

/// With a personal folder where nothing loads: it is not read, so it changes nothing.
fn run(arguments: &[&str], at: &Path) -> Output {
    let personal = tempfile::tempdir().unwrap();
    for file in ["user.toml", "connection-types.toml"] {
        std::fs::write(personal.path().join(file), "= nonsense").unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_spelaionapi"))
        .args(arguments)
        .current_dir(at)
        .env(spelaionapi_core::USER_DIR_VARIABLE, personal.path())
        .output()
        .unwrap()
}

fn with(environment: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(".spelaion/environments");
    std::fs::create_dir_all(&folder).unwrap();
    let text = format!("schema_version = 1\n{environment}");
    std::fs::write(folder.join("e.toml"), text).unwrap();
    dir
}

#[test]
fn it_ends_as_a_ci_needs() {
    for (environment, plain, strict) in [
        ("env = \"prod\"", 0, 0),
        ("[variables]\npassword = \"hunter2\"", 0, 1),
        ("[tls]\nverify = false", 1, 1),
    ] {
        let dir = with(environment);
        for (arguments, code) in [
            (&["check"][..], plain),
            (&["check", "--strict"], strict),
            (&["check", "."], plain),
        ] {
            let ended = run(arguments, dir.path());
            assert_eq!(ended.status.code(), Some(code), "{ended:?} {environment}");
            let said = String::from_utf8(ended.stdout).unwrap();
            assert!(said.contains("0 requests and 1 environment in"), "{said}");
            assert!(!said.contains("hunter2"));
        }
    }
}

#[test]
fn what_cannot_be_looked_at_ends_apart() {
    let dir = tempfile::tempdir().unwrap();
    for arguments in [
        &["check"][..],
        &["check", "a", "b"],
        &["check", "--fix"],
        &["chek"],
        &[],
    ] {
        let ended = run(arguments, dir.path());
        assert_eq!(ended.status.code(), Some(2), "{arguments:?}");
        assert!(ended.stdout.is_empty() && !ended.stderr.is_empty());
    }
    for arguments in [&["--version"][..], &["--help"], &["check", "-h"]] {
        assert_eq!(run(arguments, dir.path()).status.code(), Some(0));
    }
}

/// Whoever runs it chooses the way to the repository, links too. What it says is by that way.
#[test]
fn it_looks_at_a_repository_wherever_it_is_reached_from() {
    let dir = with("[variables]\npassword = \"hunter2\"");
    let request = "schema_version = 1\nmethod = \"POST\"\nurl = \"https://a.test\"\n\
                   [body]\ntype = \"file\"\nfile = \"a.bin\"";
    let collection = dir.path().join(".spelaion/apis/c");
    std::fs::create_dir_all(&collection).unwrap();
    std::fs::write(collection.join("r.toml"), request).unwrap();
    std::fs::write(collection.join("a.bin"), "a").unwrap();
    let other = tempfile::tempdir().unwrap();
    let link = other.path().join("linked");
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path(), &link).unwrap();
    // A junction, which needs no permission.
    #[cfg(windows)]
    {
        let mut made = Command::new("cmd");
        made.args(["/C", "mklink", "/J"]).args([&link, dir.path()]);
        assert!(made.output().unwrap().status.success());
    }
    let mut from = vec![dir.path().to_path_buf(), link];
    if cfg!(windows) {
        let path = dir.path().to_str().unwrap();
        let shared = format!(r"\\localhost\{}${}", &path[..1], &path[2..]);
        // Only an administrator can use it: GitHub's runners are.
        match Path::new(&shared).is_dir() {
            true => from.push(shared.into()),
            false => assert!(std::env::var_os("CI").is_none()),
        }
    }
    for from in from {
        for (arguments, at) in [
            (vec!["check"], from.as_path()),
            (vec!["check", "."], &from),
            (vec!["check", from.to_str().unwrap()], other.path()),
        ] {
            let ended = run(&arguments, at);
            let said = String::from_utf8(ended.stdout).unwrap();
            assert_eq!(ended.status.code(), Some(0), "{arguments:?} {at:?}: {said}");
            assert!(said.contains("1 request and 1 environment in"), "{said}");
            // Where the system says that it really is, on Windows.
            assert!(!said.contains(r"\\?\"), "{said}");
            let given = arguments.get(1).copied().unwrap_or_default();
            assert!(said.starts_with(given), "{said}");
        }
    }
}
