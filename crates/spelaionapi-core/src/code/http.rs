//! The request itself, as HTTP/1.1 writes it.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::wanted::{Sent, Stretch, Wanted, is, stretches_with};
use crate::collections::variables_in;
use crate::send::boundary;

/// A file, in its place.
fn file(path: &str) -> String {
    format!("<{path}>")
}

pub(super) fn write(wanted: &Wanted) -> String {
    let address = &wanted.address;
    let server = address.find("://").map_or(0, |at| at + 3);
    let end = address[server..].find(['/', '?']);
    let (host, target) = address[server..].split_at(end.unwrap_or(address.len() - server));
    let slash = if target.starts_with('/') { "" } else { "/" };
    let mut head = vec![format!("{} {slash}{target} HTTP/1.1", wanted.method)];
    if !wanted.headers.iter().any(|(name, _)| is(name, "host")) {
        head.push(format!("Host: {host}"));
    }
    let of_a_row = |(name, value): &(String, String)| format!("{name}: {value}");
    head.extend(wanted.headers.iter().map(of_a_row));
    if let Some(credentials) = wanted.credentials() {
        // What is left to a variable is encoded once it is known.
        let written = if variables_in(&credentials).0 == 0 {
            STANDARD.encode(credentials)
        } else {
            format!("base64({credentials})")
        };
        head.push(format!("Authorization: Basic {written}"));
    }
    let body = match &wanted.body {
        Sent::Nothing => String::new(),
        Sent::Text(body) => body.clone(),
        Sent::File(path) => file(path),
        Sent::Parts(pieces) => {
            let boundary = boundary();
            head.push(format!(
                "Content-Type: multipart/form-data; boundary={boundary}"
            ));
            stretches_with(pieces, &boundary)
                .into_iter()
                .map(|stretch| match stretch {
                    Stretch::Text(text) => text,
                    Stretch::Boundary => boundary.clone(),
                    Stretch::File(path) => file(&path),
                })
                .collect()
        }
    };
    // How long it is, when it is known here.
    let is_known = !wanted.has_files() && variables_in(&body).0 == 0;
    let says_nothing = ["POST", "PUT", "PATCH"].contains(&wanted.method.as_str());
    if is_known && (!body.is_empty() || says_nothing) {
        head.push(format!("Content-Length: {}", body.len()));
    }
    format!("{}\r\n\r\n{body}", head.join("\r\n"))
}
