//! JavaScript, with the `fetch` of Node.

use super::text::{Quotes, in_lines, quoted};
use super::wanted::{Piece, Sent, Stretch, Value, Wanted, is, stretches};

fn text(text: &str) -> String {
    quoted(text, Quotes::JavaScript)
}

/// The value of a header. Each of its letters is sent as one byte: more than ASCII goes as the
/// bytes that the app sends.
fn header(value: &str) -> String {
    if value.is_ascii() {
        text(value)
    } else {
        format!("Buffer.from({}).toString(\"latin1\")", text(value))
    }
}

fn rows(wanted: &Wanted) -> String {
    let mut rows: String = wanted
        .joined_headers()
        .iter()
        .map(|(name, value)| match name.as_str() {
            // As any other one it would say what the object is made from.
            "__proto__" => format!("    [{}]: {},\n", text(name), header(value)),
            name => format!("    {}: {},\n", text(name), header(value)),
        })
        .collect();
    if let Some(credentials) = wanted.credentials() {
        rows.push_str(&format!(
            "    \"Authorization\": \"Basic \" + Buffer.from({}).toString(\"base64\"),\n",
            text(&credentials)
        ));
    }
    rows
}

pub(super) fn write(wanted: &Wanted) -> String {
    // `fetch` refuses a body in these, and says another `Host` than the one it is given.
    let has_body = !matches!(wanted.body, Sent::Nothing);
    let refuses = ["GET", "HEAD"].contains(&wanted.method.to_uppercase().as_str());
    if (has_body && refuses) || wanted.headers.iter().any(|(name, _)| is(name, "host")) {
        return with_http(wanted);
    }
    let mut code = String::new();
    code.push_str(imports(&wanted.body));
    code.push_str(&form(&wanted.body));
    let mut options = format!("  method: {},\n", text(&wanted.method));
    let rows = rows(wanted);
    if !rows.is_empty() {
        options.push_str(&format!("  headers: {{\n{rows}  }},\n"));
    }
    if let Some(body) = body(&wanted.body) {
        options.push_str(&format!("  body: {body},\n"));
    }
    options.push_str("  redirect: \"manual\",\n");
    code.push_str(&format!(
        "const response = await fetch({}, {{\n{options}}});\n",
        text(&wanted.address)
    ));
    code.push_str("console.log(response.status);\nconsole.log(await response.text());\n");
    code
}

fn imports(body: &Sent) -> &'static str {
    let has_file = |piece: &Piece| matches!(piece.what, Value::File { .. });
    match body {
        Sent::File(_) => "import { openAsBlob } from \"node:fs\";\n\n",
        Sent::Parts(pieces) if pieces.iter().any(has_file) => {
            "import { openAsBlob } from \"node:fs\";\n\n"
        }
        Sent::Nothing | Sent::Text(_) | Sent::Parts(_) => "",
    }
}

fn form(body: &Sent) -> String {
    let Sent::Parts(pieces) = body else {
        return String::new();
    };
    // Its form ends each line of a text in another way, and gives a file's name to one that says
    // its type.
    let changes = |piece: &Piece| {
        let is_changed = |text: &str| text.contains(['\r', '\n']);
        match &piece.what {
            Value::Text(value) => {
                piece.content_type.is_some() || is_changed(value) || is_changed(&piece.name)
            }
            Value::File { .. } => is_changed(&piece.name),
        }
    };
    if !pieces.iter().any(changes) {
        let rows: String = pieces.iter().map(piece).collect();
        return format!("const form = new FormData();\n{rows}\n");
    }
    let rows: String = stretches(pieces)
        .into_iter()
        .map(|stretch| match stretch {
            Stretch::Text(one) => format!("  {},\n", in_lines(&one, Quotes::JavaScript, 1)),
            Stretch::Boundary => "  boundary,\n".to_owned(),
            Stretch::File(path) => format!("  await openAsBlob({}),\n", text(&path)),
        })
        .collect();
    format!(
        "const boundary = \"----\" + crypto.randomUUID();\nconst form = new Blob([\n{rows}], {{ type: \"multipart/form-data; boundary=\" + boundary }});\n\n"
    )
}

fn piece(piece: &Piece) -> String {
    let name = text(&piece.name);
    let says = piece.content_type.as_deref().unwrap_or_default();
    match &piece.what {
        Value::Text(value) => format!("form.append({name}, {});\n", text(value)),
        Value::File { path, name: file } => format!(
            "form.append({name}, await openAsBlob({}, {{ type: {} }}), {});\n",
            text(path),
            text(says),
            text(file)
        ),
    }
}

fn body(body: &Sent) -> Option<String> {
    match body {
        Sent::Nothing => None,
        Sent::Text(body) => Some(in_lines(body, Quotes::JavaScript, 1)),
        Sent::File(path) => Some(format!("await openAsBlob({})", text(path))),
        Sent::Parts(_) => Some("form".to_owned()),
    }
}

/// With `node:http`, which sends a body with any method.
fn with_http(wanted: &Wanted) -> String {
    let module = if wanted.address.to_ascii_lowercase().starts_with("http:") {
        "node:http"
    } else {
        "node:https"
    };
    let mut code = format!("import {{ request }} from \"{module}\";\n");
    let imports = imports(&wanted.body);
    code.push_str(if imports.is_empty() { "\n" } else { imports });
    code.push_str(&form(&wanted.body));
    // What `fetch` would send, and the type that says what separates the parts.
    let body = body(&wanted.body).unwrap_or_default();
    code.push_str(&format!(
        "const body = new Response({});\n",
        outdented(&body)
    ));
    let mut rows = rows(wanted);
    if matches!(wanted.body, Sent::Parts(_)) {
        rows.push_str("    \"Content-Type\": body.headers.get(\"content-type\"),\n");
    }
    code.push_str("const bytes = Buffer.from(await body.arrayBuffer());\n");
    rows.push_str("    \"Content-Length\": bytes.length,\n");
    code.push_str(&sent(wanted, &rows, "bytes"));
    code
}

fn sent(wanted: &Wanted, rows: &str, body: &str) -> String {
    format!(
        "const sent = request({}, {{\n  method: {},\n  headers: {{\n{rows}  }},\n}});\n\
         sent.on(\"response\", async (response) => {{\n  console.log(response.statusCode);\n  \
         console.log(Buffer.concat(await response.toArray()).toString());\n}});\n\
         sent.end({body});\n",
        text(&wanted.address),
        text(&wanted.method)
    )
}

/// What was written one level in, at none.
fn outdented(code: &str) -> String {
    code.replace("\n  ", "\n")
}
