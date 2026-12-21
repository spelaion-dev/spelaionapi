//! The built program, run as a person runs it.

use std::process::{Command, Output};

fn run(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_spelaionapi"))
        .args(arguments)
        .output()
        .expect("the program starts")
}

#[test]
fn says_its_version() {
    let output = run(&["--version"]);
    assert!(output.status.success());
    let printed = String::from_utf8(output.stdout).expect("UTF-8");
    assert_eq!(
        printed.trim_end(),
        format!("spelaionapi {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn refuses_what_it_does_not_know() {
    for arguments in [&[][..], &["send"][..], &["--version", "extra"][..]] {
        let output = run(arguments);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        assert!(output.stdout.is_empty(), "{arguments:?}");
        assert!(!output.stderr.is_empty(), "{arguments:?}");
    }
}
