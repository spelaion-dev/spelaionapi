//! PowerShell, with `Invoke-WebRequest`: from its version 7, which has what it needs.

use super::wanted::{Sent, Stretch, Wanted, stretches};
use crate::trust::visible;

/// What it reads as a quote, besides `'`.
const SINGLE: [char; 5] = ['\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}'];

/// `text` between single quotes, where nothing is a variable. What cannot be seen there is
/// written by its number, between two of them.
fn text(text: &str) -> String {
    let mut pieces: Vec<String> = Vec::new();
    let mut under_way: Option<String> = None;
    for c in text.chars() {
        let one = c.to_string();
        let stays =
            c == ' ' || (!c.is_control() && !c.is_whitespace() && visible(&one, false) == one);
        if stays {
            let written = under_way.get_or_insert_default();
            written.push(c);
            if SINGLE.contains(&c) {
                written.push(c);
            }
            continue;
        }
        pieces.extend(under_way.take().map(|written| format!("'{written}'")));
        let number = u32::from(c);
        pieces.push(if number > 0xffff {
            format!("[char]::ConvertFromUtf32(0x{number:x})")
        } else {
            format!("[char]0x{number:x}")
        });
    }
    pieces.extend(under_way.map(|written| format!("'{written}'")));
    match &pieces[..] {
        [] => "''".to_owned(),
        [one] if one.starts_with('\'') => one.clone(),
        // The first one says that they are texts, and not numbers to add.
        [first, ..] if first.starts_with('\'') => format!("({})", pieces.join(" + ")),
        _ => format!("('' + {})", pieces.join(" + ")),
    }
}

/// `body` in its lines, as the bytes that it goes in.
fn bytes(body: &str) -> String {
    let lines: Vec<String> = body.split('\n').map(text).collect();
    let whole = match &lines[..] {
        [one] => one.clone(),
        lines => format!(
            "(@(\n        {}\n    ) -join \"`n\")",
            lines.join("\n        ")
        ),
    };
    format!("[Text.Encoding]::UTF8.GetBytes({whole})")
}

pub(super) fn write(wanted: &Wanted) -> String {
    let mut code = String::new();
    let body = match &wanted.body {
        Sent::Nothing => None,
        Sent::Text(body) => Some(bytes(body)),
        Sent::File(path) => Some(of_a_file(path)),
        Sent::Parts(pieces) => {
            code.push_str(
                "$boundary = '----' + [guid]::NewGuid()\n$body = [IO.MemoryStream]::new()\n",
            );
            for stretch in stretches(pieces) {
                let written = match stretch {
                    Stretch::Text(one) => bytes(&one),
                    Stretch::Boundary => "[Text.Encoding]::UTF8.GetBytes($boundary)".to_owned(),
                    Stretch::File(path) => of_a_file(&path),
                };
                code.push_str(&format!(
                    "$piece = {written}\n$body.Write($piece, 0, $piece.Length)\n"
                ));
            }
            Some("$body.ToArray()".to_owned())
        }
    };
    let mut rows: String = wanted
        .joined_headers()
        .iter()
        .map(|(name, value)| format!("        {} = {}\n", text(name), text(value)))
        .collect();
    if matches!(wanted.body, Sent::Parts(_)) {
        rows.push_str("        'Content-Type' = \"multipart/form-data; boundary=$boundary\"\n");
    }
    if let Some(credentials) = wanted.credentials() {
        rows.push_str(&format!(
            "        Authorization = 'Basic ' + [Convert]::ToBase64String({})\n",
            bytes(&credentials)
        ));
    }
    code.push_str(&format!(
        "$request = @{{\n    Uri = {}\n    CustomMethod = {}\n",
        text(&wanted.address),
        text(&wanted.method)
    ));
    if !rows.is_empty() {
        code.push_str(&format!("    Headers = @{{\n{rows}    }}\n"));
    }
    if let Some(body) = body {
        code.push_str(&format!("    Body = {body}\n"));
    }
    if !wanted.has_type() && !matches!(wanted.body, Sent::Parts(_)) {
        // It would say that a POST is a form.
        code.push_str("    ContentType = ''\n");
    }
    code.push_str("    MaximumRedirection = 0\n    SkipHeaderValidation = $true\n    SkipHttpErrorCheck = $true\n}\n$response = Invoke-WebRequest @request\n$response.StatusCode\n$response.Content\n");
    code
}

fn of_a_file(path: &str) -> String {
    format!("[IO.File]::ReadAllBytes({})", text(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_ends_its_quotes_nor_is_hidden_in_them() {
        assert_eq!(text("a $b `c \"d\" $(e)"), "'a $b `c \"d\" $(e)'");
        assert_eq!(text("'; e; '"), "'''; e; '''");
        assert_eq!(text("’; e; ‘"), "'’’; e; ‘‘'");
        assert_eq!(text(""), "''");
        assert_eq!(
            text("a\u{202e}b\0"),
            "('a' + [char]0x202e + 'b' + [char]0x0)"
        );
        assert_eq!(
            text("\r\u{e0041}"),
            "('' + [char]0xd + [char]::ConvertFromUtf32(0xe0041))"
        );
    }
}
