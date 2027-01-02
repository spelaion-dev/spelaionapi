//! What is written between braces in a text of Bruno's: a variable, one of the values that it
//! makes up (`{{$guid}}`), or a question (`{{?Name}}`).

use crate::importing::Piece;
use crate::postman::{for_people, is_name};

pub(super) fn pieces(text: &str) -> Vec<Piece> {
    let mut found = Vec::new();
    let mut from = 0;
    let mut at = 0;
    while let Some(len) = text[at..].find("{{") {
        let start = at + len;
        let after = &text[start + 2..];
        // `{{{a}}}` has its variable after the first `{`.
        at = start + 1;
        let Some(end) = after
            .find(['{', '}'])
            .filter(|end| after[*end..].starts_with("}}"))
        else {
            continue;
        };
        let written = after[..end].trim();
        // A question can have any text.
        let name = if written.starts_with(['?', '$']) {
            is_name(written).then(|| written.to_owned())
        } else {
            in_parts(written)
        };
        let Some(name) = name else {
            continue;
        };
        at = start + 2 + end + 2;
        // Each of these is called here as those of Postman's are.
        if name.starts_with('$') {
            continue;
        }
        if start > from {
            found.push(Piece::Text(text[from..start].to_owned()));
        }
        from = at;
        found.push(match name.strip_prefix('?') {
            Some(asked) => Piece::Worked {
                called: format!(
                    "prompt.{}",
                    asked.split(':').next().unwrap_or_default().trim()
                ),
                shown: for_people(&format!("{{{{{name}}}}}")),
                whole: name.clone(),
                uses: Vec::new(),
            },
            None => Piece::Name(name),
        });
    }
    if from < text.len() {
        found.push(Piece::Text(text[from..].to_owned()));
    }
    found
}

/// The variable that `written` is, with a dot before each part: `a[0].b` is `a.0.b`, and `a["b"]`,
/// `a['b']` and `a[b]` are `a.b`. Bruno looks for each as `get` of lodash does.
fn in_parts(written: &str) -> Option<String> {
    if !written.contains('[') {
        return is_name(written).then(|| written.to_owned());
    }
    let mut parts: Vec<String> = Vec::new();
    // What is in quotes can be anything, and the rest is as in any other name.
    let mut others = String::new();
    let mut rest = written;
    while let Some(first) = rest.chars().next() {
        if let Some((part, after)) = rest.strip_prefix('[').and_then(in_quotes) {
            parts.push(part);
            others.push('x');
            rest = after;
        } else if matches!(first, '.' | '[' | ']') {
            rest = &rest[1..];
        } else {
            let end = rest.find(['.', '[', ']']).unwrap_or(rest.len());
            parts.push(rest[..end].to_owned());
            others.push_str(&rest[..end]);
            rest = &rest[end..];
        }
    }
    is_name(&others).then(|| parts.join("."))
}

/// What `text` starts with, when it is in quotes and a `]` closes it, and what is after.
fn in_quotes(text: &str) -> Option<(String, &str)> {
    let mut letters = text.char_indices();
    let (_, quote) = letters.next().filter(|(_, c)| matches!(c, '"' | '\''))?;
    let mut part = String::new();
    while let Some((at, letter)) = letters.next() {
        if letter == quote {
            let after = text[at + 1..].strip_prefix(']')?;
            return Some((part, after));
        }
        part.push(if letter == '\\' {
            letters.next()?.1
        } else {
            letter
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_its_variables_and_what_is_between_them() {
        let text = |text: &str| Piece::Text(text.to_owned());
        let name = |name: &str| Piece::Name(name.to_owned());
        for (written, expected) in [
            ("", vec![]),
            ("{ {{ }}", vec![text("{ {{ }}")]),
            (
                "{{a}}/{{ b-c }}?",
                vec![name("a"), text("/"), name("b-c"), text("?")],
            ),
            (
                "{\"a\":{{{b}}}}",
                vec![text("{\"a\":{"), name("b"), text("}}")],
            ),
            (
                "{{user.name}}{{l[0].x}}",
                vec![name("user.name"), name("l.0.x")],
            ),
            (
                "{{a[\"b\"]}}{{ a['b.c'][0].d }}{{a[b]}}{{[\"a\"]}}",
                vec![name("a.b"), name("a.b.c.0.d"), name("a.b"), name("a")],
            ),
            (
                r#"{{a["b\"c"]}}{{a['b\'c\\']}}"#,
                vec![name("a.b\"c"), name(r"a.b'c\")],
            ),
            // One that is not closed, and a JSON.
            ("{{a[\"b]}}", vec![text("{{a[\"b]}}")]),
            ("{{\"a\": [\"b\"]}}", vec![text("{{\"a\": [\"b\"]}}")]),
            ("{{$guid}}-{{a}}", vec![text("{{$guid}}-"), name("a")]),
            ("{{#if}}", vec![text("{{#if}}")]),
            ("{{process.env.KEY}}", vec![name("process.env.KEY")]),
        ] {
            assert_eq!(pieces(written), expected, "{written}");
        }
        let asked = Piece::Worked {
            called: "prompt.Your PIN".to_owned(),
            shown: "{{?Your PIN}}".to_owned(),
            whole: "?Your PIN".to_owned(),
            uses: Vec::new(),
        };
        assert_eq!(pieces("{{?Your PIN}}"), [asked]);
    }
}
