//! Ruby, with `Net::HTTP`.

use super::text::{Quotes, in_lines, quoted, strict_address};
use super::wanted::{Piece, Sent, Stretch, Value, Wanted, stretches};

fn text(text: &str) -> String {
    quoted(text, Quotes::Ruby)
}

pub(super) fn write(wanted: &Wanted) -> String {
    let has_body = !matches!(wanted.body, Sent::Nothing);
    let mut code = format!(
        "require \"net/http\"\n\nuri = URI({})\nrequest = Net::HTTPGenericRequest.new({}, {has_body}, {}, uri)\n",
        text(&strict_address(&wanted.address)),
        text(&wanted.method),
        wanted.method != "HEAD"
    );
    for (at, (name, value)) in wanted.headers.iter().enumerate() {
        let is_again = wanted.headers[..at]
            .iter()
            .any(|(before, _)| super::wanted::is(before, name));
        // The first one takes the place of the one that it would send.
        let written = if is_again {
            format!("request.add_field({}, {})\n", text(name), text(value))
        } else {
            format!("request[{}] = {}\n", text(name), text(value))
        };
        code.push_str(&written);
    }
    if let Some((name, password)) = &wanted.user {
        code.push_str(&format!(
            "request.basic_auth({}, {})\n",
            text(name),
            text(password)
        ));
    }
    match &wanted.body {
        Sent::Nothing => {}
        Sent::Text(body) => code.push_str(&format!(
            "request.body = {}\n",
            in_lines(body, Quotes::Ruby, 0)
        )),
        Sent::File(path) => {
            code.push_str(&format!("request.body = {}\n", of_a_file(path)));
            if !wanted.has_type() {
                code.push_str(NO_TYPE);
            }
        }
        // Its own way to write them says no type of a text, and leaves a name's lines as they are.
        Sent::Parts(pieces) if pieces.iter().any(by_hand) => {
            code.push_str("boundary = \"----\" + SecureRandom.hex(16)\nrequest[\"Content-Type\"] = \"multipart/form-data; boundary=\" + boundary\nrequest.body = [\n");
            code = code.replacen('\n', "\nrequire \"securerandom\"\n", 1);
            for stretch in stretches(pieces) {
                let written = match stretch {
                    Stretch::Text(one) => format!("{}.b", in_lines(&one, Quotes::Ruby, 1)),
                    Stretch::Boundary => "boundary".to_owned(),
                    Stretch::File(path) => of_a_file(&path),
                };
                code.push_str(&format!("  {written},\n"));
            }
            code.push_str("].join\n");
        }
        Sent::Parts(pieces) => {
            let rows: String = pieces.iter().map(piece).collect();
            code.push_str(&format!(
                "request.set_form([\n{rows}], \"multipart/form-data\")\n"
            ));
        }
    }
    code.push_str("\nhttp = Net::HTTP.new(uri.hostname, uri.port)\nhttp.use_ssl = uri.scheme == \"https\"\nhttp.max_retries = 0\nresponse = http.request(request)\nputs response.code\nputs response.body\n");
    code
}

/// It would say that a file is a form.
const NO_TYPE: &str = "# The file goes with no Content-Type.
def request.supply_default_content_type
end
";

fn of_a_file(path: &str) -> String {
    format!("File.binread({})", text(path))
}

fn by_hand(piece: &Piece) -> bool {
    let is_plain = |name: &str| !name.contains(['\r', '\n', '"', '\\']);
    match &piece.what {
        Value::Text(_) => piece.content_type.is_some() || !is_plain(&piece.name),
        Value::File { name, .. } => !is_plain(&piece.name) || !is_plain(name),
    }
}

fn piece(piece: &Piece) -> String {
    let value = match &piece.what {
        Value::Text(value) => text(value),
        Value::File { path, .. } => format!("File.open({}, \"rb\")", text(path)),
    };
    let mut options = Vec::new();
    if let Value::File { name, .. } = &piece.what {
        options.push(format!("filename: {}", text(name)));
    }
    if let Some(says) = &piece.content_type {
        options.push(format!("content_type: {}", text(says)));
    }
    let options = if options.is_empty() {
        String::new()
    } else {
        format!(", {{ {} }}", options.join(", "))
    };
    format!("  [{}, {value}{options}],\n", text(&piece.name))
}
