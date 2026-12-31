//! Whose a command is: Bash's, PowerShell's or `cmd`'s. Nothing outside a command says how it is
//! read: each one is read as every shell that it can be of would, and the reading that leaves
//! nothing over is the one that stays. When all of them do, nobody knows what it asks for, and
//! what may be a secret could be anywhere in it: it is not read.

use super::Shell;
use super::reading::{NotCurl, Pasted, read_words};
use super::words::{Words, after_our_start, first_of, first_word, where_it_goes};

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
        let first = first_word(text);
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
    let looks_like_one = starts_a_curl(text);
    let mut is_curl = looks_like_one;
    for shell in order.for_command(text) {
        let mut words = first_of(text, shell);
        cost += text.len() - words.left;
        let grade = grade_of(text, &words);
        if takes_all {
            words.says_what_is_after(text);
        }
        let (left, is_empty) = (words.left, words.words.is_empty());
        let program = words.words.first().cloned().unwrap_or_default();
        let (read, own, work) = read_words(words, shell);
        cost += work;
        let is_another = matches!(read, Err(NotCurl::AnotherCommand));
        is_curl |= !is_another;
        // What is no command of cURL's is only gone past: with one of them in it, too far.
        let grade = match &read {
            // `C:\bin\curl.exe` is `C:bincurl.exe` for Bash: another reads it better.
            Err(NotCurl::AnotherCommand) if looks_like_one || has_another(text, left) => {
                Grade::Broken
            }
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
        if let Some(goes) = where_it_goes(left) {
            left = goes;
            continue;
        }
        // It is read by itself.
        if starts_a_curl(left) {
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

/// Whether the first line of `text` starts with a command of cURL's, for any shell.
pub(super) fn starts_a_curl(text: &str) -> bool {
    let line = text.trim_start_matches(['&', '(', '{', '@', ' ', '\t']);
    let line = line.strip_prefix("$ ").unwrap_or(line);
    let first = first_word(line);
    // `CURL=/usr/bin/curl` says where it is.
    if first.contains('=') {
        return false;
    }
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
    use super::super::many::{InAText, commands_in, most_cost, read_all};
    use super::super::reading::{MOST_WORK, read_curl};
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
                (Ok(pasted), Grade::Whole, _) => asked(&pasted),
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
            if let (Ok(pasted), ..) = read_words(words, shell) {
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
            // One alone goes to a tab.
            for (alone, whole) in script.alone.iter().zip(&expected) {
                let read = read_curl(alone, Some(script.shell)).map(|pasted| asked(&pasted));
                assert_eq!(read.as_ref(), Ok(whole), "{:?}:\n{alone}", script.shell);
            }

            // What is good for two shells can have another body, but nothing out of its place.
            // A `%NAME%` is a variable for one and a text for another.
            let with_variables = |one: &str| one.replace("%NAME_1%", "{{NAME_1}}");
            let is_same = |one: &str, other: &str| with_variables(one) == with_variables(other);
            let head = |one: &String| one.split_once("] ").map(|(head, _)| with_variables(head));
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
                        Whose::Unknown if script.shell == Shell::Cmd => {
                            now.contains(&Ok(one.clone()))
                        }
                        Whose::Unknown => now.iter().flatten().any(|now| is_same(now, one)),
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
            "curl -d 'a 'https://a.example/2' -H 'X-Api-Key: key1 -H 'X-A: b'",
            "curl -d 'a 'https://a.example/2' --header 'X-Api-Key: key1",
            "curl -d 'a b --header 'X-Api-Key: key1 'https://a.example/2'",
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

    /// What is after a command says that its quotes were another's, and where its output goes says
    /// nothing.
    #[test]
    fn what_is_after_a_command_is_of_it_only_when_a_quote_is_left() {
        let cut = "curl https://a.example/1?a=1&b=2\" -H \"X-Api-Key: key1\"";
        assert_eq!(read(cut, Whose::Unknown), [Err(1)]);
        let one = "curl https://a.example/1 -H \"X-Api-Key: $KEY\"";
        let whole = "GET https://a.example/1 [\"X-Api-Key: {{KEY}}\"] None";
        for end in [
            "2>/dev/null",
            "2>&1",
            "> a 2>&1",
            "| jq . 2>/dev/null",
            "2>&1; curl 'b",
        ] {
            let found = read(&format!("{one} {end}"), Whose::Likely(Shell::Bash));
            assert_eq!(found[0], Ok(whole.to_owned()), "{end}");
        }
        // Its last word is not where the errors go.
        for (shell, end) in [
            (Shell::Bash, "2>/dev/null"),
            (Shell::PowerShell, "2>$null"),
            (Shell::PowerShell, "*>$null"),
            (Shell::Cmd, "2>nul"),
        ] {
            for (last, is) in [
                ("https://a.example/v12", "v12"),
                ("\"https://a.example/1 2\"", "1 2"),
            ] {
                let pasted = read_curl(&format!("curl.exe {last}{end}"), Some(shell)).unwrap();
                assert!(
                    pasted
                        .address
                        .starts_with(&format!("https://a.example/{is}")),
                    "{}",
                    pasted.address
                );
                let pasted = read_curl(&format!("curl.exe {last} {end}"), Some(shell)).unwrap();
                assert_eq!(
                    pasted.address,
                    format!("https://a.example/{is}"),
                    "{shell:?}"
                );
                assert_eq!(pasted.left_out.len(), 1, "{shell:?}");
            }
        }
        let (found, _) = commands_in(&format!("{one} 2>&1 | jq .\n"), Whose::Unknown, 9);
        assert_eq!(found.len(), 2);
        assert!(matches!(&found[1], InAText::Other(program) if program == "jq"));
    }

    /// People put it so to take something of what it answers.
    #[test]
    fn a_command_in_parentheses_ends_where_they_do() {
        let one = "curl.exe -H 'X-Api-Key: key1' https://a.example/1 -d 'one (two'";
        let whole = "POST https://a.example/1 [\"X-Api-Key: key1\"";
        for text in [
            format!("({one}) | ConvertFrom-Json"),
            format!("({one}).Trim()"),
            format!("{one} *> $null"),
        ] {
            for whose in [Whose::Unknown, Whose::Likely(Shell::PowerShell)] {
                let found = read(&text, whose);
                assert_eq!(found.len(), 1, "{text}");
                assert!(
                    found[0].as_ref().is_ok_and(|one| one.starts_with(whole)),
                    "{found:?}"
                );
            }
            let pasted = read_curl(&text, None).unwrap();
            assert!(asked(&pasted).starts_with(whole), "{text}");
            assert_eq!(pasted.shell, Shell::PowerShell, "{text}");
        }
        // One that is in no quotes is of the word.
        let pasted = read_curl("curl https://a.example/{id}/1", None).unwrap();
        assert_eq!(pasted.address, "https://a.example/{id}/1");
    }

    /// For `cmd` it is out of its quotes, and for the program that it calls it is in them.
    #[test]
    fn a_parenthesis_in_a_text_says_nothing_of_whose_it_is() {
        for said in ["Done :)", "1) a, 2) b", "f(x))", "a (b"] {
            let one = format!(
                r#"curl.exe -H "X-Api-Key: %KEY%" -d "{{\"a\": \"{said}\"}}" https://a.example/1?a=1^&b=2"#
            );
            for text in [one.clone(), format!("@echo off\n{one}")] {
                for whose in [Whose::Unknown, Whose::Likely(Shell::Cmd)] {
                    let found = read(&text, whose);
                    let start = "POST https://a.example/1?a=1&b=2 [\"X-Api-Key: {{KEY}}\"";
                    assert_eq!(found.len(), 1, "{text}");
                    assert!(
                        found[0].as_ref().is_ok_and(|one| one.starts_with(start)),
                        "{text}\n{found:?}"
                    );
                }
            }
            let pasted = read_curl(&one, None).unwrap();
            assert_eq!(pasted.shell, Shell::Cmd, "{one}");
        }
        // In no quotes, and closed.
        let found = read(
            "curl https://a.example/a_(b)/%ID%",
            Whose::Likely(Shell::Cmd),
        );
        assert_eq!(
            found,
            [Ok("GET https://a.example/a_(b)/{{ID}} [] None".to_owned())]
        );
    }

    /// When two shells read one equally well, the first is what the file ends in, and then what the
    /// whole text looks like.
    #[test]
    fn the_likeliest_shell_wins_when_two_read_it_equally_well() {
        // With two addresses no reading is the best.
        for more in ["", " https://b.example"] {
            let one = format!("curl \"https://a.example/%ID%/$ID\"{more}");
            for (shell, address) in [
                (Shell::Cmd, "{{ID}}/$ID"),
                (Shell::Bash, "%ID%/{{ID}}"),
                (Shell::PowerShell, "%ID%/{{ID}}"),
            ] {
                let whole = Ok(format!("GET https://a.example/{address} [] None"));
                assert_eq!(read(&one, Whose::Likely(shell))[0], whole);
                let goes_on = match shell {
                    Shell::Bash => '\\',
                    Shell::PowerShell => '`',
                    Shell::Cmd => '^',
                };
                let text = format!("{one}\ncurl {goes_on}\n  https://a.example/2\n");
                assert_eq!(read(&text, Whose::Unknown)[0], whole, "{text}");
            }
        }
    }

    /// Its first word is no `curl` for any shell, and it is still told as one.
    #[test]
    fn a_command_that_looks_like_one_is_told_as_one() {
        for text in [
            "\"curl -H 'X-Api-Key: key1' https://a.example/1",
            "'curl' ' https://a.example/1",
        ] {
            assert_eq!(
                read_curl(text, None).map(|_| ()),
                Err(NotCurl::NotUnderstood),
                "{text}"
            );
            assert_eq!(read(text, Whose::Unknown), [Err(1)], "{text}");
        }
        // These say where it is.
        for text in ["CURL=/usr/bin/curl", "$curl = 'curl.exe'"] {
            assert_eq!(read(text, Whose::Unknown), [], "{text}");
            assert_eq!(
                read_curl(text, None).map(|_| ()),
                Err(NotCurl::AnotherCommand),
                "{text}"
            );
        }
        // For Bash its slashes are of no name.
        for whose in [Whose::Unknown]
            .into_iter()
            .chain(Shell::ALL.map(Whose::Likely))
        {
            let found = read("C:\\bin\\curl.exe https://a.example/1", whose);
            assert_eq!(found, [Ok("GET https://a.example/1 [] None".to_owned())]);
        }
    }

    /// Each address is gone through for each thing that a shell would work out.
    #[test]
    fn thousands_of_things_to_work_out_take_little_work() {
        let many = |one: fn(usize) -> String| (0..20_000).map(one).collect::<String>();
        for all in [
            many(|at| format!("$(a{at})")),
            many(|_| "$(a)".to_owned()),
            many(|at| format!(" https://a.example/${{a:-{at}}}")),
            many(|at| format!(" https://a.example/`a {at}`")),
        ] {
            let text = format!("curl https://a.example/{all}");
            let reading = read_best(&text, Order::of(&text, Whose::Unknown), false);
            let most = Shell::ALL.len() * (2 * text.len() + 2 * MOST_WORK);
            assert!(reading.cost < most, "{} of {most}", reading.cost);
        }
        // What is gone through is of the cost: a text can have many commands of these.
        let text = format!("curl https://a.example/{}", many(|at| format!("$(a{at})")));
        let reading = read_best(&text, Order::of(&text, Whose::Unknown), false);
        assert!(reading.cost > MOST_WORK, "{}", reading.cost);
        // As many as anybody writes are no trouble.
        let all: String = (0..50).map(|at| format!("$(a \"b{at}\")")).collect();
        let pasted = read_curl(&format!("curl \"https://a.example/{all}\""), None).unwrap();
        assert_eq!(pasted.shell, Shell::Bash);
    }

    #[test]
    fn a_text_that_ends_in_a_name_is_no_header() {
        for one in [
            "curl -H'Expect:' localhost/1",
            "curl -HAccept: localhost/1",
            "curl -d 'For Ana: the list:' localhost/1",
            "curl --data-raw 'a: b\nTo: c\n  Of:' localhost/1",
            "curl -H 'X-A: a b: c:' localhost/1",
        ] {
            let read = read_curl(one, None).map(|pasted| pasted.address);
            assert_eq!(read.as_deref(), Ok("http://localhost/1"), "{one}");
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

    /// Nothing is looked for until the end each time: a quote that is not closed, what a line starts
    /// with, or what was told already.
    #[test]
    fn a_text_of_thousands_of_anything_is_not_read_again_and_again() {
        let many = |one: fn(usize) -> String| (0..10_000).map(one).collect::<String>();
        for text in [
            format!("{}'", "curl \"it's $( `\n".repeat(10_000)),
            many(|_| "a;".to_owned()),
            many(|_| "curl https://a.example/1; ".to_owned()),
            many(|_| "curl https://a.example/1 | a 2>&1 && ".to_owned()),
            format!("curl https://a.example/{}", many(|at| format!("$a{at}"))),
            format!("curl {}", many(|at| format!("https://a.example/{at} "))),
        ] {
            for whose in [Whose::Unknown]
                .into_iter()
                .chain(Shell::ALL.map(Whose::Likely))
            {
                let (.., cost) = read_all(&text, whose, 5_000);
                // The last one can be all of it, for each shell.
                let last = Shell::ALL.len() * (2 * text.len() + 2 * MOST_WORK);
                let most = most_cost(text.len()) + last;
                assert!(cost < most, "{whose:?}, {cost} of {most}: {}", &text[..40]);
            }
        }
        assert_eq!(first_word(&"a;".repeat(9)), "a");
    }
}
