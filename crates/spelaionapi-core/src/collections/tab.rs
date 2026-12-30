//! A request as it is edited in a tab: what the person can change there. The rest of its file (its
//! name) stays as it is.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::model::{Auth, Body, Content, OnlyHttp, Options, Parameter, Part, Request, Row};

/// What a tab has of a request. It may hold a secret that the person typed: it has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Edited {
    pub method: String,
    /// Without its query.
    pub url: String,
    pub query: Vec<Parameter>,
    /// The value of each `{name}` in `url`.
    pub path: BTreeMap<String, String>,
    pub headers: Vec<Row>,
    /// `None`: its folder's.
    pub auth: Option<Auth>,
    /// One with nothing in it is none.
    pub body: Option<Body>,
    pub how: HowSent,
}

/// How a tab is sent, but for how long it may take. `None`: what its folder says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HowSent {
    /// Whether an answer that points somewhere else is followed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_redirects: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_redirects: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_version: Option<OnlyHttp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_cookies: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accept_cookies: Option<bool>,
}

impl HowSent {
    pub fn of(options: &Options) -> Self {
        let Options {
            connect_timeout: _,
            timeout: _,
            follow_redirects,
            max_redirects,
            http_version,
            send_cookies,
            accept_cookies,
        } = *options;
        Self {
            follow_redirects,
            max_redirects,
            http_version,
            send_cookies,
            accept_cookies,
        }
    }

    /// They and `times`, as a request says them.
    pub fn with(self, times: Times) -> Options {
        let Self {
            follow_redirects,
            max_redirects,
            http_version,
            send_cookies,
            accept_cookies,
        } = self;
        Options {
            connect_timeout: times.connect_timeout,
            timeout: times.timeout,
            follow_redirects,
            max_redirects,
            http_version,
            send_cookies,
            accept_cookies,
        }
    }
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
            how: HowSent::of(&request.options),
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
            how,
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
        request.options = how.with(Times::of(&request));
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
