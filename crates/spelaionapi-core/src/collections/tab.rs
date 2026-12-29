//! A request as it is edited in a tab: what the person can change there. The rest of its file (its
//! name, its other options) stays as it is.

use std::collections::BTreeMap;

use super::model::{Auth, Body, Content, NamedCapture, Part, Request, Row};
use super::saving::SaveError;

/// What a tab has of a request. It may hold a secret that the person typed: it has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Edited {
    pub method: String,
    /// Without its query.
    pub url: String,
    pub query: Vec<Row>,
    /// The value of each `{name}` in `url`.
    pub path: BTreeMap<String, String>,
    pub headers: Vec<Row>,
    /// `None`: its folder's.
    pub auth: Option<Auth>,
    /// One with nothing in it is none.
    pub body: Option<Body>,
    /// Whether an answer that points somewhere else is followed. `None`: what its folder says.
    pub follow_redirects: Option<bool>,
    /// What is taken of its answer.
    pub capture: Vec<NamedCapture>,
}

impl Edited {
    /// What a tab shows of `request`.
    pub fn of(request: &Request) -> Self {
        Self {
            method: request.method.clone(),
            url: request.url.clone(),
            query: request.query.clone(),
            path: request.path.clone(),
            headers: request.headers.clone(),
            auth: request.auth.clone(),
            body: request.body.clone(),
            follow_redirects: request.options.follow_redirects,
            capture: NamedCapture::all_of(request),
        }
    }

    /// The request it makes of `was`, which is what its file says; `None` for a new one. No file
    /// can say two captures of the same variable.
    pub fn over(self, was: Option<&Request>) -> Result<Request, SaveError> {
        let Self {
            method,
            url,
            query,
            path,
            mut headers,
            auth,
            mut body,
            follow_redirects,
            capture,
        } = self;
        let mut request = was.cloned().unwrap_or_else(|| Request::new("", ""));
        // A header that is turned off needs no value, and a tab does not tell none from an empty
        // one.
        for row in &mut headers {
            keep_none(row, &request.headers);
        }
        if let (Some(Body::Form { fields }), Some(Body::Form { fields: was })) =
            (&mut body, &request.body)
        {
            for row in fields {
                keep_none(row, was);
            }
        }
        if let (Some(Body::Multipart { parts }), Some(Body::Multipart { parts: was })) =
            (&mut body, &request.body)
        {
            for part in parts {
                let has_none =
                    |one: &Part| one.name == part.name && one.value.is_none() && one.file.is_none();
                if !part.enabled && part.value.as_deref() == Some("") && was.iter().any(has_none) {
                    part.value = None;
                }
            }
        }
        request.capture = BTreeMap::new();
        for NamedCapture { name, says } in capture {
            if request.capture.contains_key(&name) {
                return Err(SaveError::CapturedTwice { name });
            }
            request.capture.insert(name, says);
        }
        request.options.follow_redirects = follow_redirects;
        request.body = body.filter(|body| !is_blank(body) || request.body.as_ref() == Some(body));
        Ok(Request {
            method,
            url,
            query,
            path,
            headers,
            auth,
            ..request
        })
    }
}

/// With no value again, when `was` has a row of that name with none.
fn keep_none(row: &mut Row, was: &[Row]) {
    let has_none = |one: &Row| one.name == row.name && one.value.is_none();
    if !row.enabled && row.value.as_deref() == Some("") && was.iter().any(has_none) {
        row.value = None;
    }
}

fn is_blank(body: &Body) -> bool {
    match body {
        Body::Json(content) | Body::Xml(content) | Body::Text(content) => match content {
            Content::Text { text, .. } => text.is_empty(),
            Content::File { file } => file.is_empty(),
        },
        Body::Form { fields } => fields.is_empty(),
        Body::Multipart { parts } => parts.is_empty(),
        Body::File { file } => file.is_empty(),
    }
}
