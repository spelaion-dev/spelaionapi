//! What a program has to send, before any language: nothing is left to be decided by one.

use crate::collections::{Body, Content, Part};
use crate::copied::{Resolved, encoded, whole_path};
use crate::send::{DraftProblem, sent_parts, written_form};

pub(super) struct Wanted {
    pub method: String,
    pub address: String,
    pub user: Option<(String, String)>,
    /// In order, with the `Content-Type` of the body. Not the one of a body in parts, which each
    /// language writes with what separates them.
    pub headers: Vec<(String, String)>,
    pub body: Sent,
}

pub(super) enum Sent {
    Nothing,
    Text(String),
    /// By its whole path.
    File(String),
    Parts(Vec<Piece>),
}

pub(super) struct Piece {
    /// The value of its `Content-Disposition`, as the app sends it: its names cannot end their
    /// quotes nor start a line.
    pub disposition: String,
    pub name: String,
    pub content_type: Option<String>,
    pub what: Value,
}

pub(super) enum Value {
    Text(String),
    File {
        path: String,
        /// What it is called where it is sent.
        name: String,
    },
}

impl Wanted {
    pub fn new(method: &str, resolved: &Resolved) -> Result<Self, DraftProblem> {
        let beside = resolved.beside.as_ref();
        let of_content = |content: &Content, own: &'static str| match content {
            Content::Text { text, .. } if text.is_empty() => (Sent::Nothing, None),
            Content::Text { text, .. } => (Sent::Text(text.replace("\r\n", "\n")), Some(own)),
            Content::File { file } => (Sent::File(whole_path(file, beside)), Some(own)),
        };
        let (body, own_type) = match &resolved.body {
            None => (Sent::Nothing, None),
            Some(Body::Json(content)) => of_content(content, "application/json"),
            Some(Body::Xml(content)) => of_content(content, "application/xml"),
            Some(Body::Text(content)) => of_content(content, "text/plain; charset=utf-8"),
            Some(Body::Form { fields }) => match written_form(fields, encoded) {
                Some(form) => (Sent::Text(form), Some("application/x-www-form-urlencoded")),
                None => (Sent::Nothing, None),
            },
            Some(Body::Multipart { parts }) => {
                let pieces: Vec<Piece> = sent_parts(parts)
                    .map(|part| piece(part, |file| whole_path(file, beside)))
                    .collect();
                if pieces.is_empty() {
                    (Sent::Nothing, None)
                } else {
                    (Sent::Parts(pieces), None)
                }
            }
            Some(Body::File { file }) => (Sent::File(whole_path(file, beside)), None),
            // `resolve` gives it as the JSON or the address that it is sent as.
            Some(Body::Graphql(_)) => (Sent::Nothing, None),
        };
        let mut headers: Vec<(String, String)> = resolved
            .headers
            .iter()
            .map(|row| {
                let value = row.value.as_deref().unwrap_or_default();
                (row.name.clone(), value.trim().to_owned())
            })
            .collect();
        if matches!(body, Sent::Parts(_)) {
            // Another one would need what separates the parts, which is not known here.
            let is_said = |(name, value): &(String, String)| {
                is(name, "content-type") && !value.eq_ignore_ascii_case("multipart/form-data")
            };
            if headers.iter().any(is_said) {
                return Err(DraftProblem::TypeOfParts);
            }
            headers.retain(|(name, _)| !is(name, "content-type"));
        } else if let Some(own) = own_type
            && !headers.iter().any(|(name, _)| is(name, "content-type"))
        {
            headers.insert(0, ("Content-Type".to_owned(), own.to_owned()));
        }
        Ok(Self {
            method: method.to_owned(),
            address: resolved.address.clone(),
            user: resolved.user.clone(),
            headers,
            body,
        })
    }

    /// The headers for a language that has one value for each name: what is said twice, together,
    /// as a server would read it.
    pub fn joined_headers(&self) -> Vec<(String, String)> {
        let mut joined: Vec<(String, String)> = Vec::new();
        for (name, value) in &self.headers {
            match joined.iter_mut().find(|(before, _)| is(before, name)) {
                Some((_, before)) => {
                    before.push_str(if is(name, "cookie") { "; " } else { ", " });
                    before.push_str(value);
                }
                None => joined.push((name.clone(), value.clone())),
            }
        }
        joined
    }

    /// `ana:password`, as it goes before it is encoded.
    pub fn credentials(&self) -> Option<String> {
        let (name, password) = self.user.as_ref()?;
        Some(format!("{name}:{password}"))
    }

    /// Whether it sends a file.
    pub fn has_files(&self) -> bool {
        match &self.body {
            Sent::Nothing | Sent::Text(_) => false,
            Sent::File(_) => true,
            Sent::Parts(pieces) => {
                let is_a_file = |piece: &Piece| matches!(piece.what, Value::File { .. });
                pieces.iter().any(is_a_file)
            }
        }
    }

    pub fn has_type(&self) -> bool {
        self.headers
            .iter()
            .any(|(name, _)| is(name, "content-type"))
    }
}

/// Whether two names are of the same header.
pub(super) fn is(name: &str, other: &str) -> bool {
    name.eq_ignore_ascii_case(other)
}

fn piece(part: &Part, whole: impl Fn(&str) -> String) -> Piece {
    // As a browser writes it, and `send::content`.
    let quoted = |name: &str| {
        name.replace('"', "%22")
            .replace('\r', "%0D")
            .replace('\n', "%0A")
    };
    let said = part.content_type.clone().filter(|says| !says.is_empty());
    let mut disposition = format!("form-data; name=\"{}\"", quoted(&part.name));
    let (content_type, what) = match &part.file {
        Some(file) => {
            let name = file.rsplit(['/', '\\']).next().unwrap_or(file).to_owned();
            disposition.push_str(&format!("; filename=\"{}\"", quoted(&name)));
            let path = whole(file);
            let said = said.unwrap_or_else(|| "application/octet-stream".to_owned());
            (Some(said), Value::File { path, name })
        }
        None => (said, Value::Text(part.value.clone().unwrap_or_default())),
    };
    Piece {
        disposition,
        name: part.name.clone(),
        content_type,
        what,
    }
}

/// A body in parts as it goes, for a language that has nothing to write one: texts and files, one
/// after another. `boundary` stands where what separates the parts goes.
pub(super) enum Stretch {
    Text(String),
    Boundary,
    File(String),
}

/// The same with what separates the parts written, for one that cannot make it when it runs.
pub(super) fn stretches_with(pieces: &[Piece], boundary: &str) -> Vec<Stretch> {
    let mut all: Vec<Stretch> = Vec::new();
    for stretch in stretches(pieces) {
        let text = match stretch {
            Stretch::Text(text) => text,
            Stretch::Boundary => boundary.to_owned(),
            file @ Stretch::File(_) => {
                all.push(file);
                continue;
            }
        };
        match all.last_mut() {
            Some(Stretch::Text(before)) => before.push_str(&text),
            Some(Stretch::Boundary | Stretch::File(_)) | None => all.push(Stretch::Text(text)),
        }
    }
    all
}

pub(super) fn stretches(pieces: &[Piece]) -> Vec<Stretch> {
    let mut all = Vec::new();
    let mut before = String::from("--");
    for piece in pieces {
        all.push(Stretch::Text(std::mem::take(&mut before)));
        all.push(Stretch::Boundary);
        let mut text = format!("\r\nContent-Disposition: {}", piece.disposition);
        if let Some(says) = &piece.content_type {
            text.push_str(&format!("\r\nContent-Type: {says}"));
        }
        text.push_str("\r\n\r\n");
        match &piece.what {
            Value::Text(value) => {
                text.push_str(value);
                before = text;
            }
            Value::File { path, .. } => {
                all.push(Stretch::Text(text));
                all.push(Stretch::File(path.clone()));
            }
        }
        before.push_str("\r\n--");
    }
    all.push(Stretch::Text(before));
    all.push(Stretch::Boundary);
    all.push(Stretch::Text("--\r\n".to_owned()));
    all
}
