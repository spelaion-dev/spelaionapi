//! A command for HTTPie.

use super::wanted::{Sent, Stretch, Wanted, stretches_with};
use crate::curl::{Shell, write_command};
use crate::send::boundary;

/// What says, in a word of its own, what a word is: `name:value`, `name=value`, `@file`.
const OF_A_WORD: &[char] = &[':', ';', '=', '@'];

/// What it sees in `written`, which it reads two letters at a time after a `\`.
fn as_read(written: &str, signs: &[char]) -> String {
    let mut read = String::new();
    let mut letters = written.chars();
    while let Some(letter) = letters.next() {
        match (letter, letter == '\\') {
            (_, true) => match letters.next() {
                Some(next) if signs.contains(&next) => read.push(next),
                next => {
                    read.push('\\');
                    read.extend(next);
                }
            },
            (letter, false) => read.push(letter),
        }
    }
    read
}

/// `value` as it goes after its sign, which its first letter could make another one. `None`: there
/// is no way to write it, as `\:`, where it always reads `:`.
fn after_sign(value: &str, signs: &[char]) -> Option<String> {
    let written = match value.chars().next() {
        Some(first) if signs.contains(&first) => format!("\\{value}"),
        Some(_) | None => value.to_owned(),
    };
    (as_read(&written, signs) == value).then_some(written)
}

/// Whether it takes `method` as one: any other word there is the address for it, and the address
/// goes as something to send. It would send all of it, what may be secret too, to
/// `http://<method>`.
pub(super) fn is_method(method: &str) -> bool {
    !method.is_empty() && method.chars().all(|letter| letter.is_ascii_alphabetic())
}

/// Whether it can be told the value of a header.
pub(super) fn can_say(value: &str) -> bool {
    after_sign(value, OF_A_WORD).is_some()
}

pub(super) fn can_say_password(password: &str) -> bool {
    after_sign(password, &[':']).is_some()
}

/// Whether it can be told the name of a file. After `;type=` it would read a type.
pub(super) fn can_say_file(path: &str) -> bool {
    can_say(path) && !path.contains(";type=")
}

/// What it cannot be told was left out before.
pub(super) fn write(wanted: &Wanted, shell: Shell) -> String {
    let word = |text: &str| text.to_owned();
    let mut groups = vec![vec![
        word("http"),
        word("--ignore-stdin"),
        word("--print=hb"),
    ]];
    if let Some((name, password)) = &wanted.user {
        let password = after_sign(password, &[':']).unwrap_or_default();
        groups.push(vec![format!("--auth={name}:{password}")]);
    } else {
        // It would send the ones that the person has for that server.
        groups.push(vec![word("--ignore-netrc")]);
    }
    let mut types = Vec::new();
    let mut file = None;
    match &wanted.body {
        Sent::Nothing => {}
        Sent::Text(body) => groups.push(vec![format!("--raw={body}")]),
        Sent::File(path) => file = after_sign(path, OF_A_WORD),
        Sent::Parts(pieces) => {
            let boundary = boundary();
            types.push(format!(
                "Content-Type:multipart/form-data; boundary={boundary}"
            ));
            // Files are left out before.
            let body: String = stretches_with(pieces, &boundary)
                .into_iter()
                .map(|stretch| match stretch {
                    Stretch::Text(text) => text,
                    Stretch::Boundary | Stretch::File(_) => String::new(),
                })
                .collect();
            groups.push(vec![format!("--raw={body}")]);
        }
    }
    // After `--` nothing is an option, whatever a header is called.
    groups.push(vec![
        word("--"),
        wanted.method.clone(),
        wanted.address.clone(),
    ]);
    for (name, value) in wanted.joined_headers() {
        let value = after_sign(&value, OF_A_WORD).unwrap_or_default();
        groups.push(vec![match value.as_str() {
            "" => format!("{name};"),
            value => format!("{name}:{value}"),
        }]);
    }
    groups.extend(types.into_iter().map(|says| vec![says]));
    groups.extend(file.map(|path| vec![format!("@{path}")]));
    write_command(&groups, shell)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_reads_as_it_is_or_is_not_said() {
        for value in [
            "a:b;c=d@e",
            "=1",
            "@file",
            ":=x",
            r"C:\a b\ñ",
            r"\\:",
            r"a\",
            "",
        ] {
            let written = after_sign(value, OF_A_WORD).unwrap();
            assert_eq!(as_read(&written, OF_A_WORD), value);
            // A sign first would make another one with the `:` of the header.
            assert!(!written.starts_with(OF_A_WORD), "{written}");
        }
        for value in [r"\:", r"a\@b", r"\\\=", r"=\="] {
            assert!(!can_say(value), "{value}");
        }
        assert!(can_say_password(r"a\@b") && !can_say_password(r"a\:b"));
        assert!(!can_say_file("/a;type=b"));
    }

    #[test]
    fn no_header_is_an_option() {
        let wanted = Wanted {
            method: "GET".into(),
            address: "https://a.test/".into(),
            user: None,
            headers: vec![
                ("-o".into(), "../x".into()),
                ("--download".into(), String::new()),
            ],
            body: Sent::Nothing,
        };
        let command = write(&wanted, Shell::Bash);
        let (options, rest) = command.split_once(" -- ").unwrap();
        assert!(!options.contains("-o") && !options.contains("--download"));
        assert!(
            rest.contains("-o:../x") && rest.contains("--download;"),
            "{rest}"
        );
    }
}
