//! What the real shells make of a command, which is what `curl` reads and writes. This program
//! is the `curl` of those commands: called with `SHOWS_ITS_WORDS` set, it writes its words. So
//! it has a `main` of its own, and no harness that would read them.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use spelaionapi_core::collections::{Body, Content, Row};
use spelaionapi_core::curl::{Secrets, Shell, copy_as_curl, read_curl};
use spelaionapi_core::send::Draft;

const SHOWS: &str = "SHOWS_ITS_WORDS";

fn main() {
    if std::env::var_os(SHOWS).is_some() {
        let mut whole = String::from("\u{2}");
        for word in std::env::args().skip(1) {
            let _ = write!(whole, "{word}\u{1}");
        }
        std::io::stdout().write_all(whole.as_bytes()).unwrap();
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut asked = Vec::new();
    for (shell, program) in shells() {
        if !is_there(program) {
            println!("curl_shells: NOT TESTED with {program}: it is not in this machine");
            continue;
        }
        what_is_written_is_what_the_shell_reads(shell, program, dir.path());
        what_is_read_is_what_the_shell_reads(shell, program, dir.path());
        asked.push(program);
    }
    assert!(!asked.is_empty(), "no shell to ask");
    println!("curl_shells: {} read as this does", asked.join(", "));
}

fn shells() -> Vec<(Shell, &'static str)> {
    if cfg!(windows) {
        vec![
            (Shell::Cmd, "cmd"),
            (Shell::PowerShell, "powershell"),
            (Shell::PowerShell, "pwsh"),
        ]
    } else {
        vec![
            (Shell::Bash, "bash"),
            (Shell::Bash, "sh"),
            (Shell::PowerShell, "pwsh"),
        ]
    }
}

fn is_there(program: &str) -> bool {
    let mut asks = Command::new(program);
    match program {
        "cmd" => asks.args(["/C", "exit"]),
        "powershell" | "pwsh" => asks.args(["-NoProfile", "-Command", "exit"]),
        _ => asks.args(["-c", "exit"]),
    };
    asks.stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Whether `program` reads `\u` inside `$'…'`, as browsers write it. The bash of macOS is the 3.2,
/// of before it.
fn reads_unicode_escapes(program: &str) -> bool {
    let asks = Command::new(program)
        .args(["-c", r"printf %s $'\u0041'"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    asks.stdout == b"A"
}

/// The words that this program is given when `shell` runs `text`, which starts with `curl`.
fn asked(shell: Shell, program: &str, text: &str, dir: &Path) -> Vec<String> {
    let own = std::env::current_exe().unwrap().display().to_string();
    let (name, called) = match shell {
        Shell::Bash => ("curl", format!("'{own}'")),
        Shell::PowerShell => ("curl.exe", format!("& '{own}'")),
        Shell::Cmd => ("curl", format!("\"{own}\"")),
    };
    let text = text.replacen(name, &called, 1);
    let mut asks = Command::new(program);
    asks.env(SHOWS, "1").env("TOKEN", "never");
    let mut given = String::new();
    match shell {
        Shell::Bash => {
            asks.arg("-c").arg(&text);
        }
        Shell::PowerShell => {
            let script = dir.join("asked.ps1");
            // Windows PowerShell reads a file as UTF-8 only with this at its start.
            std::fs::write(&script, format!("\u{feff}{text}\n")).unwrap();
            asks.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(&script);
        }
        Shell::Cmd => {
            // As if it was pasted: a file has other rules for `%`.
            asks.args(["/Q", "/D", "/K", "prompt $H"]);
            given = format!("{}\r\nexit\r\n", text.replace('\n', "\r\n"));
        }
    }
    let mut asks = asks
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    asks.stdin
        .take()
        .unwrap()
        .write_all(given.as_bytes())
        .unwrap();
    let out = asks.wait_with_output().unwrap();
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    // `cmd` writes its own things around.
    let start = out.find('\u{2}').expect("the words of a program") + 1;
    let end = out.rfind('\u{1}').map_or(start, |at| at + 1);
    let words = out[start..end].split_terminator('\u{1}');
    words.map(str::to_owned).collect()
}

/// Texts that some shell reads otherwise.
fn nasty(shell: Shell) -> Vec<String> {
    let mut all: Vec<String> = [
        "it's \"quoted\" \\",
        "ends in slashes \\\\",
        "C:\\a b\\\\\"c\\\"",
        "$TOKEN ${TOKEN} $(id) `id` $'x' !x!",
        "%TOKEN% %C3%B1 100% ^ & | < > ( ) * ? ~",
        "ñ ’typographic‘ “quotes”",
        "{\"a\": [1, {\"b\": \"c\\\\ \\\"d\\\"\"}], \"e\": null}",
        "# ; @ , = [x] {y} {{z}}",
        "\"\"",
    ]
    .map(str::to_owned)
    .into();
    if shell == Shell::Cmd {
        // It reads what this test gives it in the console's code page, and what is pasted not.
        for text in &mut all {
            text.retain(|letter| letter.is_ascii());
        }
    }
    all.push("two\nlines\n\t\"and\" 'three'".to_owned());
    all
}

fn what_is_written_is_what_the_shell_reads(shell: Shell, program: &str, dir: &Path) {
    let all = nasty(shell);
    let mut draft = Draft {
        method: "PUT".into(),
        address: "https://a.test/b?c=%C3%B1&d=[1]".into(),
        ..Draft::default()
    };
    let one_line = all.iter().filter(|text| !text.contains('\n'));
    draft.headers = one_line
        .enumerate()
        .map(|(n, text)| Row::new(format!("X-{n}"), text.as_str()))
        .collect();
    draft.headers.push(Row::new("X-Nothing", ""));
    let mut expected = vec![
        "--globoff".to_owned(),
        draft.address.clone(),
        "--request".into(),
        "PUT".into(),
        "--header".into(),
        "Content-Type: text/plain; charset=utf-8".into(),
    ];
    for row in &draft.headers {
        let written = match row.value.as_deref().unwrap() {
            "" => format!("{};", row.name),
            value => format!("{}: {value}", row.name),
        };
        expected.extend(["--header".to_owned(), written]);
    }
    expected.push("--data-raw".into());
    for text in all {
        draft.body = Some(Body::Text(Content::Text {
            text: text.clone(),
            variables: false,
        }));
        let copied = copy_as_curl(&draft, None, shell, Secrets::Shown).unwrap();
        let given = asked(shell, program, &copied.text, dir);
        let expected: Vec<String> = expected.iter().cloned().chain([text]).collect();
        assert_eq!(given, expected, "{program} read\n{}", copied.text);
    }
}

/// Commands as people and browsers write them. Each has the address and one `--data-raw`.
fn what_is_read_is_what_the_shell_reads(shell: Shell, program: &str, dir: &Path) {
    let texts: &[&str] = match (shell, program) {
        (Shell::Bash, "sh") => &[
            r#"curl http://a --data-raw 'it'\''s "x"'"#,
            r#"curl http://a --data-raw "it's \"x\" \$x \\ \n""#,
        ],
        (Shell::Bash, _) => &[
            r#"curl http://a --data-raw 'it'\''s "x"'"#,
            r#"curl http://a --data-raw "it's \"x\" \$x \\ \n""#,
            r"curl http://a --data-raw $'\'a\' \u00f1 \xc3\xb1 \\ \n\t\x21\041\q'",
            "curl http://a \\\n  --data-raw a\\ b\\\nc'd'\"e\"",
            "curl http://a --data-raw 'x' # a comment",
        ],
        (Shell::PowerShell, "powershell") => &[
            r#"curl.exe http://a --data-raw '{\"a\": \"it''s \\\"b\\\"\"}'"#,
            "curl.exe http://a `\n  --data-raw \"it's `$x ``\"",
            "curl.exe http://a --data-raw @'\n{\\\"a\\\": 'b'}\n'@",
        ],
        (Shell::PowerShell, _) => &[
            r#"curl.exe http://a --data-raw '{"a": "it''s \"b\""}'"#,
            "curl.exe http://a `\n  --data-raw \"it's `$x `` \"\"y\"\"\"",
            "curl.exe http://a --data-raw @'\n{\"a\": 'b'}\n'@",
        ],
        (Shell::Cmd, _) => &[
            r#"curl http://a --data-raw "{\"a\": \"it's \\\"b\\\"\"}""#,
            "curl ^\"http://a^\" ^\n  --data-raw ^\"^{^\\^\"a^\\^\":^%^20^\\^\"b ^& c^\\^\"^}^\n\nd^\"",
            r#"curl http://a --data-raw "a ^& b ""c"" 100%""#,
        ],
    };
    // Only there: a bash that is new enough and does not read it as this does must fail.
    let old_bash =
        cfg!(target_os = "macos") && program == "bash" && !reads_unicode_escapes(program);
    if old_bash {
        println!("curl_shells: `\\u` NOT TESTED with {program}: it is too old to read it");
    }
    for text in texts {
        let mut text = text.replace("--data-raw", "-H Content-Type:text/plain --data-raw");
        if old_bash {
            text = text.replace(r"\u00f1 ", "");
        }
        let given = asked(shell, program, &text, dir);
        let pasted = read_curl(&text, Some(shell)).unwrap();
        let read = match pasted.body {
            Some(
                Body::Text(Content::Text { text, .. }) | Body::Json(Content::Text { text, .. }),
            ) => text,
            _ => panic!("no text in {text}"),
        };
        assert_eq!(given.last(), Some(&read), "{program} read\n{text}");
        assert_eq!(given[0], pasted.address, "{program} read\n{text}");
    }
}
