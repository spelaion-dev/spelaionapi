//! The commands of a text that has several: a file of them, or what a browser copies of all that
//! a page asked for.

use super::Shell;
use super::reading::{NotCurl, Pasted, read_words};
use super::words::{first_of, shell_of};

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
        left = left.trim_start_matches([';', '&', '|', '(', ')', '\r', '\n', ' ', '\t']);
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
