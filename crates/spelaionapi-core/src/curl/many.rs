//! The commands of a text that has several: a file of them, or what a browser copies of all that
//! a page asked for.

use super::reading::{NotCurl, Pasted};
use super::whose::{Order, Whose, read_best, starts_a_curl};
use super::words::{first_word, where_it_goes};

/// What is in a text, in its order. It may hold a secret: it has no `Debug`.
pub(crate) enum InAText {
    Command(Box<Pasted>),
    /// One of cURL's with no address.
    NoAddress,
    /// One that no shell would read, by the line where it starts. One that is not cURL's has no name
    /// here: it could be a piece of something else.
    NotUnderstood {
        line: usize,
        is_curl: bool,
    },
    /// A command that is not cURL's, by its program.
    Other(String),
}

/// How many times a text can be gone through to read it: each command is read by every shell that
/// it can be of, and one that is never closed goes on until the end.
const TIMES: usize = 10;

/// The first `most` commands of `text`, and whether it has more. Each one says which shell it is
/// read as, and what it says is only of itself.
pub(crate) fn commands_in(text: &str, whose: Whose, most: usize) -> (Vec<InAText>, bool) {
    let (found, has_more, _) = read_all(text, whose, most);
    (found, has_more)
}

/// How much is gone through at most to read a text as long as this, but for its last command.
pub(super) fn most_cost(len: usize) -> usize {
    len.saturating_mul(TIMES).max(1 << 20)
}

/// The same, with how much was gone through.
pub(super) fn read_all(text: &str, whose: Whose, most: usize) -> (Vec<InAText>, bool, usize) {
    let order = Order::of(text, whose);
    let mut found = Vec::new();
    let whole = text.trim_end();
    let mut left = whole.trim_start();
    // The line that `left` is in, and until where it was counted.
    let (mut line, mut counted) = (1, 0);
    let mut cost = 0;
    loop {
        left = from_the_next(left, order);
        if left.is_empty() {
            return (found, false, cost);
        }
        if is_a_comment(left) {
            left = after_the_line(left);
            continue;
        }
        if found.len() == most || cost > most_cost(whole.len()) {
            return (found, true, cost);
        }
        // Where the output of the one before goes: its name is no command.
        let goes = where_it_goes(left);
        let is_where_it_goes = goes.is_some();
        // `>&1` goes where another does.
        let start = goes.map_or(left, |goes| goes.trim_start_matches(['<', '>', '&']));
        let start = start.trim_start();
        // As documents write one: `$ curl …`.
        let start = start.strip_prefix("$ ").unwrap_or(start);
        let reading = read_best(start, order, false);
        cost += reading.cost;
        let mut now = &start[start.len() - reading.left..];
        if !is_where_it_goes && !reading.is_empty {
            found.push(match reading.read {
                Ok(pasted) => InAText::Command(Box::new(pasted)),
                // An option is no program: it is left of something else.
                Err(NotCurl::AnotherCommand)
                    if !reading.is_broken && !reading.program.starts_with('-') =>
                {
                    InAText::Other(program_of(&reading.program))
                }
                Err(NotCurl::NoAddress) => InAText::NoAddress,
                Err(not @ (NotCurl::AnotherCommand | NotCurl::NotUnderstood)) => {
                    let at = whole.len() - start.len();
                    line += whole[counted..at].matches('\n').count();
                    counted = at;
                    let is_curl = not == NotCurl::NotUnderstood;
                    // What is left of it can have anything: it is not even told by its name.
                    now = from_the_next_curl(start);
                    InAText::NotUnderstood { line, is_curl }
                }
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
fn from_the_next(text: &str, order: Order) -> &str {
    let next = text.trim_start_matches([';', '&', '|', '(', ')', '\r', '\n', ' ', '\t']);
    let before = &text[..text.len() - next.len()];
    let ours = before.rfind('&').map(|at| &text[at..]);
    ours.filter(|text| order.is_ours(text)).unwrap_or(next)
}

/// `text` from the next line of it that starts with a command of cURL's.
fn from_the_next_curl(text: &str) -> &str {
    let mut left = after_the_line(text);
    while let Some(line) = left.strip_prefix('\n') {
        if starts_a_curl(line) {
            return line;
        }
        left = after_the_line(line);
    }
    left
}

/// `C:\bin\jq.exe` is `jq.exe`, and `TOKEN=…` is `TOKEN`: a value may be a secret.
fn program_of(word: &str) -> String {
    let is_end = |c: char| c.is_whitespace() || "=:'\"".contains(c);
    let name = word.split(is_end).next().unwrap_or_default();
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    name.chars().take(40).collect()
}

fn is_a_comment(text: &str) -> bool {
    text.starts_with(['#'])
        || text.starts_with("::")
        || first_word(text).eq_ignore_ascii_case("rem")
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
    use super::super::Shell;
    use super::super::reading::read_curl;
    use super::super::words::write;
    use super::*;

    fn read(text: &str) -> Vec<String> {
        let (found, _) = commands_in(text, Whose::Unknown, 100);
        let one = |one: InAText| match one {
            InAText::Command(pasted) => format!("{} {}", pasted.method, pasted.address),
            InAText::NoAddress => "no address".to_owned(),
            InAText::NotUnderstood { line, .. } => format!("not understood {line}"),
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
                let (found, _) = commands_in(&text, Whose::Unknown, 100);
                assert_eq!(found.len(), bodies + others, "{text}");
                let found = found.into_iter().filter_map(|one| match one {
                    InAText::Command(pasted) => Some(pasted),
                    InAText::NoAddress | InAText::NotUnderstood { .. } | InAText::Other(_) => None,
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

    /// What is left of something else can have a key in it.
    #[test]
    fn an_option_is_told_by_no_name() {
        let text = "echo a\n-HX-Api-Key1 a\n";
        let (found, _) = commands_in(text, Whose::Unknown, 9);
        assert!(matches!(&found[0], InAText::Other(name) if name == "echo"));
        let is_so = matches!(
            &found[1],
            InAText::NotUnderstood {
                line: 2,
                is_curl: false
            }
        );
        assert!(is_so && found.len() == 2);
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
            let (found, _) = commands_in(&text, Whose::Unknown, 100);
            let found = found.into_iter().filter_map(|one| match one {
                InAText::Command(pasted) => Some(format!("{:?}", pasted.body)),
                InAText::NoAddress | InAText::NotUnderstood { .. } | InAText::Other(_) => None,
            });
            let found: Vec<String> = found.collect();
            assert_eq!(found.len(), 2, "{text}");
            let body = format!("{:?}", r#"{"a": 1}"#);
            assert!(
                found.iter().all(|says| says.contains(&body)),
                "{text}{found:?}"
            );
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

    /// The digits before a `>` are passed at once: one by one, each time all that are left.
    #[test]
    fn many_digits_before_a_sign_are_read_once() {
        let text = format!("curl https://a.example/1 {}>a\n", "2".repeat(1_000_000));
        let (found, _) = commands_in(&text, Whose::Unknown, 9);
        assert_eq!(found.len(), 1);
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
                let _ = commands_in(text, Whose::Chosen(shell), 100);
            }
        }
        let (found, has_more) = commands_in(&"curl a\n".repeat(9), Whose::Unknown, 4);
        assert!(found.len() == 4 && has_more);
    }
}
