//! Rust, with `reqwest`.

use super::text::{Quotes, in_lines, quoted};
use super::wanted::{Sent, Stretch, Wanted, stretches_with};
use crate::send::boundary;

fn text(text: &str) -> String {
    quoted(text, Quotes::Rust)
}

pub(super) fn write(wanted: &Wanted) -> String {
    let mut before = String::new();
    let mut calls = String::new();
    let mut call = |written: String| calls.push_str(&format!("        .{written}\n"));
    call(format!(
        "request(reqwest::Method::from_bytes(b{})?, {})",
        text(&wanted.method),
        text(&wanted.address)
    ));
    for (name, value) in &wanted.headers {
        // As a text it would refuse more than ASCII.
        let bytes = if value.is_ascii() { "" } else { ".as_bytes()" };
        call(format!("header({}, {}{bytes})", text(name), text(value)));
    }
    if let Some((name, password)) = &wanted.user {
        call(format!(
            "basic_auth({}, Some({}))",
            text(name),
            text(password)
        ));
    }
    match &wanted.body {
        Sent::Nothing => {}
        Sent::Text(body) => call(format!("body({})", in_lines(body, Quotes::Rust, 2))),
        Sent::File(path) => call(format!("body(std::fs::File::open({})?)", text(path))),
        Sent::Parts(pieces) => {
            let boundary = boundary();
            let rows: String = stretches_with(pieces, &boundary)
                .into_iter()
                .map(|stretch| match stretch {
                    Stretch::Text(one) => {
                        format!("{}.as_bytes()", in_lines(&one, Quotes::Rust, 2))
                    }
                    Stretch::Boundary => text(&boundary),
                    Stretch::File(path) => format!("&std::fs::read({})?", text(&path)),
                })
                .map(|row| format!("        {row},\n"))
                .collect();
            before = format!("    let body = [\n{rows}    ]\n    .concat();\n");
            call(format!(
                "header(\"Content-Type\", {})",
                text(&format!("multipart/form-data; boundary={boundary}"))
            ));
            call("body(body)".to_owned());
        }
    }
    format!(
        "// reqwest = {{ version = \"0.13\", features = [\"blocking\"] }}\n\nfn main() -> Result<(), Box<dyn std::error::Error>> {{\n{before}    let client = reqwest::blocking::Client::builder()\n        .redirect(reqwest::redirect::Policy::none())\n        .build()?;\n    let response = client\n{calls}        .send()?;\n    println!(\"{{}}\", response.status().as_u16());\n    println!(\"{{}}\", response.text()?);\n    Ok(())\n}}\n"
    )
}
