//! Scripts for the tests, made at random and always the same: commands as people write them for
//! each shell, among what else a script has, each one with a key of its own.

use fastrand::Rng;

use super::Shell;
use super::words::write;

/// A script, and what its commands ask for.
pub(crate) struct Script {
    pub shell: Shell,
    pub text: String,
    /// The words of each command, without its program.
    pub commands: Vec<Vec<String>>,
    /// The secret of each one, which is in one of its headers.
    pub keys: Vec<String>,
}

impl Script {
    /// What the name of its file ends in.
    pub fn end(&self) -> &'static str {
        match self.shell {
            Shell::Bash => "sh",
            Shell::PowerShell => "ps1",
            Shell::Cmd => "bat",
        }
    }
}

pub(crate) fn scripts(seed: u64, count: usize) -> Vec<Script> {
    let mut random = Rng::with_seed(seed);
    (0..count).map(|_| script(&mut random)).collect()
}

fn one_of<'a>(random: &mut Rng, all: &[&'a str]) -> &'a str {
    all[random.usize(..all.len())]
}

fn script(random: &mut Rng) -> Script {
    let shell = Shell::ALL[random.usize(..3)];
    let mut text = String::new();
    if random.bool() {
        text.push_str(match shell {
            Shell::Bash => "#!/bin/bash\n",
            Shell::PowerShell => "#Requires -Version 5.1\n",
            Shell::Cmd => "@echo off\n",
        });
    }
    let mut commands = Vec::new();
    let mut keys = Vec::new();
    for _ in 0..random.usize(1..5) {
        if random.bool() {
            text.push_str(among(random, shell));
        }
        let key = format!("Zk{:016x}", random.u64(..));
        let words = words(random, shell, commands.len(), &key);
        let (before, after) = around(random, shell);
        text.push_str(before);
        text.push_str(&written(random, shell, &words));
        text.push('\n');
        text.push_str(after);
        commands.push(words);
        keys.push(key);
    }
    if shell != Shell::Bash {
        text = text.replace('\n', "\r\n");
    }
    Script {
        shell,
        text,
        commands,
        keys,
    }
}

/// Something else that a script has.
fn among(random: &mut Rng, shell: Shell) -> &'static str {
    let all: &[&str] = match shell {
        Shell::Bash => &[
            "# it's all of them\n",
            "set -e\n",
            "TOKEN='a b'\n",
            "echo \"one (two\"\n",
            "\n",
        ],
        Shell::PowerShell => &[
            "# it's all of them\n",
            "$token = 'abc'\n",
            "Write-Host \"one (two\"\n",
            "cd \"C:\\a b\\\"\n",
            "\n",
        ],
        Shell::Cmd => &[
            "rem it's all of them\n",
            ":: it's \"one\n",
            "set A=b\n",
            "echo one (two\n",
            "echo it's one\n",
            "\n",
        ],
    };
    one_of(random, all)
}

/// What a command can be inside of.
fn around(random: &mut Rng, shell: Shell) -> (&'static str, &'static str) {
    if random.u8(..4) > 0 {
        return ("", "");
    }
    match shell {
        Shell::Bash => ("if [ -f x ]; then\n  ", "fi\n"),
        Shell::PowerShell => ("if (Test-Path x) {\n  ", "}\n"),
        Shell::Cmd => ("if not exist x (\n  ", ")\n"),
    }
}

fn words(random: &mut Rng, shell: Shell, at: usize, key: &str) -> Vec<String> {
    let header = match random.u8(..4) {
        0 => format!("Authorization: Bearer {key}"),
        1 => format!("X-Api-Key:{key}"),
        2 => format!("Cookie: theme=dark; sid={key}"),
        _ => format!("X-Api-Key: {key}"),
    };
    let mut options = vec![vec!["-H".to_owned(), header]];
    let mut bodies = vec![
        r#"{"a": 1, "b": "c d"}"#,
        r#"{"name": "O'Brien"}"#,
        r#"{"query": "query { user(id: \"7\") { name } }"}"#,
        "a=1&b=2",
        "it's 100% (one",
    ];
    // `cmd` has one line, but for what a browser copies for it.
    if shell != Shell::Cmd {
        bodies.extend([
            "{\n  \"query\": \"query { user(id: \\\"7\\\") { name } }\"\n}",
            "Rem one\n::1 localhost\n@echo off",
            "ends in ^\nand in `\nand in \\\n# one",
            "- it's\n- \"two\"\n",
        ]);
    }
    if random.u8(..4) > 0 {
        let body = one_of(random, &bodies).to_owned();
        let option = one_of(random, &["-d", "--data-raw", "--data-binary"]);
        options.push(vec![option.to_owned(), body]);
        options.push(vec!["-H".into(), "Content-Type: application/json".into()]);
    }
    if random.bool() {
        options.push(vec!["-X".into(), "PUT".into()]);
    }
    let query = one_of(random, &["", "?q=a%20b", "?q=a&b=c"]);
    options.push(vec![format!("https://a.example/r{at}{query}")]);
    random.shuffle(&mut options);
    options.concat()
}

/// One command, in one of the ways that people write for `shell`.
fn written(random: &mut Rng, shell: Shell, words: &[String]) -> String {
    let program = if shell == Shell::PowerShell || random.bool() {
        "curl.exe"
    } else {
        "curl"
    };
    let has_lines = words.iter().any(|word| word.contains('\n'));
    let way = random.u8(..4);
    let quoted: fn(&str) -> String = match (shell, way) {
        // As we do, and so do browsers.
        (_, 0) => {
            let all = [vec![program.to_owned()], words.to_vec()];
            return write(&all, shell);
        }
        (Shell::Bash, 1) => |word| format!("'{}'", word.replace('\'', "'\\''")),
        (Shell::Bash, _) => |word| {
            let signs = ['\\', '"', '`', '$'];
            let one = |c: char| {
                if signs.contains(&c) {
                    format!("\\{c}")
                } else {
                    c.into()
                }
            };
            format!("\"{}\"", word.chars().map(one).collect::<String>())
        },
        // After a `--%`, as `cmd`.
        (Shell::PowerShell, 1) if !has_lines => {
            let words: Vec<String> = words.iter().map(|word| for_a_program(word)).collect();
            return format!("{program} --% {}", words.join(" "));
        }
        (Shell::PowerShell, 2) => |word| {
            let word = word.replace('`', "``").replace('"', "`\"");
            format!("\"{word}\"")
        },
        (Shell::PowerShell, _) => |word| format!("'{}'", escaped(word).replace('\'', "''")),
        (Shell::Cmd, 1) => |word| {
            // Its slashes before a quote would escape the first of them.
            if word.contains("\\\"") {
                return for_a_program(word);
            }
            format!("\"{}\"", word.replace('"', "\"\""))
        },
        (Shell::Cmd, _) => for_a_program,
    };
    let has_signs = |word: &str| word.contains([' ', '"', '\'', '&', '?', '\n', '%', '=', ';']);
    let is_option = |word: &str| word.starts_with('-') && !has_signs(word);
    let plain = |word: &str| !has_signs(word);
    let one = |word: &String| {
        if plain(word) {
            word.clone()
        } else {
            quoted(word)
        }
    };
    let goes_on = match shell {
        _ if random.bool() => " ",
        Shell::Bash => " \\\n  ",
        Shell::PowerShell => " `\n  ",
        Shell::Cmd => " ^\n  ",
    };
    let words: Vec<String> = words.iter().map(one).collect();
    let mut text = program.to_owned();
    for word in words {
        // An option goes in the line of its value.
        text.push_str(if is_option(&word) || word.contains("a.example") {
            goes_on
        } else {
            " "
        });
        text.push_str(&word);
    }
    text
}

/// `word` with a `\` before each `"`, and one more before each slash that is there already.
fn escaped(word: &str) -> String {
    word.replace("\\\"", "\\\\\"").replace('"', "\\\"")
}

fn for_a_program(word: &str) -> String {
    if word.starts_with('-') && !word.contains(' ') {
        return word.to_owned();
    }
    format!("\"{}\"", escaped(word))
}
