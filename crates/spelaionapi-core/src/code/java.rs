//! Java and Kotlin, with `java.net.http`: from Java 16, which joins the pieces of a body.

use super::text::{Quotes, in_lines, quoted, strict_address};
use super::wanted::{Piece, Sent, Stretch, Wanted, is, stretches};

/// The two send with the same library, and say it in their own words.
struct Words {
    quotes: Quotes,
    /// What a statement ends with.
    end: &'static str,
    value: &'static str,
    /// How many levels in the program is.
    depth: usize,
    /// The bytes of the text before it.
    bytes: &'static str,
    /// Around the program, after its imports.
    around: (&'static str, &'static str),
    print: &'static str,
}

const JAVA: Words = Words {
    quotes: Quotes::Java,
    end: ";",
    value: "var",
    depth: 2,
    bytes: "getBytes(StandardCharsets.UTF_8)",
    around: (
        "public class Main {\n    public static void main(String[] args) throws Exception {\n",
        "    }\n}\n",
    ),
    print: "System.out.println",
};

const KOTLIN: Words = Words {
    quotes: Quotes::Kotlin,
    end: "",
    value: "val",
    depth: 1,
    bytes: "toByteArray()",
    around: ("fun main() {\n", "}\n"),
    print: "println",
};

/// The headers that it sends only when it is told that they are allowed.
const RESTRICTED: [&str; 4] = ["connection", "expect", "host", "upgrade"];

pub(super) fn write(wanted: &Wanted) -> String {
    JAVA.write(wanted)
}

pub(super) fn write_kotlin(wanted: &Wanted) -> String {
    KOTLIN.write(wanted)
}

impl Words {
    fn text(&self, text: &str) -> String {
        quoted(text, self.quotes)
    }

    fn write(&self, wanted: &Wanted) -> String {
        let text = |one: &str| self.text(one);
        let Self {
            end,
            value,
            depth,
            bytes,
            print,
            ..
        } = self;
        let line = "    ".repeat(*depth);
        let mut imports = vec![
            "java.net.URI",
            "java.net.http.HttpClient",
            "java.net.http.HttpRequest",
            "java.net.http.HttpResponse",
        ];
        let mut code = String::new();
        let restricted: Vec<&str> = RESTRICTED
            .into_iter()
            .filter(|one| wanted.headers.iter().any(|(name, _)| is(name, one)))
            .collect();
        if !restricted.is_empty() {
            code.push_str(&format!(
                "{line}System.setProperty(\"jdk.httpclient.allowRestrictedHeaders\", \"{}\"){end}\n",
                restricted.join(",")
            ));
        }
        if wanted.has_files() {
            imports.push("java.nio.file.Path");
        }
        let body = match &wanted.body {
            Sent::Nothing => "HttpRequest.BodyPublishers.noBody()".to_owned(),
            Sent::Text(body) => of_text(&in_lines(body, self.quotes, depth + 1)),
            Sent::File(path) => self.of_a_file(path),
            Sent::Parts(pieces) => {
                imports.push("java.util.UUID");
                code.push_str(&format!(
                    "{line}{value} boundary = \"----\" + UUID.randomUUID(){end}\n"
                ));
                let inside = format!("\n{line}        ");
                let publishers = self.publishers(pieces).join(&format!(",{inside}"));
                format!("HttpRequest.BodyPublishers.concat({inside}{publishers})")
            }
        };
        code.push_str(&format!(
            "{line}{value} request = HttpRequest.newBuilder(URI.create({}))\n{line}    .method({}, {body})\n",
            text(&strict_address(&wanted.address)),
            text(&wanted.method)
        ));
        let mut header = |name: &str, value: &str| {
            code.push_str(&format!("{line}    .header({}, {value})\n", text(name)));
        };
        for (name, value) in &wanted.headers {
            header(name, &text(value));
        }
        if matches!(wanted.body, Sent::Parts(_)) {
            header(
                "Content-Type",
                "\"multipart/form-data; boundary=\" + boundary",
            );
        }
        if let Some(credentials) = wanted.credentials() {
            imports.push("java.util.Base64");
            if self.bytes.contains("StandardCharsets") {
                imports.push("java.nio.charset.StandardCharsets");
            }
            let encoded = format!(
                "\"Basic \" + Base64.getEncoder().encodeToString({}.{bytes})",
                text(&credentials)
            );
            header("Authorization", &encoded);
        }
        code.push_str(&format!(
            "{line}    .build(){end}\n{line}{value} response = HttpClient.newHttpClient()\n{line}    .send(request, HttpResponse.BodyHandlers.ofString()){end}\n{line}{print}(response.statusCode()){end}\n{line}{print}(response.body()){end}\n"
        ));
        imports.sort_unstable();
        let imports: String = imports
            .iter()
            .map(|one| format!("import {one}{end}\n"))
            .collect();
        let (before, after) = self.around;
        format!("{imports}\n{before}{code}{after}")
    }

    /// What is sent of a body in parts, one after another.
    fn publishers(&self, pieces: &[Piece]) -> Vec<String> {
        let mut publishers = Vec::new();
        let mut under_way: Vec<String> = Vec::new();
        for stretch in stretches(pieces) {
            match stretch {
                Stretch::Text(one) => {
                    under_way.push(in_lines(&one, self.quotes, self.depth + 2));
                }
                Stretch::Boundary => under_way.push("boundary".to_owned()),
                Stretch::File(path) => {
                    publishers.push(of_text(&under_way.join(" + ")));
                    under_way.clear();
                    publishers.push(self.of_a_file(&path));
                }
            }
        }
        publishers.push(of_text(&under_way.join(" + ")));
        publishers
    }

    fn of_a_file(&self, path: &str) -> String {
        let path = self.text(path);
        format!("HttpRequest.BodyPublishers.ofFile(Path.of({path}))")
    }
}

/// `text` is written already.
fn of_text(text: &str) -> String {
    format!("HttpRequest.BodyPublishers.ofString({text})")
}
