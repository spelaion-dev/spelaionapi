//! A request as it is edited in a tab: what the person can change there. The rest of its file (its
//! name) stays as it is.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::model::{Auth, Body, Content, GraphQlDocument, Part, Request, Row};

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
        }
    }

    /// The request it makes of `was`, which is what its file says; `None` for a new one.
    pub fn over(self, was: Option<&Request>) -> Request {
        let Self {
            method,
            url,
            query,
            path,
            mut headers,
            auth,
            mut body,
            follow_redirects,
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
        // Nor the variables of a query that are blank.
        if let (Some(Body::Graphql(says)), Some(Body::Graphql(was))) = (&mut body, &request.body) {
            let is_blank = |text: &String| text.trim().is_empty();
            if says.query_variables.is_none() && was.query_variables.as_ref().is_some_and(is_blank)
            {
                says.query_variables.clone_from(&was.query_variables);
            }
        }
        request.options.follow_redirects = follow_redirects;
        request.body = body.filter(|body| !is_blank(body) || request.body.as_ref() == Some(body));
        Request {
            method,
            url,
            query,
            path,
            headers,
            auth,
            ..request
        }
    }
}

/// How long a send of a tab may take, in seconds, as its request says it. `None`: what its folder
/// says. It is apart from `Edited`, which is looked through for what may be secret: a number never is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Times {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_timeout: Option<u32>,
    /// Of the whole send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u32>,
}

impl Times {
    /// What a tab shows of `request`.
    pub fn of(request: &Request) -> Self {
        Self {
            connect_timeout: request.options.connect_timeout,
            timeout: request.options.timeout,
        }
    }

    /// `request` with them, instead of its own.
    pub fn over(self, mut request: Request) -> Request {
        request.options.connect_timeout = self.connect_timeout;
        request.options.timeout = self.timeout;
        request
    }
}

/// `request` with that documentation instead of its own. An empty one is none, unless its file says
/// the same. It is apart from `Edited` as `Times` is: nothing of it is sent.
pub fn described(mut request: Request, description: Option<String>) -> Request {
    let is_none = |text: &Option<String>| text.as_ref().is_none_or(String::is_empty);
    if !(is_none(&description) && is_none(&request.description)) {
        request.description = description.filter(|text| !text.is_empty());
    }
    request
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
        Body::Graphql(says) => {
            let is_blank = match &says.document {
                GraphQlDocument::Query { query } => query.is_empty(),
                GraphQlDocument::File { file } => file.is_empty(),
            };
            is_blank && says.query_variables.is_none() && says.operation.is_none()
        }
    }
}
