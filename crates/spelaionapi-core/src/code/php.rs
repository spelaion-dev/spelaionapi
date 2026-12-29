//! PHP, with its cURL extension.

use super::text::{Quotes, in_lines, quoted};
use super::wanted::{Sent, Stretch, Wanted, stretches};

fn text(text: &str) -> String {
    quoted(text, Quotes::Php)
}

pub(super) fn write(wanted: &Wanted) -> String {
    let mut code = String::from("<?php\n\n");
    let body = match &wanted.body {
        Sent::Nothing => None,
        Sent::Text(body) => Some(in_lines(body, Quotes::Php, 1)),
        Sent::File(path) => Some(format!("file_get_contents({})", text(path))),
        Sent::Parts(pieces) => {
            code.push_str("$boundary = \"----\" . bin2hex(random_bytes(16));\n");
            let written: String = stretches(pieces)
                .into_iter()
                .map(|stretch| match stretch {
                    Stretch::Text(one) => format!("    {},\n", in_lines(&one, Quotes::Php, 1)),
                    Stretch::Boundary => "    $boundary,\n".to_owned(),
                    Stretch::File(path) => format!("    file_get_contents({}),\n", text(&path)),
                })
                .collect();
            code.push_str(&format!("$body = implode(\"\", [\n{written}]);\n\n"));
            Some("$body".to_owned())
        }
    };
    let mut headers: String = wanted
        .headers
        .iter()
        // With nothing after the colon, cURL would not send it.
        .map(|(name, value)| match value.as_str() {
            "" => format!("        {},\n", text(&format!("{name};"))),
            value => format!("        {},\n", text(&format!("{name}: {value}"))),
        })
        .collect();
    if matches!(wanted.body, Sent::Parts(_)) {
        headers.push_str("        \"Content-Type: multipart/form-data; boundary=$boundary\",\n");
    } else if body.is_some() && !wanted.has_type() {
        // It would say that it is a form.
        headers.push_str("        \"Content-Type:\",\n");
    }
    code.push_str(&format!(
        "$curl = curl_init({});\ncurl_setopt_array($curl, [\n",
        text(&wanted.address)
    ));
    let mut option = |name: &str, value: &str| {
        code.push_str(&format!("    CURLOPT_{name} => {value},\n"));
    };
    match wanted.method.as_str() {
        "GET" if body.is_none() => {}
        // With the other option it waits for a body that does not come.
        "HEAD" if body.is_none() => option("NOBODY", "true"),
        method => option("CUSTOMREQUEST", &text(method)),
    }
    if !headers.is_empty() {
        option("HTTPHEADER", &format!("[\n{headers}    ]"));
    }
    if let Some(credentials) = wanted.credentials() {
        option("USERPWD", &text(&credentials));
    }
    if let Some(body) = body {
        option("POSTFIELDS", &body);
    }
    option("RETURNTRANSFER", "true");
    code.push_str("]);\n$response = curl_exec($curl);\nif ($response === false) {\n    throw new Exception(curl_error($curl));\n}\necho curl_getinfo($curl, CURLINFO_RESPONSE_CODE), \"\\n\", $response, \"\\n\";\n");
    code
}
