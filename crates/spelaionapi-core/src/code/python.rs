//! Python, with `requests`.

use super::text::{Quotes, in_lines, quoted};
use super::wanted::{Piece, Sent, Value, Wanted};

fn text(text: &str) -> String {
    quoted(text, Quotes::Python)
}

/// The value of a header, or who sends it: `requests` writes a text that has more than ASCII in
/// another encoding.
fn bytes(value: &str) -> String {
    if value.is_ascii() {
        text(value)
    } else {
        format!("{}.encode()", text(value))
    }
}

pub(super) fn write(wanted: &Wanted) -> String {
    let mut code = String::from("import requests\n\nresponse = requests.request(\n");
    let mut argument = |written: String| code.push_str(&format!("    {written},\n"));
    argument(text(&wanted.method));
    argument(text(&wanted.address));
    let headers = wanted.joined_headers();
    if !headers.is_empty() {
        let rows: String = headers
            .iter()
            .map(|(name, value)| format!("        {}: {},\n", text(name), bytes(value)))
            .collect();
        argument(format!("headers={{\n{rows}    }}"));
    }
    if let Some((name, password)) = &wanted.user {
        // Both or none: it does not join a text with bytes.
        let pair = if format!("{name}{password}").is_ascii() {
            format!("{}, {}", text(name), text(password))
        } else {
            format!("{}.encode(), {}.encode()", text(name), text(password))
        };
        argument(format!("auth=({pair})"));
    } else {
        // With none, it sends the ones that the person has for that server, even in the place of
        // an `Authorization` of the request.
        argument("auth=lambda request: request".to_owned());
    }
    match &wanted.body {
        Sent::Nothing => {}
        Sent::Text(body) => argument(format!(
            "data={}.encode()",
            in_lines(body, Quotes::Python, 1)
        )),
        Sent::File(path) => argument(format!("data=open({}, \"rb\")", text(path))),
        Sent::Parts(pieces) => {
            let rows: String = pieces.iter().map(piece).collect();
            argument(format!("files=[\n{rows}    ]"));
        }
    }
    argument("allow_redirects=False".to_owned());
    code.push_str(")\nprint(response.status_code)\nprint(response.text)\n");
    code
}

fn piece(piece: &Piece) -> String {
    let (name, value) = match &piece.what {
        Value::Text(value) => ("None".to_owned(), text(value)),
        Value::File { path, name } => (text(name), format!("open({}, \"rb\")", text(path))),
    };
    let says = piece.content_type.as_deref();
    let says = says.map_or_else(String::new, |says| format!(", {}", text(says)));
    format!(
        "        ({}, ({name}, {value}{says})),\n",
        text(&piece.name)
    )
}
