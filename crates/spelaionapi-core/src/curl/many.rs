//! The commands of a text that has several: a file of them, or what a browser copies of all that
//! a page asked for.

use super::Shell;
use super::reading::{NotCurl, Pasted, read_words};
use super::words::{after_our_start, first_of, shell_of};

/// What is in a text, in its order. It may hold a secret: it has no `Debug`.
pub(crate) enum InAText {
    Command(Box<Pasted>),
    /// One of cURL's with no address.
    NoAddress,
    /// A command that is not cURL's, by its program.
    Other(String),
}

/// The first `most` commands of `text`, and whether it has more. With no `shell`, its quotes say
/// whose they are: all of them are of the same one.
pub(crate) fn commands_in(text: &str, shell: Option<Shell>, most: usize) -> (Vec<InAText>, bool) {
    let shell = shell.unwrap_or_else(|| shell_of(text));
    let mut found = Vec::new();
    let mut left = text.trim();
    loop {
        left = from_the_next(left, shell);
        if left.is_empty() {
            return (found, false);
        }
        if is_a_comment(left, shell) {
            left = after_the_line(left);
            continue;
        }
        if found.len() == most {
            return (found, true);
        }
        // Where the output of the one before goes: its name is no command.
        let is_where_it_goes = left.starts_with(['<', '>']);
        let start = left.trim_start_matches(['<', '>']).trim_start();
        // As documents write one: `$ curl …`.
        let start = start.strip_prefix("$ ").unwrap_or(start);
        let words = first_of(start, shell);
        let now = &start[start.len() - words.left..];
        if !is_where_it_goes && !words.words.is_empty() {
            let program = program_of(&words.words[0]);
            found.push(match read_words(words, shell) {
                Ok(pasted) => InAText::Command(Box::new(pasted)),
                Err(NotCurl::AnotherCommand) => InAText::Other(program),
                Err(NotCurl::NoAddress) => InAText::NoAddress,
            });
        }
        // It always goes on, whatever it is that is there.
        left = if now.len() < left.len() {
            now
        } else {
            after_the_first(left)
        };
    }
}

/// `text` without what is before its first command. What we copy for PowerShell starts with a `&`
/// of its own.
fn from_the_next(text: &str, shell: Shell) -> &str {
    let next = text.trim_start_matches([';', '&', '|', '(', ')', '\r', '\n', ' ', '\t']);
    let before = &text[..text.len() - next.len()];
    let ours = before.rfind('&').map(|at| &text[at..]);
    let is_ours = |text: &&str| shell == Shell::PowerShell && after_our_start(text).is_some();
    ours.filter(is_ours).unwrap_or(next)
}

/// `C:\bin\jq.exe` is `jq.exe`, and `TOKEN=…` is `TOKEN`: a value may be a secret.
fn program_of(word: &str) -> String {
    let name = word.split('=').next().unwrap_or_default();
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    name.chars().take(40).collect()
}

fn is_a_comment(text: &str, shell: Shell) -> bool {
    match shell {
        Shell::Bash | Shell::PowerShell => text.starts_with('#'),
        Shell::Cmd => {
            let first = text.split_whitespace().next().unwrap_or_default();
            text.starts_with("::") || first.eq_ignore_ascii_case("rem")
        }
    }
}

fn after_the_line(text: &str) -> &str {
    text.find('\n').map_or("", |at| &text[at..])
}

fn after_the_first(text: &str) -> &str {
    let mut letters = text.chars();
    letters.next();
    letters.as_str()
}

#[cfg(test)]
mod tests {
    use super::super::reading::read_curl;
    use super::super::words::write;
    use super::*;

    fn read(text: &str) -> Vec<String> {
        let (found, _) = commands_in(text, None, 100);
        let one = |one: InAText| match one {
            InAText::Command(pasted) => format!("{} {}", pasted.method, pasted.address),
            InAText::NoAddress => "no address".to_owned(),
            InAText::Other(program) => format!("other {program}"),
        };
        found.into_iter().map(one).collect()
    }

    #[test]
    fn each_shell_has_its_own_way_to_say_where_one_ends() {
        let both = ["GET https://a.example/1", "POST https://a.example/2"];
        let bash = "# all of them\ncurl 'https://a.example/1' \\\n  -H 'A: b; c & d' ;\ncurl 'https://a.example/2' --data-raw $'x\\ny'";
        assert_eq!(read(bash), both);
        let cmd = "curl ^\"https://a.example/1^\" ^\r\n  -H ^\"A: b^\" &\r\ncurl ^\"https://a.example/2^\" ^\r\n  --data-raw ^\"x^\"";
        assert_eq!(read(cmd), both);
        let power_shell = "curl.exe 'https://a.example/1' `\r\n  -H 'A: b'\r\ncurl.exe 'https://a.example/2' -d 'x'";
        assert_eq!(read(power_shell), both);
    }

    /// Windows PowerShell needs a `\` before each quote of a body, and the program never sees it:
    /// neither in the last command nor in the ones before it.
    #[test]
    fn each_command_of_power_shell_has_its_body_as_the_program_gets_it() {
        let body = r#"{"a": 1, "b": "c d"}"#;
        let by_hand = format!(
            "curl.exe https://a.example/1 -d '{}'",
            body.replace('"', "\\\"")
        );
        let words = ["curl.exe", "https://a.example/1", "-d", body];
        let words: Vec<String> = words.iter().map(|&word| word.to_owned()).collect();
        let ours = write(&[words], Shell::PowerShell);
        assert!(ours.starts_with("& {"), "{ours}");
        for one in [&by_hand, &ours] {
            for (text, bodies, others) in [
                (format!("{one}\n{one}\r\n\r\n{one}"), 3, 0),
                (format!("{one}; {one}"), 2, 0),
                (format!("{one}\n{by_hand}\n{ours}\n{one}\n"), 4, 0),
                (format!("{one} | ConvertFrom-Json"), 1, 1),
                (format!("{one} | ConvertFrom-Json\n{one}"), 2, 1),
                (format!("{one}\nGet-Date"), 1, 1),
            ] {
                let (found, _) = commands_in(&text, None, 100);
                assert_eq!(found.len(), bodies + others, "{text}");
                let found = found.into_iter().filter_map(|one| match one {
                    InAText::Command(pasted) => Some(pasted),
                    InAText::NoAddress | InAText::Other(_) => None,
                });
                let found: Vec<_> = found.collect();
                assert_eq!(found.len(), bodies, "{text}");
                for pasted in found {
                    assert_eq!(pasted.address, "https://a.example/1", "{text}");
                    let says = format!("{:?}", pasted.body);
                    assert!(says.contains(&format!("{body:?}")), "{text}\n{says}");
                }
            }
            // One alone, with something after it, goes to a tab.
            let piped = format!("{one} | ConvertFrom-Json");
            let pasted = read_curl(&piped, None).unwrap();
            let says = format!("{:?}", pasted.body);
            assert!(says.contains(&format!("{body:?}")), "{piped}\n{says}");
            assert_eq!(pasted.left_out.len(), 1, "{piped}");
        }
    }

    /// Most scripts do not start with the command.
    #[test]
    fn a_script_of_power_shell_is_one_whatever_it_starts_with() {
        let one = r#"curl.exe https://a.example/1 -d '{\"a\": 1}'"#;
        for start in [
            "# orders",
            "#Requires -Version 7",
            "$token = 'abc'",
            "param([string]$name)",
            "cd C:\\work",
            "Write-Host 'It starts'",
            "<# orders #>",
        ] {
            let text = format!("{start}\r\n{one}\r\n{one}\r\n");
            let (found, _) = commands_in(&text, None, 100);
            let found = found.into_iter().filter_map(|one| match one {
                InAText::Command(pasted) => Some(format!("{:?}", pasted.body)),
                InAText::NoAddress | InAText::Other(_) => None,
            });
            let found: Vec<String> = found.collect();
            assert_eq!(found.len(), 2, "{text}");
            let body = format!("{:?}", r#"{"a": 1}"#);
            assert!(found.iter().all(|says| says.contains(&body)), "{found:?}");
        }
    }

    #[test]
    fn what_is_no_curl_is_told_by_its_program_alone() {
        let text = "TOKEN=hunter2\n$ curl https://a.example/1 | jq . > out.json\n/usr/bin/wget b.example\ncurl\ncurl https://a.example/2 2> errors.txt\n";
        let found = [
            "other TOKEN",
            "GET https://a.example/1",
            "other jq",
            "other wget",
            "no address",
            "GET https://a.example/2",
        ];
        assert_eq!(read(text), found);
    }

    #[test]
    fn it_ends_whatever_the_text_has() {
        for text in [
            "",
            " \n",
            ";;&&",
            "<<<",
            ">",
            "'",
            "\"",
            "`",
            "$(",
            "%",
            "^",
            "}{",
            "\\",
            "# only\n#",
        ] {
            for shell in Shell::ALL {
                let _ = commands_in(text, Some(shell), 100);
            }
        }
        let (found, has_more) = commands_in(&"curl a\n".repeat(9), None, 4);
        assert!(found.len() == 4 && has_more);
    }
}
