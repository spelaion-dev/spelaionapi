//! C, with libcurl.

use super::text::{Quotes, in_lines, quoted};
use super::wanted::{Piece, Sent, Value, Wanted};

fn text(text: &str) -> String {
    quoted(text, Quotes::C)
}

pub(super) fn write(wanted: &Wanted) -> String {
    let mut before = String::new();
    let mut after = String::new();
    let mut options = String::new();
    let mut option = |name: &str, value: &str| {
        options.push_str(&format!(
            "    curl_easy_setopt(curl, CURLOPT_{name}, {value});\n"
        ));
    };
    option("URL", &text(&wanted.address));
    match (&wanted.body, wanted.method.as_str()) {
        // With the other option it waits for a body that does not come.
        (Sent::Nothing, "HEAD") => option("NOBODY", "1L"),
        (_, method) => option("CUSTOMREQUEST", &text(method)),
    }
    if let Some(credentials) = wanted.credentials() {
        option("USERPWD", &text(&credentials));
    }
    match &wanted.body {
        Sent::Nothing => {}
        Sent::Text(body) => {
            before.push_str(&format!(
                "    static const char body[] = {};\n",
                in_lines(body, Quotes::C, 1)
            ));
            option("POSTFIELDSIZE_LARGE", "(curl_off_t)(sizeof body - 1)");
            option("POSTFIELDS", "body");
        }
        Sent::File(path) => {
            before.push_str(&format!(
                "    FILE *body = fopen({}, \"rb\");\n    if (!body) {{\n        perror(\"fopen\");\n        return 1;\n    }}\n    fseek(body, 0, SEEK_END);\n    curl_off_t size = ftell(body);\n    rewind(body);\n",
                text(path)
            ));
            option("UPLOAD", "1L");
            option("READDATA", "body");
            option("INFILESIZE_LARGE", "size");
            after.push_str("    fclose(body);\n");
        }
        Sent::Parts(pieces) => {
            before.push_str(
                "    curl_mime *form = curl_mime_init(curl);\n    curl_mimepart *part;\n",
            );
            pieces.iter().for_each(|one| before.push_str(&piece(one)));
            option("MIMEPOST", "form");
            after.push_str("    curl_mime_free(form);\n");
        }
    }
    let mut headers: String = wanted
        .headers
        .iter()
        // With nothing after the colon, it would not send it.
        .map(|(name, value)| match value.as_str() {
            "" => format!("{name};"),
            value => format!("{name}: {value}"),
        })
        .map(|header| {
            format!(
                "    headers = curl_slist_append(headers, {});\n",
                text(&header)
            )
        })
        .collect();
    if !headers.is_empty() {
        headers.insert_str(0, "    struct curl_slist *headers = NULL;\n");
        option("HTTPHEADER", "headers");
        after.push_str("    curl_slist_free_all(headers);\n");
    }
    format!(
        "#include <stdio.h>\n#include <curl/curl.h>\n\nint main(void) {{\n    CURL *curl = curl_easy_init();\n    if (!curl) {{\n        return 1;\n    }}\n{before}{headers}{options}    CURLcode result = curl_easy_perform(curl);\n    if (result != CURLE_OK) {{\n        fprintf(stderr, \"%s\\n\", curl_easy_strerror(result));\n    }}\n    long status = 0;\n    curl_easy_getinfo(curl, CURLINFO_RESPONSE_CODE, &status);\n    printf(\"\\n%ld\\n\", status);\n    curl_easy_cleanup(curl);\n{after}    return result == CURLE_OK ? 0 : 1;\n}}\n"
    )
}

fn piece(piece: &Piece) -> String {
    let mut code = format!(
        "    part = curl_mime_addpart(form);\n    curl_mime_name(part, {});\n",
        text(&piece.name)
    );
    match &piece.what {
        // Its size is said: it may have a zero inside.
        Value::Text(value) => code.push_str(&format!(
            "    curl_mime_data(part, {}, {});\n",
            in_lines(value, Quotes::C, 2),
            value.len()
        )),
        Value::File { path, name } => code.push_str(&format!(
            "    curl_mime_filedata(part, {});\n    curl_mime_filename(part, {});\n",
            text(path),
            text(name)
        )),
    }
    if let Some(says) = &piece.content_type {
        code.push_str(&format!("    curl_mime_type(part, {});\n", text(says)));
    }
    code
}
