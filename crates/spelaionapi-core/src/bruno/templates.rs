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
        let name = after[..end].trim();
        if !is_name(name) {
            continue;
        }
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
                whole: name.to_owned(),
            },
            None => Piece::Name(in_parts(name)),
        });
    }
    if from < text.len() {
        found.push(Piece::Text(text[from..].to_owned()));
    }
    found
}

/// `a[0].b` is `a.0.b`: a list has its values by number.
fn in_parts(name: &str) -> String {
    let mut now = String::with_capacity(name.len());
    let mut rest = name;
    while let Some((before, after)) = rest.split_once('[') {
        let Some((n, after)) = after.split_once(']') else {
            break;
        };
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return name.to_owned();
        }
        now.push_str(before);
        now.push('.');
        now.push_str(n);
        rest = after;
    }
    now.push_str(rest);
    now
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
        };
        assert_eq!(pieces("{{?Your PIN}}"), [asked]);
    }
}
