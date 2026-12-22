//! A request as it is edited in a tab: what the person can change there. The rest of its file (its
//! name, its authentication, its options) stays as it is.

use std::collections::BTreeMap;

use super::model::{Body, Content, Request, Row};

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
    pub body: EditedBody,
}

#[derive(Clone, PartialEq, Eq)]
pub enum EditedBody {
    /// A text that is empty is none.
    Is(Option<Body>),
    /// The tab only says that it has one, of a type that cannot be edited there.
    AsItWas,
}

impl Edited {
    /// The request it makes of `was`, which is what its file says; `None` for a new one.
    pub fn over(self, was: Option<&Request>) -> Request {
        let Self {
            method,
            url,
            query,
            path,
            mut headers,
            body,
        } = self;
        let mut request = was.cloned().unwrap_or_else(|| Request::new("", ""));
        // A header that is turned off needs no value, and a tab does not tell none from an empty
        // one.
        for row in &mut headers {
            let has_none = |one: &Row| one.name == row.name && one.value.is_none();
            if !row.enabled
                && row.value.as_deref() == Some("")
                && request.headers.iter().any(has_none)
            {
                row.value = None;
            }
        }
        request.body = match body {
            EditedBody::AsItWas => request.body,
            EditedBody::Is(Some(body))
                if is_blank(&body) && request.body.as_ref() != Some(&body) =>
            {
                None
            }
            EditedBody::Is(body) => body,
        };
        Request {
            method,
            url,
            query,
            path,
            headers,
            ..request
        }
    }
}

fn is_blank(body: &Body) -> bool {
    match body {
        Body::Json(content) | Body::Xml(content) | Body::Text(content) => match content {
            Content::Text { text, .. } => text.is_empty(),
            Content::File { .. } => false,
        },
        Body::Form { .. } | Body::Multipart { .. } | Body::File { .. } => false,
    }
}
