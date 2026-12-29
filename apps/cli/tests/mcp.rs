//! `spelaionapi mcp` as an agent's program starts it: a line for each message, and nothing else on
//! its standard output.

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Command, Stdio};

const PROGRAM: &str = env!("CARGO_BIN_EXE_spelaionapi");

#[test]
fn it_talks_on_standard_input_and_output_and_ends_with_its_client() {
    let personal = tempfile::tempdir().unwrap();
    let mut program = Command::new(PROGRAM)
        .arg("mcp")
        .env("SPELAION_USER_DIR", personal.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = program.stdin.take().unwrap();
    let mut from = BufReader::new(program.stdout.take().unwrap()).lines();
    let mut say = |message: &str| writeln!(to, "{message}").unwrap();
    let mut hear = || from.next().unwrap().unwrap();

    say(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"a-test","version":"1"}}}"#,
    );
    let hello = hear();
    assert!(hello.contains(r#""name":"spelaionapi""#), "{hello}");
    say(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    say(
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_requests","arguments":{}}}"#,
    );
    let listed = hear();
    // Nobody has said that agents can use anything.
    assert!(listed.contains(r#"\"requests\":[]"#), "{listed}");
    drop(to);
    assert!(from.next().is_none());
    assert!(program.wait().unwrap().success());
    assert!(personal.path().join("api/audit.db").exists());
}

#[test]
fn with_no_place_for_its_audit_it_does_not_start() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("a-file");
    std::fs::write(&file, "").unwrap();
    let output = Command::new(PROGRAM)
        .arg("mcp")
        .env("SPELAION_USER_DIR", &file)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("the audit"), "{said}");
}

#[test]
fn it_takes_no_arguments() {
    let output = Command::new(PROGRAM).args(["mcp", "extra"]).output();
    let output = output.unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}
