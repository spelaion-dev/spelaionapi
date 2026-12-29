//! Go, with `net/http`.

use super::text::{Quotes, in_lines, quoted};
use super::wanted::{Piece, Sent, Value, Wanted, is};

fn text(text: &str) -> String {
    quoted(text, Quotes::Go)
}

const FAILED: &str = "\tif err != nil {\n\t\tpanic(err)\n\t}\n";

pub(super) fn write(wanted: &Wanted) -> String {
    let mut imports = vec!["fmt", "io", "net/http"];
    let mut code = String::new();
    let body = match &wanted.body {
        Sent::Nothing => "nil",
        Sent::Text(body) => {
            imports.push("strings");
            let body = in_lines(body, Quotes::Go, 1);
            code.push_str(&format!("\tbody := strings.NewReader({body})\n"));
            "body"
        }
        Sent::File(path) => {
            imports.push("os");
            code.push_str(&format!("\tbody, err := os.Open({})\n{FAILED}", text(path)));
            code.push_str(&format!("\tinfo, err := body.Stat()\n{FAILED}"));
            "body"
        }
        Sent::Parts(pieces) => {
            imports.extend(["bytes", "mime/multipart", "net/textproto"]);
            if pieces.iter().any(is_a_file) {
                imports.push("os");
            }
            code.push_str("\tbody := &bytes.Buffer{}\n\tparts := multipart.NewWriter(body)\n");
            pieces.iter().for_each(|one| code.push_str(&piece(one)));
            code.push_str("\tif err := parts.Close(); err != nil {\n\t\tpanic(err)\n\t}\n");
            "body"
        }
    };
    code.push_str(&format!(
        "\trequest, err := http.NewRequest({}, {}, {body})\n{FAILED}",
        text(&wanted.method),
        text(&wanted.address)
    ));
    if matches!(wanted.body, Sent::File(_)) {
        code.push_str("\trequest.ContentLength = info.Size()\n");
    }
    for (name, value) in &wanted.headers {
        let written = if is(name, "host") {
            format!("\trequest.Host = {}\n", text(value))
        } else {
            format!("\trequest.Header.Add({}, {})\n", text(name), text(value))
        };
        code.push_str(&written);
    }
    if matches!(wanted.body, Sent::Parts(_)) {
        code.push_str("\trequest.Header.Add(\"Content-Type\", parts.FormDataContentType())\n");
    }
    if let Some((name, password)) = &wanted.user {
        code.push_str(&format!(
            "\trequest.SetBasicAuth({}, {})\n",
            text(name),
            text(password)
        ));
    }
    code.push_str("\n\tclient := &http.Client{\n\t\tCheckRedirect: func(*http.Request, []*http.Request) error {\n\t\t\treturn http.ErrUseLastResponse\n\t\t},\n\t}\n");
    code.push_str(&format!("\tresponse, err := client.Do(request)\n{FAILED}"));
    code.push_str("\tdefer response.Body.Close()\n");
    code.push_str(&format!(
        "\tanswer, err := io.ReadAll(response.Body)\n{FAILED}"
    ));
    code.push_str("\tfmt.Println(response.StatusCode)\n\tfmt.Println(string(answer))\n");
    imports.sort_unstable();
    let imports: String = imports.iter().map(|one| format!("\t\"{one}\"\n")).collect();
    format!("package main\n\nimport (\n{imports})\n\nfunc main() {{\n{code}}}\n")
}

fn is_a_file(piece: &Piece) -> bool {
    matches!(piece.what, Value::File { .. })
}

/// In a block of its own: what it names is not another part's.
fn piece(piece: &Piece) -> String {
    let mut headers = format!(
        "\t\t\t\"Content-Disposition\": {{{}}},\n",
        text(&piece.disposition)
    );
    if let Some(says) = &piece.content_type {
        headers.push_str(&format!("\t\t\t\"Content-Type\": {{{}}},\n", text(says)));
    }
    let failed = "\t\tif err != nil {\n\t\t\tpanic(err)\n\t\t}\n";
    let part = format!(
        "\t\tpart, err := parts.CreatePart(textproto.MIMEHeader{{\n{headers}\t\t}})\n{failed}"
    );
    let content = match &piece.what {
        Value::Text(value) => format!(
            "\t\tif _, err := io.WriteString(part, {}); err != nil {{\n\t\t\tpanic(err)\n\t\t}}\n",
            text(value)
        ),
        Value::File { path, .. } => format!(
            "\t\tfile, err := os.Open({})\n{failed}\t\tdefer file.Close()\n\t\tif _, err := io.Copy(part, file); err != nil {{\n\t\t\tpanic(err)\n\t\t}}\n",
            text(path)
        ),
    };
    format!("\t{{\n{part}{content}\t}}\n")
}
