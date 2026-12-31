//! A command's words as its shell reads them, and a word written so that its shell gives it back.
//! Nothing is run and nothing is asked of the system: what a shell would put in the place of
//! something else is said.

use std::collections::HashSet;

use super::Shell;
use crate::collections::is_variable_name;

/// A command, read.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Words {
    pub words: Vec<String>,
    /// The shell's variables, which are `{{name}}` in the words: their values are not here.
    pub variables: Vec<String>,
    /// What the shell would have run or worked out. It is in the words as it is written.
    pub not_run: Vec<String>,
    /// What comes after the command: another one, or where its output goes.
    pub after: String,
    /// How long what is left of the text is, from where the command ends.
    pub left: usize,
    /// A quote, or what else has an end, is never closed.
    pub is_open: bool,
    /// Its quotes are another shell's: one stays where no word has it.
    pub is_broken: bool,
    /// It can be so, but it is not how it is written for this shell.
    pub is_doubtful: bool,
}

impl Words {
    /// Says what is in `text` after the command.
    pub(super) fn says_what_is_after(&mut self, text: &str) {
        let after = text[text.len() - self.left..]
            .trim_matches([';', '\r', '\n', ' ', '\t'])
            .trim_start_matches([')', ';', ' ']);
        if !after.starts_with('#') {
            after.clone_into(&mut self.after);
        }
    }
}

#[cfg(test)]
fn split(text: &str, shell: Shell) -> Words {
    let text = text.trim();
    let mut read = first_of(text, shell);
    read.says_what_is_after(text);
    read
}

/// The first command of `text`, which has no spaces around it. What is after it is only measured:
/// a text can have thousands.
pub(super) fn first_of(text: &str, shell: Shell) -> Words {
    match shell {
        Shell::Bash => bash(text),
        Shell::PowerShell => power_shell(text),
        Shell::Cmd => cmd(text),
    }
}

/// A text that is read letter by letter, and the word under way.
struct Reader<'a> {
    text: &'a str,
    at: usize,
    /// `None` between two words. An empty one is a word too: `''`.
    word: Option<String>,
    read: Words,
    /// The variables so far.
    known: HashSet<String>,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            at: 0,
            word: None,
            read: Words::default(),
            known: HashSet::new(),
        }
    }

    fn left(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.left().chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let letter = self.peek()?;
        self.at += letter.len_utf8();
        Some(letter)
    }

    /// Goes past `start` when it is what comes next.
    fn goes_past(&mut self, start: &str) -> bool {
        let is_it = self.left().starts_with(start);
        if is_it {
            self.at += start.len();
        }
        is_it
    }

    /// Whether a `\` is what comes before.
    fn is_after_a_slash(&self) -> bool {
        self.text[..self.at].ends_with('\\')
    }

    /// Says what the sign after a `^` says of whose the command is: `cmd` has its quotes so, and what
    /// would end the command.
    fn is_escaped_for_cmd(&mut self) {
        let next = self.peek();
        self.read.is_broken |= next == Some('"');
        self.read.is_doubtful |= next.is_some_and(|sign| "&|<>%".contains(sign));
    }

    /// Gives back the `2` of a `2>`: it is no word of the command.
    fn gives_back_a_stream(&mut self) {
        let before = &self.text[..self.at];
        let digits = before.len() - before.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let len = digits.max(usize::from(before.ends_with('*')));
        let is_alone = before[..self.at - len]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        if len > 0 && is_alone {
            self.at -= len;
            // `cmd` has the whole line in one.
            self.word = self.word.take().and_then(|mut word| {
                word.truncate(word.len().saturating_sub(len));
                (!word.is_empty()).then_some(word)
            });
        }
    }

    fn goes_past_line_end(&mut self) -> bool {
        self.goes_past("\r\n") || self.goes_past("\n")
    }

    fn push(&mut self, letter: char) {
        self.word.get_or_insert_default().push(letter);
    }

    fn push_str(&mut self, text: &str) {
        self.word.get_or_insert_default().push_str(text);
    }

    fn ends_word(&mut self) {
        self.read.words.extend(self.word.take());
    }

    fn variable(&mut self, name: &str) {
        self.push_str(&format!("{{{{{name}}}}}"));
        if self.known.insert(name.to_owned()) {
            self.read.variables.push(name.to_owned());
        }
    }

    /// The next `len` bytes are something that the shell would have worked out.
    fn not_run(&mut self, len: usize) {
        let written = &self.left()[..len];
        self.push_str(written);
        self.read.not_run.push(written.to_owned());
        self.at += len;
    }

    /// The same, from its `$`, if it has one, and its `(`.
    fn not_run_in_parentheses(&mut self) {
        let from = usize::from(self.left().starts_with('$'));
        let (len, is_closed) = in_parentheses(&self.left()[from..]);
        self.read.is_open |= !is_closed;
        self.not_run(from + len);
    }

    /// The command ends here.
    fn ends(mut self) -> Words {
        self.ends_word();
        self.read.left = self.left().len();
        self.read
    }
}

/// What `text` starts with, up to a space or to what ends a command. The rest is not looked at: a
/// line can have thousands of them.
pub(super) fn first_word(text: &str) -> &str {
    let is_end = |c: char| c.is_whitespace() || ";&|()<>".contains(c);
    text.split(is_end).next().unwrap_or_default()
}

/// `text` without the `2` of the `2>` that it starts with, or the `*` of PowerShell's `*>`. `None`:
/// it does not start with where something goes.
pub(super) fn where_it_goes(text: &str) -> Option<&str> {
    let digits = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let after = text.strip_prefix('*').unwrap_or(digits);
    after.starts_with(['<', '>']).then_some(after)
}

/// How long the name at the start of `text` is, as shells name their variables.
fn name_len(text: &str) -> usize {
    let is_first = |c: char| c.is_ascii_alphabetic() || c == '_';
    if !text.starts_with(is_first) {
        return 0;
    }
    text.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len())
}

/// How long what `text` starts with is, from its `(` to the `)` that closes it, and whether there
/// is one.
fn in_parentheses(text: &str) -> (usize, bool) {
    let mut open = 0;
    for (at, letter) in text.char_indices() {
        match letter {
            '(' => open += 1,
            ')' => {
                open -= 1;
                if open == 0 {
                    return (at + 1, true);
                }
            }
            _ => {}
        }
    }
    (text.len(), false)
}

fn bash(text: &str) -> Words {
    let mut reader = Reader::new(text);
    while let Some(letter) = reader.peek() {
        match letter {
            ' ' | '\t' | '\r' => {
                reader.next();
                reader.ends_word();
            }
            '#' if reader.word.is_none() => {
                let len = reader.left().find('\n').unwrap_or(reader.left().len());
                reader.at += len;
            }
            '\n' | ';' | '|' | '&' | '(' | ')' => break,
            '<' | '>' => {
                reader.gives_back_a_stream();
                break;
            }
            '\\' => {
                reader.next();
                if !reader.goes_past_line_end()
                    && let Some(letter) = reader.next()
                {
                    reader.push(letter);
                }
            }
            '\'' => {
                reader.next();
                let inside = reader.left();
                let end = inside.find('\'');
                let len = end.unwrap_or(inside.len());
                reader.push_str(&inside[..len]);
                reader.at += (len + 1).min(inside.len());
                reader.read.is_open |= end.is_none();
                // PowerShell has `it''s` so.
                reader.read.is_doubtful |= len > 0 && reader.peek() == Some('\'');
            }
            // `cmd` has its quotes so, and a word processor these ones.
            '^' => {
                reader.next();
                reader.is_escaped_for_cmd();
                reader.push('^');
            }
            letter if reader.word.is_none() && is_of_a_text(letter) => {
                reader.read.is_broken = true;
                reader.next();
                reader.push(letter);
            }
            '"' => {
                reader.next();
                bash_double_quotes(&mut reader);
            }
            '$' if reader.goes_past("$'") => bash_escapes(&mut reader),
            '$' if reader.goes_past("$\"") => bash_double_quotes(&mut reader),
            '$' | '`' => bash_expansion(&mut reader),
            letter => {
                reader.next();
                reader.push(letter);
            }
        }
    }
    let mut read = reader.ends();
    // Windows PowerShell needs `'{\"a\": 1}'`, and it is not a JSON here.
    let is_of_another = |word: &String| word.contains('"') && all_are_escaped(word);
    read.is_doubtful |= read.words.iter().any(is_of_another);
    read
}

/// Whether `letter` is a quote, or what looks like one.
pub(super) fn is_quote(letter: char) -> bool {
    SINGLE.contains(&letter) || DOUBLE.contains(&letter) || ['`', '´'].contains(&letter)
}

/// Whether `letter` is a quote as a word processor writes them.
fn is_of_a_text(letter: char) -> bool {
    !['\'', '"'].contains(&letter) && (SINGLE.contains(&letter) || DOUBLE.contains(&letter))
}

/// Up to the `"` that closes them.
fn bash_double_quotes(reader: &mut Reader<'_>) {
    reader.push_str("");
    let from = reader.at;
    while let Some(letter) = reader.peek() {
        match letter {
            '"' => {
                // `cmd` and PowerShell have a `""` for each one inside.
                let has_any = reader.at > from;
                reader.next();
                reader.read.is_doubtful |= has_any && reader.peek() == Some('"');
                return;
            }
            '\\' => {
                reader.next();
                if reader.goes_past_line_end() {
                    continue;
                }
                match reader.peek() {
                    Some(letter @ ('$' | '`' | '"' | '\\')) => {
                        reader.next();
                        reader.push(letter);
                    }
                    Some(_) | None => reader.push('\\'),
                }
            }
            '$' | '`' => bash_expansion(reader),
            letter => {
                reader.next();
                reader.push(letter);
            }
        }
    }
    reader.read.is_open = true;
}

/// A `$` or a `` ` ``, which the shell would put something else in the place of.
fn bash_expansion(reader: &mut Reader<'_>) {
    let left = reader.left();
    if let Some(inside) = left.strip_prefix('`') {
        let end = inside.find('`');
        let len = end.map_or(left.len(), |at| at + 2);
        // PowerShell goes on in the next line with one, and has its quotes escaped with it.
        reader.read.is_open |= end.is_none();
        reader.read.is_broken |= inside.starts_with(['\r', '\n']);
        reader.read.is_doubtful |= inside.starts_with('"');
        return reader.not_run(len);
    }
    let after = &left[1..];
    if let Some(inside) = after.strip_prefix('{') {
        let end = inside.find('}');
        reader.read.is_open |= end.is_none();
        let len = end.unwrap_or(inside.len());
        if name_len(inside) == len && len > 0 {
            reader.variable(&inside[..len]);
            reader.at += (len + 3).min(left.len());
        } else {
            reader.not_run((len + 3).min(left.len()));
        }
        return;
    }
    if after.starts_with('(') {
        return reader.not_run_in_parentheses();
    }
    let len = name_len(after);
    if len > 0 {
        reader.variable(&after[..len]);
        reader.at += len + 1;
        // PowerShell's `$env:NAME`.
        let is_env = after[..len].eq_ignore_ascii_case("env");
        reader.read.is_doubtful |= is_env && after[len..].starts_with(':');
    } else if after.starts_with(|c: char| c.is_ascii_digit() || "@*#?$!-".contains(c)) {
        reader.not_run(2);
    } else {
        reader.next();
        reader.push('$');
    }
}

/// Up to the `'` that closes a `$'`: with the escapes of C.
fn bash_escapes(reader: &mut Reader<'_>) {
    // Bytes, not letters: `\xc3\xb1` is one letter.
    let mut bytes: Vec<u8> = Vec::new();
    let mut is_closed = false;
    while let Some(letter) = reader.next() {
        if letter == '\'' {
            is_closed = true;
            break;
        }
        if letter != '\\' {
            bytes.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
            continue;
        }
        let Some(escaped) = reader.next() else {
            bytes.push(b'\\');
            break;
        };
        let mut number = |most: usize, base: u32| {
            let left = reader.left();
            let len = left
                .chars()
                .take(most)
                .take_while(|c| c.is_digit(base))
                .count();
            reader.at += len;
            u32::from_str_radix(&left[..len], base).ok()
        };
        let one = match escaped {
            'n' => b'\n',
            't' => b'\t',
            'r' => b'\r',
            'a' => 7,
            'b' => 8,
            'e' | 'E' => 27,
            'f' => 12,
            'v' => 11,
            'x' => match number(2, 16) {
                Some(value) => value.to_le_bytes()[0],
                None => {
                    bytes.extend_from_slice(b"\\x");
                    continue;
                }
            },
            'u' | 'U' => {
                let most = if escaped == 'u' { 4 } else { 8 };
                let letter = number(most, 16).and_then(char::from_u32);
                let letter = letter.unwrap_or(char::REPLACEMENT_CHARACTER);
                bytes.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
                continue;
            }
            '0'..='7' => {
                reader.at -= 1;
                let left = reader.left();
                let is_octal = |c: &char| c.is_digit(8);
                let len = left.chars().take(3).take_while(is_octal).count();
                reader.at += len;
                let value = u32::from_str_radix(&left[..len], 8).unwrap_or_default();
                value.to_le_bytes()[0]
            }
            '\\' | '\'' | '"' | '?' => escaped.to_string().as_bytes()[0],
            other => {
                bytes.push(b'\\');
                bytes.extend_from_slice(other.encode_utf8(&mut [0; 4]).as_bytes());
                continue;
            }
        };
        bytes.push(one);
    }
    reader.read.is_open |= !is_closed;
    reader.push_str(&String::from_utf8_lossy(&bytes));
}

/// PowerShell takes the quotes of a text written by hand or by a word processor for its own.
const SINGLE: [char; 5] = ['\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}'];
const DOUBLE: [char; 4] = ['"', '\u{201c}', '\u{201d}', '\u{201e}'];

/// What `write` puts around a command that needs it.
const AS_BEFORE: &str = "$PSNativeCommandArgumentPassing = 'Legacy'";

/// What is between a command and the next thing.
const GAPS: [char; 5] = [';', '\r', '\n', ' ', '\t'];

/// What is after the start of a command that was written by us: its words have the quotes of what
/// a program is given.
pub(super) fn after_our_start(text: &str) -> Option<&str> {
    let inside = text.strip_prefix("& {")?.trim_start();
    Some(inside.strip_prefix(AS_BEFORE)?.trim_start_matches(GAPS))
}

fn power_shell(text: &str) -> Words {
    let ours = after_our_start(text);
    let is_ours = ours.is_some();
    let mut reader = Reader::new(ours.unwrap_or_else(|| {
        // `& "C:\…\curl.exe"` runs what it says.
        let after = text.strip_prefix('&').map(str::trim_start);
        after
            .filter(|after| !after.starts_with('{'))
            .unwrap_or(text)
    }));
    let mut as_written = Vec::new();
    // The last `(` or `{` in a word that is in no quotes, by the word it is in.
    let mut opened = None;
    while let Some(letter) = reader.peek() {
        match letter {
            ' ' | '\t' | '\r' => {
                reader.next();
                reader.ends_word();
            }
            '#' if reader.word.is_none() => {
                let len = reader.left().find('\n').unwrap_or(reader.left().len());
                reader.at += len;
            }
            '\n' | ';' | '|' | '&' | '>' | ')' | '}' => {
                // `https://a/{id}` is one word for the others.
                let opens = if letter == ')' { '(' } else { '{' };
                let has_it =
                    reader.word.is_some() && opened == Some((reader.read.words.len(), opens));
                reader.read.is_doubtful |= [')', '}'].contains(&letter) && has_it;
                if letter == '>' {
                    reader.gives_back_a_stream();
                }
                break;
            }
            '(' if reader.word.is_none() => reader.not_run_in_parentheses(),
            '-' if reader.word.is_none() && is_as_written(reader.left()) => {
                as_written = rest_as_written(&mut reader);
                break;
            }
            '^' => {
                reader.next();
                reader.is_escaped_for_cmd();
                reader.push('^');
            }
            '@' if reader.word.is_none() && here_string(&mut reader) => {}
            '`' => {
                reader.next();
                if reader.goes_past_line_end() {
                    reader.ends_word();
                } else {
                    escaped_by_a_tick(&mut reader);
                }
            }
            letter if SINGLE.contains(&letter) => {
                reader.read.is_broken |= reader.is_after_a_slash();
                reader.next();
                reader.push_str("");
                let mut is_closed = false;
                while let Some(letter) = reader.next() {
                    if SINGLE.contains(&letter) {
                        match reader.peek() {
                            Some(again) if SINGLE.contains(&again) => {
                                reader.next();
                                reader.push(again);
                            }
                            Some(_) | None => {
                                is_closed = true;
                                break;
                            }
                        }
                    } else {
                        reader.push(letter);
                    }
                }
                reader.read.is_open |= !is_closed;
            }
            letter if DOUBLE.contains(&letter) => {
                reader.read.is_broken |= reader.is_after_a_slash();
                reader.next();
                reader.push_str("");
                let mut is_closed = false;
                while let Some(letter) = reader.peek() {
                    if letter == '$' {
                        power_shell_expansion(&mut reader);
                        continue;
                    }
                    // The others have a `"` inside so. A folder ends so too: `"C:\a b\"`.
                    let is_escaped = letter == '"' && reader.is_after_a_slash();
                    reader.next();
                    if letter == '`' {
                        escaped_by_a_tick(&mut reader);
                    } else if DOUBLE.contains(&letter) {
                        match reader.peek() {
                            Some(again) if DOUBLE.contains(&again) => {
                                reader.next();
                                reader.push(again);
                            }
                            after => {
                                let goes_on =
                                    |c: char| !(c.is_whitespace() || ";|&)},".contains(c));
                                reader.read.is_broken |= is_escaped && after.is_some_and(goes_on);
                                is_closed = true;
                                break;
                            }
                        }
                    } else {
                        reader.push(letter);
                    }
                }
                reader.read.is_open |= !is_closed;
            }
            '$' => power_shell_expansion(&mut reader),
            letter => {
                if ['(', '{'].contains(&letter) {
                    opened = Some((reader.read.words.len(), letter));
                }
                reader.next();
                reader.push(letter);
            }
        }
    }
    if is_ours && let Some(after) = reader.left().trim_start_matches(GAPS).strip_prefix('}') {
        // What closes it is of the command, and what is after that is another.
        reader.at = reader.text.len() - after.len();
    }
    let mut read = reader.ends();
    for word in &mut read.words {
        *word = given_to_a_program(word, is_ours);
    }
    read.words.extend(as_written);
    read
}

/// Whether `text` starts with the `--%` after which PowerShell gives the rest of a line as it is.
fn is_as_written(text: &str) -> bool {
    let after = text.strip_prefix("--%");
    after.is_some_and(|after| after.is_empty() || after.starts_with(char::is_whitespace))
}

/// The words that a program makes of what is after a `--%`: up to the end of the line, or to a `|`
/// that is in no quotes. Only the variables of `cmd` have a value there.
fn rest_as_written(reader: &mut Reader<'_>) -> Vec<String> {
    reader.at += "--%".len();
    let mut in_quotes = false;
    while let Some(letter) = reader.peek() {
        match letter {
            '\n' => break,
            '|' if !in_quotes => break,
            '%' if let Some(name) = variable_of_cmd(reader.left()) => {
                reader.variable(name);
                reader.at += name.len() + 2;
            }
            letter => {
                in_quotes ^= letter == '"';
                reader.next();
                reader.push(letter);
            }
        }
    }
    let line = reader.word.take().unwrap_or_default();
    let own = words_of_a_program(line.trim());
    reader.read.is_open |= own.is_open;
    reader.read.is_broken |= own.has_other_quotes;
    own.words
}

/// What is after a `` ` ``.
fn escaped_by_a_tick(reader: &mut Reader<'_>) {
    match reader.next() {
        Some('n') => reader.push('\n'),
        Some('t') => reader.push('\t'),
        Some('r') => reader.push('\r'),
        Some('0') => reader.push('\0'),
        Some(letter) => reader.push(letter),
        None => {}
    }
}

/// `@'`, lines, and `'@` at the start of one. `false`: it is not one.
fn here_string(reader: &mut Reader<'_>) -> bool {
    let left = reader.left();
    for quote in ['\'', '"'] {
        let start = format!("@{quote}");
        let Some(inside) = left.strip_prefix(&start) else {
            continue;
        };
        let inside = inside.trim_start_matches([' ', '\t']);
        let first = inside.strip_prefix("\r\n").or(inside.strip_prefix('\n'));
        let Some(lines) = first else {
            continue;
        };
        let end = format!("\n{quote}@");
        // With nothing in it, its end is the line after its start.
        let (len, past) = match lines.find(&end) {
            _ if lines.starts_with(&end[1..]) => (0, 2),
            Some(at) => (at, at + end.len()),
            None => {
                reader.read.is_open = true;
                (lines.len(), lines.len())
            }
        };
        let text = &lines[..len];
        reader.push_str(text.strip_suffix('\r').unwrap_or(text));
        reader.at = reader.text.len() - lines.len() + past;
        return true;
    }
    false
}

fn power_shell_expansion(reader: &mut Reader<'_>) {
    let left = reader.left();
    let after = &left[1..];
    if after.starts_with('(') {
        return reader.not_run_in_parentheses();
    }
    let (inside, around) = match after.strip_prefix('{') {
        Some(inside) => {
            let end = inside.find('}');
            reader.read.is_open |= end.is_none();
            (&inside[..end.unwrap_or(inside.len())], 3)
        }
        None => (after, 1),
    };
    // `$env:NAME` is of the system, and `$script:name` of a place.
    let first = name_len(inside);
    let second = inside[first..].strip_prefix(':').map_or(0, name_len);
    let (from, len) = if first > 0 && second > 0 {
        (first + 1, second)
    } else {
        (0, first)
    };
    let whole = from + len;
    if len == 0 || (around == 3 && whole != inside.len()) {
        if around == 3 {
            let len = (inside.len() + 3).min(left.len());
            return reader.not_run(len);
        }
        reader.next();
        return reader.push('$');
    }
    reader.variable(&inside[from..whole]);
    reader.at += (whole + around).min(left.len());
}

/// Whether each `"` of `word` has a `\` before it.
fn all_are_escaped(word: &str) -> bool {
    let mut quotes = word.match_indices('"');
    quotes.all(|(at, _)| word[..at].ends_with('\\'))
}

/// What a program is given of `word`. Windows PowerShell lets its `"` end a word, so they are
/// written `\"` for it. `always`: it was written so.
fn given_to_a_program(word: &str, always: bool) -> String {
    if !(always || (word.contains('"') && all_are_escaped(word))) {
        return word.to_owned();
    }
    let mut given = String::with_capacity(word.len());
    let mut slashes = 0;
    for letter in word.chars() {
        match letter {
            '\\' => slashes += 1,
            '"' => {
                // Half of them are of the ones before it, and the last one its own.
                given.push_str(&"\\".repeat(slashes / 2));
                // One that is not escaped goes around the word, and is no letter of it.
                if slashes % 2 == 1 || !always {
                    given.push('"');
                }
                slashes = 0;
            }
            letter => {
                given.push_str(&"\\".repeat(slashes));
                slashes = 0;
                given.push(letter);
            }
        }
    }
    given.push_str(&"\\".repeat(slashes));
    given
}

/// `cmd` first takes out its own signs, and then the program splits the line it is given.
fn cmd(text: &str) -> Words {
    let mut reader = Reader::new(text);
    let mut in_quotes = false;
    while let Some(letter) = reader.peek() {
        match letter {
            '%' => match variable_of_cmd(reader.left()) {
                Some(name) => {
                    reader.variable(name);
                    reader.at += name.len() + 2;
                }
                None => {
                    reader.next();
                    reader.push('%');
                }
            },
            '^' if !in_quotes => {
                reader.next();
                reader.goes_past_line_end();
                // It is a letter as any other, a line's end too.
                reader.goes_past("\r");
                if let Some(letter) = reader.next() {
                    reader.push(letter);
                }
            }
            '\r' if reader.left().starts_with("\r\n") => {
                reader.next();
            }
            '\n' => break,
            '&' | '|' if !in_quotes => break,
            '<' | '>' if !in_quotes => {
                reader.gives_back_a_stream();
                break;
            }
            letter => {
                in_quotes ^= letter == '"';
                reader.next();
                reader.push(letter);
            }
        }
    }
    let line = reader.word.take().unwrap_or_default();
    let mut read = reader.ends();
    let own = words_of_a_program(&line);
    read.words = own.words;
    read.is_open = own.is_open;
    read.is_broken = own.has_other_quotes;
    // It is what is around the command for PowerShell.
    read.is_doubtful = own.has_a_loose_end;
    read
}

/// The `NAME` of the `%NAME%` that `text` starts with. An address has `%` of its own: `%C3%B1`.
fn variable_of_cmd(text: &str) -> Option<&str> {
    let after = text.strip_prefix('%')?;
    let len = name_len(after);
    let (name, rest) = (&after[..len], after[len..].strip_prefix('%')?);
    let is_byte = |text: &str| {
        let two = text.as_bytes().get(..2);
        two.is_some_and(|two| two.iter().all(u8::is_ascii_hexdigit))
    };
    let is_encoded = is_byte(name) && (len == 2 || is_byte(rest));
    (!is_encoded && is_variable_name(name)).then_some(name)
}

/// What a program of Windows makes of its line.
struct OfAProgram {
    words: Vec<String>,
    /// A quote is not closed.
    is_open: bool,
    /// Single ones are letters there, and go around nothing.
    has_other_quotes: bool,
    /// A `)` that is in no quotes closes nothing. The quotes are the program's: for `cmd` the text
    /// of `"{\"a\": \":)\"}"` is out of them.
    has_a_loose_end: bool,
}

fn words_of_a_program(line: &str) -> OfAProgram {
    let is_quote = |c: char| c == '\'' || is_of_a_text(c);
    let mut has_other_quotes = false;
    let (mut parentheses, mut has_a_loose_end) = (0_usize, false);
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut in_quotes = false;
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        if !in_quotes && is_quote(letter) {
            let is_first = word
                .as_ref()
                .is_none_or(|word| ["", "$"].contains(&&**word));
            let is_last = letters.peek().is_none_or(|next| next.is_whitespace());
            has_other_quotes |= is_first || is_last;
        }
        match letter {
            '(' if !in_quotes => parentheses += 1,
            ')' if !in_quotes && parentheses == 0 => has_a_loose_end = true,
            ')' if !in_quotes => parentheses -= 1,
            _ => {}
        }
        match letter {
            ' ' | '\t' if !in_quotes => words.extend(word.take()),
            '\\' => {
                let mut slashes = 1;
                while letters.next_if_eq(&'\\').is_some() {
                    slashes += 1;
                }
                let word = word.get_or_insert_default();
                if letters.peek() != Some(&'"') {
                    word.push_str(&"\\".repeat(slashes));
                    continue;
                }
                word.push_str(&"\\".repeat(slashes / 2));
                if slashes % 2 == 1 {
                    letters.next();
                    word.push('"');
                }
            }
            '"' => {
                let word = word.get_or_insert_default();
                if in_quotes && letters.next_if_eq(&'"').is_some() {
                    word.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
            }
            letter => word.get_or_insert_default().push(letter),
        }
    }
    words.extend(word);
    OfAProgram {
        words,
        is_open: in_quotes,
        has_other_quotes,
        has_a_loose_end,
    }
}

/// `words` as a command that `shell` reads as those words, whatever they have in them. Each
/// group goes in a line of its own.
pub(crate) fn write(groups: &[Vec<String>], shell: Shell) -> String {
    let (go_on, write): (&str, fn(&str) -> String) = match shell {
        Shell::Bash => (" \\\n  ", for_bash),
        Shell::PowerShell => (" `\n  ", for_power_shell),
        Shell::Cmd => (" ^\n  ", for_cmd),
    };
    let lines: Vec<String> = groups
        .iter()
        .map(|words| words.iter().map(|word| write(word)).collect::<Vec<_>>())
        .map(|words| words.join(" "))
        .collect();
    let command = lines.join(go_on);
    let is_changed = |word: &String| *word != given_by_power_shell(word);
    if shell == Shell::PowerShell && groups.iter().flatten().any(is_changed) {
        // How a program is given its words is another thing since PowerShell 7.3. Asked for so,
        // and only here, every version does what Windows PowerShell does.
        return format!("& {{ {AS_BEFORE}\n{command}\n}}");
    }
    command
}

fn is_plain(word: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_./:=+,".contains(c);
    !word.is_empty() && word.chars().all(is_plain)
}

fn for_bash(word: &str) -> String {
    if is_plain(word) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', "'\\''"))
}

fn for_power_shell(word: &str) -> String {
    // A comma would make a list of it, and `-a.b` is two words.
    if is_plain(word) && !word.contains(',') && !(word.starts_with('-') && word.contains('.')) {
        return word.to_owned();
    }
    let mut written = String::from("'");
    for letter in given_by_power_shell(word).chars() {
        written.push(letter);
        if SINGLE.contains(&letter) {
            written.push(letter);
        }
    }
    written.push('\'');
    written
}

/// `word` as PowerShell has to give it to a program. It puts quotes around one with a space, and
/// what is in quotes already goes as it is.
fn given_by_power_shell(word: &str) -> String {
    // Windows PowerShell gives no empty word. And the slashes that would be before the last quote
    // are escaped by PowerShell since its version 6, and not by the one of Windows.
    let ends_in_slash = word.ends_with('\\') && word.contains(char::is_whitespace);
    if word.is_empty() || ends_in_slash {
        return format!("\"{}\"", for_a_program(word, true));
    }
    for_a_program(word, false)
}

/// `word` with what a program of Windows would not take for a letter escaped. The quotes around
/// it, if it goes `in_quotes`, are not here.
fn for_a_program(word: &str, in_quotes: bool) -> String {
    let mut given = String::with_capacity(word.len());
    let mut slashes = 0;
    for letter in word.chars() {
        match letter {
            '\\' => slashes += 1,
            '"' => {
                given.push_str(&"\\".repeat(slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        given.push(letter);
    }
    if in_quotes {
        given.push_str(&"\\".repeat(slashes));
    }
    given
}

fn for_cmd(word: &str) -> String {
    if is_plain(word) {
        return word.to_owned();
    }
    let given = for_a_program(word, true);
    // `cmd` counts quotes in its own way, so none is a quote for it: every sign is escaped.
    let mut written = String::from("^\"");
    let mut letters = given.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            // The first one goes on in the next line, and the second is the line's end.
            '\n' => written.push_str("^\n\n"),
            '\r' if letters.peek() == Some(&'\n') => {}
            // A `%` is not one: `%NAME^%` is no variable.
            letter if letter.is_alphanumeric() || " \t-_./:=+,;'~*?@#$[]{}\r".contains(letter) => {
                written.push(letter);
            }
            letter => {
                written.push('^');
                written.push(letter);
            }
        }
    }
    written.push_str("^\"");
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str, shell: Shell) -> Vec<String> {
        split(text, shell).words
    }

    #[test]
    fn bash_quotes_are_read() {
        for (text, expected) in [
            ("a  b\tc", vec!["a", "b", "c"]),
            ("a '' \"\"", vec!["a", "", ""]),
            ("'a b'\"c d\"e\\ f", vec!["a bc de f"]),
            (
                r#"'it'\''s' "say \"hi\" \n \\""#,
                vec!["it's", r#"say "hi" \n \"#],
            ),
            ("a \\\n  b \\\r\n c", vec!["a", "b", "c"]),
            ("\"a\\\nb\"", vec!["ab"]),
            ("'two\nlines'", vec!["two\nlines"]),
            (
                r"$'\'\x41\xc3\xb1\u00f1\n\t\\\101\q\''",
                vec!["'Aññ\n\t\\A\\q'"],
            ),
            (r"$'\u21 \u{'", vec!["! \u{fffd}{"]),
            ("a # and this is not read", vec!["a"]),
            ("a#b", vec!["a#b"]),
            ("'never closed", vec!["never closed"]),
            ("\"never closed", vec!["never closed"]),
            ("ends in \\", vec!["ends", "in"]),
            ("a$ $", vec!["a$", "$"]),
            ("ñ 'ñ' \"ñ\" \\ñ", vec!["ñ", "ñ", "ñ", "ñ"]),
        ] {
            assert_eq!(words(text, Shell::Bash), expected, "{text}");
        }
    }

    #[test]
    fn what_bash_would_work_out_is_said_and_never_done() {
        let read = split(
            "a \"$TOKEN ${USER}x\" '$NOT' $(date +%s) `id` \"$(echo ')')\" ${A:-b} $1 $TOKEN",
            Shell::Bash,
        );
        assert_eq!(read.variables, ["TOKEN", "USER"]);
        assert_eq!(read.words[1], "{{TOKEN}} {{USER}}x");
        assert_eq!(read.words[2], "$NOT");
        assert_eq!(read.not_run[..2], ["$(date +%s)", "`id`"]);
        assert_eq!(read.not_run[3..], ["${A:-b}", "$1"]);
        for (text, expected, after) in [
            ("a b | jq .", vec!["a", "b"], "| jq ."),
            ("a b > out.json", vec!["a", "b"], "> out.json"),
            ("a b 2>/dev/null", vec!["a", "b"], "2>/dev/null"),
            ("a b;", vec!["a", "b"], ""),
            ("a b\n# a comment", vec!["a", "b"], ""),
            ("a b\n\nrm -rf /", vec!["a", "b"], "rm -rf /"),
            ("a && b", vec!["a"], "&& b"),
            ("a 'x|y&z;'", vec!["a", "x|y&z;"], ""),
        ] {
            let read = split(text, Shell::Bash);
            assert_eq!(
                (read.words, read.after),
                (words_of(&expected), after.into())
            );
        }
        for text in [
            "$(", "${", "`", "$(a", "\"$(", "$'", "$'\\", "\\", "$", "2>",
        ] {
            split(text, Shell::Bash);
        }
    }

    fn words_of(words: &[&str]) -> Vec<String> {
        words.iter().map(|&word| word.to_owned()).collect()
    }

    #[test]
    fn power_shell_quotes_are_read() {
        for (text, expected) in [
            (
                "a 'it''s' \"b `\"c`\" \"\"d\"\"\"",
                vec!["a", "it's", "b \"c\" \"d\""],
            ),
            ("a `\n  b `\r\n c", vec!["a", "b", "c"]),
            ("a `$b `` \"`n`t\"", vec!["a", "$b", "`", "\n\t"]),
            ("a 'C:\\x\\'", vec!["a", "C:\\x\\"]),
            // As a program is given it by Windows PowerShell, and by the ones since 7.3.
            (r#"a '{\"b\":\"c \\\"d\"}'"#, vec!["a", r#"{"b":"c \"d"}"#]),
            (r#"a '{"b":"c \"d"}'"#, vec!["a", r#"{"b":"c \"d"}"#]),
            ("a @'\n{\"b\": 'c'}\n'@ d", vec!["a", "{\"b\": 'c'}", "d"]),
            ("a @\"\r\nb\r\nc\r\n\"@", vec!["a", "b\r\nc"]),
            ("a @'\n'@", vec!["a", ""]),
            ("a @b user@host", vec!["a", "@b", "user@host"]),
            ("& 'C:\\curl.exe' a", vec!["C:\\curl.exe", "a"]),
            ("a ‘b c’ “d e”", vec!["a", "b c", "d e"]),
        ] {
            assert_eq!(words(text, Shell::PowerShell), expected, "{text}");
        }
        let read = split(
            "a \"$env:TOKEN $user ${b} $(Get-Date)\" '$no' (1+2) | ConvertFrom-Json",
            Shell::PowerShell,
        );
        assert_eq!(read.words[1], "{{TOKEN}} {{user}} {{b}} $(Get-Date)");
        assert_eq!(read.words[2], "$no");
        assert_eq!(read.not_run, ["$(Get-Date)", "(1+2)"]);
        assert_eq!(read.after, "| ConvertFrom-Json");
        for text in [
            "$(", "${", "`", "@'", "@'\n", "@\"\n", "\"$", "'", "& {", "&",
        ] {
            split(text, Shell::PowerShell);
        }
    }

    #[test]
    fn a_word_that_ends_in_slashes_goes_in_its_own_quotes_in_power_shell() {
        let written = |word: &str| {
            let text = write(&[vec!["curl.exe".into(), word.into()]], Shell::PowerShell);
            assert_eq!(words(&text, Shell::PowerShell)[1], word, "{text}");
            text
        };
        let changed = |word: &str| format!("& {{ {AS_BEFORE}\ncurl.exe {word}\n}}");
        assert_eq!(written("a \\"), changed(r#"'"a \\"'"#));
        assert_eq!(written("\"a\" b\\\\"), changed(r#"'"\"a\" b\\\\"'"#));
        assert_eq!(written(""), changed("'\"\"'"));
        // With no space nobody puts quotes around it.
        assert_eq!(written("C:\\a\\"), "curl.exe 'C:\\a\\'");
        assert_eq!(written("a b"), "curl.exe 'a b'");
    }

    #[test]
    fn cmd_quotes_are_read() {
        for (text, expected) in [
            (
                r#"a "b c" "d \"e\"" "f ""g""""#,
                vec!["a", "b c", "d \"e\"", "f \"g\""],
            ),
            ("a ^\n  b ^\r\n c", vec!["a", "b", "c"]),
            ("a ^\"b ^& c^\" \"d ^& e\"", vec!["a", "b & c", "d ^& e"]),
            ("a ^\"b^\n\nc^\"", vec!["a", "b\nc"]),
            ("a ^\"^\\^\"b^\\^\"^\"", vec!["a", "\"b\""]),
            (r#"a "C:\x\\" C:\y\ "#, vec!["a", "C:\\x\\", "C:\\y\\"]),
            ("a 'b c'", vec!["a", "'b", "c'"]),
            (
                "a %C3%B1 50% %41BC%20",
                vec!["a", "%C3%B1", "50%", "%41BC%20"],
            ),
        ] {
            assert_eq!(words(text, Shell::Cmd), expected, "{text}");
        }
        let read = split("a \"%TOKEN%\" %ACCESS_TOKEN% ^%NO^% & del *", Shell::Cmd);
        assert_eq!(read.words, ["a", "{{TOKEN}}", "{{ACCESS_TOKEN}}", "%NO%"]);
        assert_eq!(read.after, "& del *");
        for text in ["^", "%", "%a", "\"", "\\", "^\n", "\"\\"] {
            split(text, Shell::Cmd);
        }
    }

    /// The real shells are asked in `tests/curl_shells.rs`.
    #[test]
    fn a_word_is_written_as_its_shell_reads_it() {
        let nasty = [
            "",
            "plain",
            "two words",
            "it's \"quoted\"",
            "\\",
            "ends in a slash \\",
            "C:\\a b\\\\\"c\\\"",
            "$TOKEN ${A} $(id) `id` $'x'",
            "%PATH% %C3%B1 ^ & | < > ( ) !x!",
            "two\nlines\r\n\tand \"three\"",
            "ñ ’typographic‘ “quotes”",
            "{\"a\": [1, {\"b\": \"c\\\\ \\\"d\\\"\"}]}",
            "-a.b",
            "a,b",
            "#no comment",
            "@file",
            "; rm -rf /",
        ];
        for shell in Shell::ALL {
            let given = ["curl"].iter().chain(&nasty).map(|&w| w.to_owned());
            let given: Vec<String> = given.collect();
            let groups: Vec<Vec<String>> = given.chunks(2).map(<[String]>::to_vec).collect();
            let written = write(&groups, shell);
            let read = split(&written, shell);
            // `cmd` has one line end.
            let expected: Vec<String> = match shell {
                Shell::Cmd => given.iter().map(|w| w.replace("\r\n", "\n")).collect(),
                Shell::Bash | Shell::PowerShell => given,
            };
            assert_eq!(read.words, expected, "{written}");
            assert_eq!((read.variables.len(), read.not_run.len()), (0, 0));
            assert_eq!(read.after, "", "{written}");
        }
    }
}
