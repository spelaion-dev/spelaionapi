//! C#, with `HttpClient`.

use super::text::{Quotes, in_lines, quoted};
use super::wanted::{Piece, Sent, Value, Wanted, is};

fn text(text: &str) -> String {
    quoted(text, Quotes::CSharp)
}

/// The headers that are the body's for it, and that a request refuses without a word.
const OF_THE_BODY: [&str; 11] = [
    "allow",
    "content-disposition",
    "content-encoding",
    "content-language",
    "content-length",
    "content-location",
    "content-md5",
    "content-range",
    "content-type",
    "expires",
    "last-modified",
];

pub(super) fn write(wanted: &Wanted) -> String {
    let (of_the_body, of_the_request): (Vec<_>, Vec<_>) = wanted
        .headers
        .iter()
        .partition(|(name, _)| OF_THE_BODY.iter().any(|own| is(name, own)));
    let mut handler = String::from("    AllowAutoRedirect = false,\n");
    if of_the_request.iter().any(|(_, value)| !value.is_ascii())
        || of_the_body.iter().any(|(_, value)| !value.is_ascii())
    {
        handler.push_str("    RequestHeaderEncodingSelector = (_, _) => Encoding.UTF8,\n");
    }
    let mut code = format!(
        "using System.Net.Http;\nusing System.Text;\n\nusing var client = new HttpClient(new SocketsHttpHandler\n{{\n{handler}}});\nusing var request = new HttpRequestMessage(new HttpMethod({}), {});\n",
        text(&wanted.method),
        text(&wanted.address)
    );
    for (name, value) in of_the_request {
        code.push_str(&format!(
            "request.Headers.TryAddWithoutValidation({}, {});\n",
            text(name),
            text(value)
        ));
    }
    if let Some(credentials) = wanted.credentials() {
        code.push_str(&format!(
            "request.Headers.TryAddWithoutValidation(\"Authorization\", \"Basic \" + Convert.ToBase64String(Encoding.UTF8.GetBytes({})));\n",
            text(&credentials)
        ));
    }
    match &wanted.body {
        Sent::Nothing if of_the_body.is_empty() => {}
        // Its headers need one.
        Sent::Nothing => code.push_str("request.Content = new ByteArrayContent([]);\n"),
        Sent::Text(body) => code.push_str(&format!(
            "request.Content = new ByteArrayContent(Encoding.UTF8.GetBytes({}));\n",
            in_lines(body, Quotes::CSharp, 0)
        )),
        Sent::File(path) => code.push_str(&format!(
            "request.Content = new StreamContent(File.OpenRead({}));\n",
            text(path)
        )),
        Sent::Parts(pieces) => {
            let encodes = pieces.iter().any(|piece| !piece.disposition.is_ascii());
            code.push_str("var parts = new MultipartContent(\"form-data\")");
            code.push_str(if encodes {
                "\n{\n    HeaderEncodingSelector = (_, _) => Encoding.UTF8,\n};\n"
            } else {
                ";\n"
            });
            for (at, one) in pieces.iter().enumerate() {
                code.push_str(&piece(one, at + 1));
            }
            code.push_str("request.Content = parts;\n");
        }
    }
    for (name, value) in of_the_body {
        code.push_str(&format!(
            "request.Content.Headers.TryAddWithoutValidation({}, {});\n",
            text(name),
            text(value)
        ));
    }
    code.push_str("using var response = await client.SendAsync(request);\nConsole.WriteLine((int)response.StatusCode);\nConsole.WriteLine(await response.Content.ReadAsStringAsync());\n");
    code
}

fn piece(piece: &Piece, number: usize) -> String {
    let content = match &piece.what {
        Value::Text(value) => format!(
            "new ByteArrayContent(Encoding.UTF8.GetBytes({}))",
            text(value)
        ),
        Value::File { path, .. } => format!("new StreamContent(File.OpenRead({}))", text(path)),
    };
    let part = format!("part{number}");
    let mut code = format!("var {part} = {content};\n");
    let headers = [
        ("Content-Disposition", Some(&piece.disposition)),
        ("Content-Type", piece.content_type.as_ref()),
    ];
    for (name, value) in headers {
        if let Some(value) = value {
            code.push_str(&format!(
                "{part}.Headers.TryAddWithoutValidation(\"{name}\", {});\n",
                text(value)
            ));
        }
    }
    code.push_str(&format!("parts.Add({part});\n"));
    code
}
