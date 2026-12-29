//! R, with `httr2`.

use super::text::{Quotes, in_lines, quoted};
use super::wanted::{Sent, Stretch, Wanted, is, stretches};

fn text(text: &str) -> String {
    quoted(text, Quotes::R)
}

pub(super) fn write(wanted: &Wanted) -> String {
    let mut code = String::from("library(httr2)\n\n");
    let mut steps = vec![
        format!("request({})", text(&wanted.address)),
        format!("req_method({})", text(&wanted.method)),
    ];
    // The one of the body goes with it.
    let (types, headers): (Vec<_>, Vec<_>) = (wanted.joined_headers().into_iter())
        .partition(|(name, _)| is(name, "content-type") && !matches!(wanted.body, Sent::Nothing));
    if !headers.is_empty() {
        let rows: Vec<String> = headers
            .iter()
            .map(|(name, value)| format!("    {} = {}", text(name), text(value)))
            .collect();
        steps.push(format!("req_headers(\n{}\n  )", rows.join(",\n")));
    }
    if let Some((name, password)) = &wanted.user {
        steps.push(format!(
            "req_auth_basic({}, {})",
            text(name),
            text(password)
        ));
    }
    let says = types.first().map(|(_, value)| text(value));
    let body = match &wanted.body {
        Sent::Nothing => None,
        Sent::Text(body) => Some((bytes(body, 1), says)),
        Sent::File(path) => Some((of_a_file(path), says)),
        Sent::Parts(pieces) => {
            code.push_str(
                "boundary <- paste0(\"----\", paste(sample(c(0:9, letters[1:6]), 32, replace = TRUE), collapse = \"\"))\n",
            );
            let written: Vec<String> = stretches(pieces)
                .into_iter()
                .map(|stretch| match stretch {
                    Stretch::Text(one) => format!("  {}", bytes(&one, 1)),
                    Stretch::Boundary => "  charToRaw(boundary)".to_owned(),
                    Stretch::File(path) => format!("  {}", of_a_file(&path)),
                })
                .collect();
            code.push_str(&format!("body <- c(\n{}\n)\n\n", written.join(",\n")));
            let says = "paste0(\"multipart/form-data; boundary=\", boundary)".to_owned();
            Some(("body".to_owned(), Some(says)))
        }
    };
    if let Some((body, says)) = body {
        let says = says.map_or_else(String::new, |says| format!(", type = {says}"));
        steps.push(format!("req_body_raw({body}{says})"));
    }
    steps.push("req_options(followlocation = FALSE)".to_owned());
    // An answer that is an error is shown as any other.
    steps.push("req_error(is_error = \\(response) FALSE)".to_owned());
    steps.push("req_perform()".to_owned());
    code.push_str(&format!("response <- {}\n", steps.join(" |>\n  ")));
    code.push_str("cat(resp_status(response), \"\\n\")\nif (resp_has_body(response)) cat(resp_body_string(response), \"\\n\")\n");
    code
}

fn bytes(body: &str, depth: usize) -> String {
    format!("charToRaw(enc2utf8({}))", in_lines(body, Quotes::R, depth))
}

fn of_a_file(path: &str) -> String {
    let path = text(path);
    format!("readBin({path}, \"raw\", file.size({path}))")
}
