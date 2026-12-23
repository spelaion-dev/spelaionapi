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
