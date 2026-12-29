//! Dart, with the `HttpClient` that it comes with.

use super::text::{Quotes, in_lines, quoted};
use super::wanted::{Sent, Stretch, Wanted, is, stretches};

fn text(text: &str) -> String {
    quoted(text, Quotes::Dart)
}

pub(super) fn write(wanted: &Wanted) -> String {
    let mut lines = vec![
        "final client = HttpClient();".to_owned(),
        format!(
            "final request = await client.openUrl({}, Uri.parse({}));",
            text(&wanted.method),
            text(&wanted.address)
        ),
        "request.followRedirects = false;".to_owned(),
    ];
    for (at, (name, value)) in wanted.headers.iter().enumerate() {
        // The first one takes the place of the one that it would send.
        let is_again = wanted.headers[..at].iter().any(|(own, _)| is(own, name));
        let how = if is_again { "add" } else { "set" };
        lines.push(format!(
            "request.headers.{how}({}, {});",
            text(name),
            text(value)
        ));
    }
    if let Some(credentials) = wanted.credentials() {
        lines.push(format!(
            "request.headers.set(\"Authorization\", \"Basic \" + base64.encode(utf8.encode({})));",
            text(&credentials)
        ));
    }
    let body = match &wanted.body {
        Sent::Nothing => None,
        Sent::Text(body) => Some(encoded(body)),
        Sent::File(path) => Some(of_a_file(path)),
        Sent::Parts(pieces) => {
            lines.push(
                "final boundary = \"----\" + List.generate(32, (_) => Random.secure().nextInt(16).toRadixString(16)).join();"
                    .to_owned(),
            );
            lines.push(
                "request.headers.set(\"Content-Type\", \"multipart/form-data; boundary=\" + boundary);"
                    .to_owned(),
            );
            lines.push("final parts = BytesBuilder();".to_owned());
            for stretch in stretches(pieces) {
                let written = match stretch {
                    Stretch::Text(one) => encoded(&one),
                    Stretch::Boundary => "utf8.encode(boundary)".to_owned(),
                    Stretch::File(path) => of_a_file(&path),
                };
                lines.push(format!("parts.add({written});"));
            }
            Some("parts.takeBytes()".to_owned())
        }
    };
    if let Some(body) = body {
        lines.push(format!("final body = {body};"));
        lines.push("request.contentLength = body.length;".to_owned());
        lines.push("request.add(body);".to_owned());
    } else if ["POST", "PUT", "PATCH"].contains(&wanted.method.as_str()) {
        lines.push("request.contentLength = 0;".to_owned());
    }
    let lines: String = lines.iter().map(|line| format!("  {line}\n")).collect();
    let math = match wanted.body {
        Sent::Parts(_) => "import 'dart:math';\nimport 'dart:typed_data';\n",
        Sent::Nothing | Sent::Text(_) | Sent::File(_) => "",
    };
    format!(
        "import 'dart:convert';\nimport 'dart:io';\n{math}\nFuture<void> main() async {{\n{lines}  final response = await request.close();\n  print(response.statusCode);\n  print(await utf8.decodeStream(response));\n  client.close();\n}}\n"
    )
}

fn encoded(body: &str) -> String {
    format!("utf8.encode({})", in_lines(body, Quotes::Dart, 1))
}

fn of_a_file(path: &str) -> String {
    format!("File({}).readAsBytesSync()", text(path))
}
