//! Whose a command is: Bash's, PowerShell's or `cmd`'s. Nothing outside a command says how it is
//! read: each one is read as every shell that it can be of would, and the reading that leaves
//! nothing over is the one that stays. When all of them do, nobody knows what it asks for, and
//! what may be a secret could be anywhere in it: it is not read.

use super::Shell;
use super::reading::{NotCurl, Pasted, read_words};
use super::words::{Words, after_our_start, first_of};

/// What is known of whose the commands of a text are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Whose {
    /// The person says it: it is read so or not at all.
    Chosen(Shell),
    /// What its file ends in says it. It can have another name than it should.
    Likely(Shell),
    /// Only the text can say it.
    Unknown,
}

impl From<Option<Shell>> for Whose {
    fn from(chosen: Option<Shell>) -> Self {
        chosen.map_or(Self::Unknown, Self::Chosen)
    }
}

/// How well a command was read, from the best.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Grade {
    Whole,
    /// It can be so, but another shell may read it better.
    Doubtful,
    /// Nobody would write that for this shell.
    Broken,
}

/// The shells that the commands of a text can be of, from the likeliest.
#[derive(Clone, Copy)]
pub(super) struct Order {
    first: Shell,
    is_alone: bool,
}

impl Order {
    pub(super) fn of(text: &str, whose: Whose) -> Self {
        let first = match whose {
            Whose::Chosen(shell) | Whose::Likely(shell) => shell,
            Whose::Unknown => said_at_first(text).unwrap_or_else(|| shell_of(text)),
        };
        Self {
            first,
            is_alone: matches!(whose, Whose::Chosen(_)),
        }
    }

    /// Whether `text` starts with a command that was written by us, for a shell of these.
    pub(super) fn is_ours(self, text: &str) -> bool {
        (!self.is_alone || self.first == Shell::PowerShell) && after_our_start(text).is_some()
    }

    /// The ones to read `text` as.
    fn for_command(self, text: &str) -> Vec<Shell> {
        if self.is_alone {
            return vec![self.first];
        }
        if self.is_ours(text) {
            return vec![Shell::PowerShell];
        }
        let first = text.split_whitespace().next().unwrap_or_default();
        let others = if first.to_lowercase().contains("curl.exe") {
            [Shell::PowerShell, Shell::Cmd, Shell::Bash]
        } else {
            Shell::ALL
        };
        let others = others.into_iter().filter(|other| *other != self.first);
        std::iter::once(self.first).chain(others).collect()
    }
}

/// A command as the shell that reads it best does.
pub(super) struct Reading {
    pub read: Result<Pasted, NotCurl>,
    /// Its first word.
    pub program: String,
    /// No shell would read it, whatever it is.
    pub is_broken: bool,
    pub is_empty: bool,
    /// How long what is left of the text is, from where the command ends.
    pub left: usize,
    /// How much was gone through to know it.
    pub cost: usize,
}

/// Reads the command that `text` starts with. `takes_all`: what is after it is told as left out.
pub(super) fn read_best(text: &str, order: Order, takes_all: bool) -> Reading {
    let mut cost = 0;
    let mut best: Option<(Grade, Reading)> = None;
    let mut is_curl = starts_a_curl(text);
    for shell in order.for_command(text) {
        let mut words = first_of(text, shell);
        cost += text.len() - words.left;
        let grade = grade_of(text, &words);
        if takes_all {
            words.says_what_is_after(text);
        }
        let (left, is_empty) = (words.left, words.words.is_empty());
        let program = words.words.first().cloned().unwrap_or_default();
        let (read, own) = read_words(words, shell);
        let is_another = matches!(read, Err(NotCurl::AnotherCommand));
        is_curl |= !is_another;
        // What is no command of cURL's is only gone past: with one of them in it, too far.
        let grade = match &read {
            Err(NotCurl::AnotherCommand) if has_another(text, left) => Grade::Broken,
            Err(NotCurl::AnotherCommand) => grade,
            Ok(_) | Err(NotCurl::NoAddress | NotCurl::NotUnderstood) => {
                let (after, read) = grade_of_what_follows(text, left, shell);
                cost += read;
                grade.max(own).max(after)
            }
        };
        if best.as_ref().is_none_or(|(other, _)| grade < *other) {
            let reading = Reading {
                read,
                program,
                is_broken: false,
                is_empty,
                left,
                cost: 0,
            };
            best = Some((grade, reading));
        }
        if grade == Grade::Whole {
            break;
        }
    }
    let (grade, mut reading) = best.unwrap_or_else(|| unreachable!("there is always one"));
    if grade == Grade::Broken {
        reading.is_broken = true;
        reading.read = Err(if is_curl {
            NotCurl::NotUnderstood
        } else {
            NotCurl::AnotherCommand
        });
    }
    reading.cost = cost;
    reading
}

fn grade_of(text: &str, words: &Words) -> Grade {
    if words.is_open || words.is_broken {
        return Grade::Broken;
    }
    if words.is_doubtful || has_another(text, words.left) {
        Grade::Doubtful
    } else {
        Grade::Whole
    }
}

/// Whether the first command of `text` goes on in lines that start with one of cURL's: a quote that
/// is another shell's letter goes on until the next one, in another command.
fn has_another(text: &str, left: usize) -> bool {
    let own = &text[..text.len() - left];
    after_our_start(text).is_none() && own.lines().skip(1).any(starts_a_curl)
}

/// The same, of what goes on in the line where a command ends, and how much was read of it: a `&`
/// or a `;` that was in quotes for another shell leaves there what is of the command.
fn grade_of_what_follows(all: &str, left: usize, shell: Shell) -> (Grade, usize) {
    let (own, text) = all.split_at(all.len() - left);
    // `https://a.example/?a=1&b=2` with its quotes out of their place.
    let is_cut = text.starts_with('&') && !text.starts_with("&&") && !own.ends_with([' ', '\t']);
    let mut left = text;
    loop {
        left = left.trim_start_matches([';', '&', '|', '(', ')', '}', '<', '>', ' ', '\t', '\r']);
        if left.is_empty() || left.starts_with(['\n', '#']) {
            return (Grade::Whole, text.len() - left.len());
        }
        let words = first_of(left, shell);
        let is_past = words.left < left.len();
        let has_lines = left[..left.len() - words.left].contains('\n');
        if words.is_open || !is_past || (is_cut && has_lines) {
            return (Grade::Broken, text.len() - words.left);
        }
        left = &left[left.len() - words.left..];
    }
}

/// Whether `line` starts with a command of cURL's, for any shell.
pub(super) fn starts_a_curl(line: &str) -> bool {
    let line = line.trim_start_matches(['&', '(', '{', '@', '$', ' ', '\t']);
    let first = line.split_whitespace().next().unwrap_or_default();
    let first = first.trim_matches(['"', '\'', '^']).to_lowercase();
    let own = first.rsplit(['/', '\\']).next().unwrap_or_default();
    own == "curl" || own == "curl.exe"
}

/// Whose `text` is, if its first line says it.
fn said_at_first(text: &str) -> Option<Shell> {
    let first = text.trim_start().lines().next()?.trim_end();
    if let Some(program) = first.strip_prefix("#!") {
        let is_power_shell = program.contains("pwsh") || program.contains("powershell");
        return Some(if is_power_shell {
            Shell::PowerShell
        } else {
            Shell::Bash
        });
    }
    first
        .eq_ignore_ascii_case("@echo off")
        .then_some(Shell::Cmd)
}

/// Whose quotes `text` seems to have. Its commands can say another thing, each one of itself: this
/// only decides when two shells read one equally well.
fn shell_of(text: &str) -> Shell {
    let text = text.trim();
    let goes_on_with = |sign: char| {
        let mut lines = text.lines().rev().skip(1);
        lines.any(|line| line.trim_end().ends_with(sign))
    };
    let has_escaped_quote = text.contains(" ^\"") || text.contains("\t^\"");
    if goes_on_with('^') || has_escaped_quote {
        return Shell::Cmd;
    }
    // In PowerShell `curl` can be another program: who writes for it says `curl.exe`. In its
    // double quotes `\"` ends the word, so who writes that writes for `cmd`.
    let first = text.split_whitespace().next().unwrap_or_default();
    let is_exe = first.trim_matches('"').to_lowercase().ends_with("curl.exe");
    let is_for_cmd = text.contains("\\\"") && !text.contains('\'');
    if goes_on_with('`') || text.starts_with("& ") || (is_exe && !is_for_cmd) {
        return Shell::PowerShell;
    }
    if is_exe { Shell::Cmd } else { Shell::Bash }
}

#[cfg(test)]
mod tests {
    use super::super::many::{InAText, commands_in};
    use super::super::reading::read_curl;
    use super::super::scripts::{Script, scripts};
    use super::*;

    /// All that `pasted` asks for.
    fn asked(pasted: &Pasted) -> String {
        let headers = pasted.headers.iter();
        let headers: Vec<_> = headers
            .map(|row| format!("{}: {}", row.name, row.value.as_deref().unwrap_or_default()))
            .collect();
        // The lines of a script of Windows end in another way, and so do those of its bodies.
        format!(
            "{} {} {headers:?} {:?}",
            pasted.method, pasted.address, pasted.body
        )
        .replace("\\r\\n", "\\n")
    }

    fn read(text: &str, whose: Whose) -> Vec<Result<String, usize>> {
        let (found, has_more) = commands_in(text, whose, 100);
        assert!(!has_more, "{text}");
        let one = |one| match one {
            InAText::Command(pasted) => Some(Ok(asked(&pasted))),
            InAText::NoAddress => Some(Ok("no address".to_owned())),
            InAText::NotUnderstood { line, is_curl } => is_curl.then_some(Err(line)),
            InAText::Other(_) => None,
        };
        found.into_iter().filter_map(one).collect()
    }

    /// What is read of them as they are, with no shell.
    fn expected(script: &Script) -> Vec<String> {
        let one = |words: &Vec<String>| {
            let words = Words {
                words: [&["curl".to_owned()], words.as_slice()].concat(),
                ..Words::default()
            };
            match read_words(words, script.shell) {
                (Ok(pasted), Grade::Whole) => asked(&pasted),
                _ => panic!("{:?}", script.commands),
            }
        };
        script.commands.iter().map(one).collect()
    }

    /// How a text was read before each command said whose it is: all of it as one shell's.
    fn as_before(text: &str) -> Vec<String> {
        let shell = shell_of(text);
        let mut found = Vec::new();
        let mut left = text.trim();
        loop {
            let next =
                left.trim_start_matches([';', '&', '|', '(', ')', '\r', '\n', ' ', '\t', '<', '>']);
            let ours = left[..left.len() - next.len()].rfind('&');
            let ours = ours.map(|at| &left[at..]);
            let ours = ours.filter(|text| after_our_start(text).is_some());
            left = ours.filter(|_| shell == Shell::PowerShell).unwrap_or(next);
            if left.is_empty() {
                return found;
            }
            let first = left.split_whitespace().next().unwrap_or_default();
            let is_a_comment = match shell {
                Shell::Bash | Shell::PowerShell => left.starts_with('#'),
                Shell::Cmd => left.starts_with("::") || first == "rem",
            };
            if is_a_comment {
                left = left.find('\n').map_or("", |at| &left[at..]);
                continue;
            }
            let words = first_of(left, shell);
            let now = &left[left.len() - words.left..];
            if let (Ok(pasted), _) = read_words(words, shell) {
                found.push(asked(&pasted));
            }
            left = if now.len() < left.len() {
                now
            } else {
                left.get(1..).unwrap_or_default()
            };
        }
    }

    /// Whatever its file is called, each command is read as it is or not at all, and none that was
    /// read well before is not now.
    #[test]
    fn a_command_is_read_as_it_is_or_not_at_all() {
        let (mut well, mut well_before, mut all) = (0, 0, 0);
        for script in scripts(116, 1_500) {
            let expected = expected(&script);
            let text = &script.text;
            let own = read(text, Whose::Likely(script.shell));
            let whole: Vec<_> = expected.iter().cloned().map(Ok).collect();
            for (own, whole) in own.iter().zip(&whole) {
                assert_eq!(own, whole, "{:?}:\n{text}", script.shell);
            }
            assert_eq!(own.len(), whole.len(), "{:?}:\n{text}", script.shell);

            // What is good for two shells can have another body, but nothing out of its place.
            let head = |one: &String| one.split_once("] ").map(|(head, _)| head.to_owned());
            let heads: Vec<_> = expected.iter().map(head).collect();
            let before = as_before(text);
            for whose in [Whose::Unknown]
                .into_iter()
                .chain(Shell::ALL.map(Whose::Likely))
            {
                let now = read(text, whose);
                for one in now.iter().flatten() {
                    assert!(heads.contains(&head(one)), "{whose:?} read {one}\n{text}");
                }
                let now_heads: Vec<_> = now.iter().flatten().map(head).collect();
                for one in before.iter().filter(|one| expected.contains(one)) {
                    let is_there = match whose {
                        Whose::Unknown => now.contains(&Ok(one.clone())),
                        Whose::Likely(_) | Whose::Chosen(_) => now_heads.contains(&head(one)),
                    };
                    assert!(is_there, "{whose:?}, {one}\n{text}");
                }
                assert_eq!(now.len(), expected.len(), "{whose:?}\n{text}");
                if whose == Whose::Unknown {
                    all += expected.len();
                    well += now
                        .iter()
                        .flatten()
                        .filter(|one| expected.contains(one))
                        .count();
                    well_before += before.iter().filter(|one| expected.contains(one)).count();
                }
            }
        }
        println!("of {all}, {well} are read, and {well_before} were");
        assert!(well > well_before);
    }

    /// With a letter less, nobody knows what it says: a key is never in an address.
    #[test]
    fn a_key_is_in_no_address_of_a_script_that_is_spoiled() {
        let mut random = fastrand::Rng::with_seed(289);
        for script in scripts(4, 1_500) {
            let mut letters: Vec<char> = script.text.chars().collect();
            for _ in 0..random.usize(1..4) {
                // Its signs are what says where each thing ends.
                let signs: Vec<usize> = (0..letters.len())
                    .filter(|&at| !letters[at].is_alphanumeric())
                    .collect();
                letters.remove(signs[random.usize(..signs.len())]);
            }
            let text: String = letters.into_iter().collect();
            for whose in [Whose::Unknown]
                .into_iter()
                .chain(Shell::ALL.map(Whose::Likely))
            {
                let (found, _) = commands_in(&text, whose, 100);
                for one in found {
                    let shown = match one {
                        InAText::Command(pasted) => pasted.address,
                        InAText::Other(program) => program,
                        InAText::NoAddress | InAText::NotUnderstood { .. } => continue,
                    };
                    let has_any = script.keys.iter().any(|key| shown.contains(key));
                    assert!(
                        !has_any,
                        "{whose:?}: {shown}\n{text}\nIT WAS\n{}",
                        script.text
                    );
                }
            }
        }
    }

    #[test]
    fn what_a_body_says_changes_no_command() {
        let graphql = r#"curl.exe -H 'X-Api-Key: key1' -H 'Content-Type: application/json' https://a.example/graphql -d '{
  "query": "query { user(id: \"7\") { name } }"
}'"#;
        let hosts =
            "curl -H 'X-Api-Key: key1' https://a.example/hosts -d '\nRem one\n::1 localhost\n'";
        for (text, address) in [(graphql, "graphql"), (hosts, "hosts")] {
            for text in [text.to_owned(), format!("# one\n{text}\n{text}")] {
                let found = read(&text, Whose::Unknown);
                assert_eq!(found.len(), text.matches("key1").count(), "{text}");
                let start = format!(r#"POST https://a.example/{address} ["X-Api-Key: key1""#);
                for one in found {
                    assert!(
                        one.as_ref().is_ok_and(|one| one.starts_with(&start)),
                        "{one:?}"
                    );
                }
            }
            // One alone goes to a tab.
            let pasted = read_curl(text, None).unwrap();
            assert_eq!(pasted.address, format!("https://a.example/{address}"));
            assert_eq!(pasted.headers[0].value.as_deref(), Some("key1"));
        }
    }

    #[test]
    fn a_file_can_have_the_commands_of_another_shell() {
        let bash = "curl -H 'X-Api-Key: key1' https://a.example/1";
        for first in ["", "@echo off\n"] {
            let read = read(&format!("{first}{bash}\n"), Whose::Likely(Shell::Cmd));
            assert_eq!(
                read,
                [Ok(
                    "GET https://a.example/1 [\"X-Api-Key: key1\"] None".into()
                )]
            );
        }
        // cURL has no `--header=…`: it is left out by its name, without what it says.
        for (header, is_there) in [
            ("-H'X-Api-Key: key1'", true),
            ("--header='X-Api-Key: key1'", false),
        ] {
            let text = format!("@echo off\ncurl.exe {header} https://a.example/1\n");
            let (found, _) = commands_in(&text, Whose::Likely(Shell::Cmd), 9);
            let Some(InAText::Command(pasted)) = found.last() else {
                panic!("{text}");
            };
            assert_eq!(pasted.address, "https://a.example/1");
            let value = pasted.headers.first().and_then(|row| row.value.as_deref());
            assert_eq!(value, is_there.then_some("key1"));
            let told = format!("{:?}", pasted.left_out);
            assert!(!told.contains("key1"), "{told}");
        }
        // What it ends in still says how what is of both is read.
        let both = "curl \"https://a.example/%ID%/$ID\"";
        for (shell, address) in [
            (Shell::Cmd, "{{ID}}/$ID"),
            (Shell::Bash, "%ID%/{{ID}}"),
            (Shell::PowerShell, "%ID%/{{ID}}"),
        ] {
            let found = read(both, Whose::Likely(shell));
            assert_eq!(
                found,
                [Ok(format!("GET https://a.example/{address} [] None"))]
            );
        }
    }

    #[test]
    fn what_no_shell_would_read_is_said_by_its_line_and_no_more() {
        let good = "curl https://a.example/1";
        for bad in [
            "curl -H 'X-Api-Key: key1 https://a.example/2",
            "curl -H X-Api-Key: key1 https://a.example/2",
            "curl -H Authorization: Bearer key1 a.example/2",
            "curl ^\n  -H 'X-Api-Key: key1' ^\n  https://a.example/2",
            "curl \\\n  -H ´X-Api-Key: key1´ \\\n  https://a.example/2",
            "curl key1== https://a.example/2",
        ] {
            let (found, _) =
                commands_in(&format!("\n\n{good}\n{bad}\n{good}\n"), Whose::Unknown, 9);
            let found: Vec<String> = found
                .into_iter()
                .map(|one| match one {
                    InAText::Command(pasted) => pasted.address,
                    InAText::NoAddress => "no address".to_owned(),
                    InAText::NotUnderstood { line, .. } => format!("line {line}"),
                    InAText::Other(program) => program,
                })
                .collect();
            let address = "https://a.example/1";
            assert_eq!(found, [address, "line 4", address], "{bad}");
            let error = read_curl(bad, None).map(|_| ()).unwrap_err();
            assert_eq!(error, NotCurl::NotUnderstood, "{bad}");
        }
        // Two addresses are no mistake, nor a header that is turned off.
        for text in [
            "curl https://a.example/1 https://a.example/2",
            "curl -H Accept: a.example/1",
            "curl -H 'X-Api-Key;' a.example/1",
            "curl 'https://a.example/?$filter=Name eq '\\''x'\\'''",
            "curl https://$(hostname -f | tr -d \"'\")/x",
        ] {
            assert!(read_curl(text, None).is_ok(), "{text}");
        }
    }

    #[test]
    fn what_is_after_a_stop_is_read_as_it_is() {
        let text = "curl.exe --% -H \"X-Api-Key: %KEY%\" https://a.example/1 -H \"X-A: b|c\" -d \"{\\\"a\\\": 1}\" | ConvertFrom-Json\ncurl.exe 'https://a.example/2'";
        let own = Shell::PowerShell;
        for whose in [Whose::Unknown, Whose::Likely(own), Whose::Chosen(own)] {
            let (found, _) = commands_in(text, whose, 9);
            let Some(InAText::Command(pasted)) = found.first() else {
                panic!("it is not read");
            };
            assert_eq!(pasted.address, "https://a.example/1");
            assert_eq!(pasted.headers[0].value.as_deref(), Some("{{KEY}}"));
            let body = format!("{:?}", pasted.body);
            assert!(body.contains(&format!("{:?}", r#"{"a": 1}"#)), "{body}");
            assert_eq!(found.len(), 3);
        }
    }

    /// Each quote that is not closed is looked for until the end, by every shell.
    #[test]
    fn a_text_of_quotes_that_are_never_closed_takes_no_time() {
        let text = format!("{}'", "curl \"it's $( `\n".repeat(20_000));
        let from = std::time::Instant::now();
        for whose in [Whose::Unknown]
            .into_iter()
            .chain(Shell::ALL.map(Whose::Likely))
        {
            commands_in(&text, whose, 5_000);
        }
        assert!(from.elapsed().as_secs() < 30, "{:?}", from.elapsed());
    }
}
