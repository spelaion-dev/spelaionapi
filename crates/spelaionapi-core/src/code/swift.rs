//! Swift, with `URLSession`.

use super::text::{Quotes, in_lines, quoted, strict_address};
use super::wanted::{Sent, Stretch, Wanted, stretches};

fn text(text: &str) -> String {
    quoted(text, Quotes::Swift)
}

const BEFORE: &str = "import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

final class NoRedirects: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _ session: URLSession, task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }
}

";

const AFTER: &str = "
let session = URLSession(configuration: .ephemeral, delegate: NoRedirects(), delegateQueue: nil)
let (data, response) = try await session.data(for: request)
print((response as! HTTPURLResponse).statusCode)
print(String(decoding: data, as: UTF8.self))
";

pub(super) fn write(wanted: &Wanted) -> String {
    let mut code = format!(
        "{BEFORE}var request = URLRequest(url: URL(string: {})!)\nrequest.httpMethod = {}\n",
        text(&strict_address(&wanted.address)),
        text(&wanted.method)
    );
    for (name, value) in wanted.joined_headers() {
        code.push_str(&format!(
            "request.setValue({}, forHTTPHeaderField: {})\n",
            text(&value),
            text(&name)
        ));
    }
    if let Some(credentials) = wanted.credentials() {
        code.push_str(&format!(
            "request.setValue(\"Basic \" + Data({}.utf8).base64EncodedString(), forHTTPHeaderField: \"Authorization\")\n",
            text(&credentials)
        ));
    }
    match &wanted.body {
        Sent::Nothing => {}
        Sent::Text(body) => code.push_str(&format!(
            "request.httpBody = Data({}.utf8)\n",
            in_lines(body, Quotes::Swift, 0)
        )),
        Sent::File(path) => code.push_str(&format!("request.httpBody = {}\n", of_a_file(path))),
        Sent::Parts(pieces) => {
            code.push_str(
                "let boundary = \"----\" + UUID().uuidString\nrequest.setValue(\"multipart/form-data; boundary=\" + boundary, forHTTPHeaderField: \"Content-Type\")\nvar body = Data()\n",
            );
            for stretch in stretches(pieces) {
                let written = match stretch {
                    Stretch::Text(one) => {
                        format!("Data({}.utf8)", in_lines(&one, Quotes::Swift, 0))
                    }
                    Stretch::Boundary => "Data(boundary.utf8)".to_owned(),
                    Stretch::File(path) => of_a_file(&path),
                };
                code.push_str(&format!("body.append({written})\n"));
            }
            code.push_str("request.httpBody = body\n");
        }
    }
    code + AFTER
}

fn of_a_file(path: &str) -> String {
    format!("try Data(contentsOf: URL(fileURLWithPath: {}))", text(path))
}
