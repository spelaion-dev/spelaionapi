//! Where the browser comes back to with a code (RFC 8252, 7.3): a port of this computer that
//! only this computer reaches, open while a login lasts and no longer. Any program and any page
//! of here can ask it something, so it takes one answer, the one that has the `state` of this
//! login, and tells nothing to the others.

use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use hyper::body::{Body, Frame, SizeHint};
use hyper::header::{ACCEPT_LANGUAGE, HOST, HeaderMap, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Response, StatusCode, Uri};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use url::form_urlencoded;

use super::problem::TokenProblem;
use super::proof::is_same;
use crate::collections::RedirectUrl;

/// How many are heard at once: a browser opens one or two.
const MOST: usize = 16;
/// How long one has to say what it asks for.
const TO_ASK: Duration = Duration::from_secs(10);
/// How long the page that says that it is over has to arrive.
const TO_SAY_SO: Duration = Duration::from_secs(3);

/// Whoever asks the person says no.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Denied {
    pub error: String,
    pub description: String,
}

pub(super) struct Callback {
    listener: TcpListener,
    redirect: RedirectUrl,
    port: u16,
}

/// What is expected of whoever comes back.
struct Expected {
    path: String,
    port: u16,
    state: String,
}

/// What somebody that asked something is.
#[derive(Debug, PartialEq, Eq)]
enum Came {
    /// The browser, with the answer of this login.
    Back(Result<String, Denied>),
    /// For another page: the browser itself asks for an icon.
    Elsewhere,
    /// It asks for the page, and is not the answer of this login.
    NotOurs,
}

impl Callback {
    pub async fn listen(redirect: &RedirectUrl) -> Result<Self, TokenProblem> {
        let wanted = redirect.port.unwrap_or(0);
        let not_listening = |error: std::io::Error| TokenProblem::NotListening {
            address: redirect.at(wanted),
            detail: error.to_string(),
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, wanted))
            .await
            .map_err(not_listening)?;
        let port = listener.local_addr().map_err(not_listening)?.port();
        Ok(Self {
            listener,
            redirect: redirect.clone(),
            port,
        })
    }

    /// Where the browser is told to come back.
    pub fn address(&self) -> String {
        self.redirect.at(self.port)
    }

    /// Waits for the browser to come back with the code of the login `state`.
    pub async fn code(self, state: &str) -> Result<String, Denied> {
        let expected = Arc::new(Expected {
            path: self.redirect.asked_path().to_owned(),
            port: self.port,
            state: state.to_owned(),
        });
        let (tell, mut told) = mpsc::channel(1);
        let mut heard = JoinSet::new();
        loop {
            tokio::select! {
                Some(answer) = told.recv() => {
                    // Nobody else is heard, and the page that says so still has to arrive.
                    tokio::spawn(async move {
                        let all = async { while heard.join_next().await.is_some() {} };
                        let _ = tokio::time::timeout(TO_SAY_SO, all).await;
                    });
                    return answer;
                }
                Some(_) = heard.join_next() => {}
                came = self.listener.accept(), if heard.len() < MOST => match came {
                    Ok((stream, _)) => {
                        heard.spawn(hear(stream, expected.clone(), tell.clone()));
                    }
                    // Of that one, or of all for now.
                    Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                },
            }
        }
    }
}

/// Answers one request, and closes.
async fn hear(
    stream: TcpStream,
    expected: Arc<Expected>,
    tell: mpsc::Sender<Result<String, Denied>>,
) {
    let service = service_fn(move |request: hyper::Request<hyper::body::Incoming>| {
        let came = expected.who(request.method(), request.uri(), request.headers());
        let page = page(&came, request.headers());
        if let Came::Back(answer) = came {
            // With one already there, this is the same page asked for again.
            let _ = tell.try_send(answer);
        }
        async move { Ok::<_, Infallible>(page) }
    });
    let mut server = http1::Builder::new();
    server
        .keep_alive(false)
        .timer(TokioTimer::new())
        .header_read_timeout(TO_ASK);
    // Whoever leaves in the middle asked for nothing.
    let _ = server.serve_connection(TokioIo::new(stream), service).await;
}

impl Expected {
    fn who(&self, method: &Method, asked: &Uri, headers: &HeaderMap) -> Came {
        // A page of anywhere can have a name that is this computer's address: its `Host` says it.
        let mut hosts = headers.get_all(HOST).iter();
        let host = hosts.next().map(HeaderValue::as_bytes);
        let own = format!("127.0.0.1:{}", self.port);
        let is_here = host == Some(own.as_bytes())
            || (self.port == 80 && host == Some(b"127.0.0.1".as_slice()));
        if !is_here || hosts.next().is_some() || asked.authority().is_some() {
            return Came::Elsewhere;
        }
        if method != Method::GET || asked.path() != self.path {
            return Came::Elsewhere;
        }
        let query = asked.query().unwrap_or_default();
        let mut said: [Vec<String>; 4] = Default::default();
        for (name, value) in form_urlencoded::parse(query.as_bytes()) {
            let at = ["state", "code", "error", "error_description"]
                .iter()
                .position(|own| *own == name);
            if let Some(of_it) = at.and_then(|at| said.get_mut(at)) {
                of_it.push(value.into_owned());
            }
        }
        let [states, codes, errors, descriptions] = said;
        // Said twice, which one counts would be up to who reads it.
        let [state] = states.as_slice() else {
            return Came::NotOurs;
        };
        if !is_same(state, &self.state) {
            return Came::NotOurs;
        }
        match (codes.as_slice(), errors.as_slice()) {
            ([code], []) if !code.is_empty() => Came::Back(Ok(code.clone())),
            ([], [error]) if !error.is_empty() => Came::Back(Err(Denied {
                error: error.clone(),
                description: descriptions.first().cloned().unwrap_or_default(),
            })),
            _ => Came::NotOurs,
        }
    }
}

/// What the browser shows. Nothing of what was asked for is in it, and it has no script.
fn page(came: &Came, headers: &HeaderMap) -> Response<Text> {
    let is_spanish = headers
        .get(ACCEPT_LANGUAGE)
        .and_then(|language| language.to_str().ok())
        .and_then(|languages| languages.trim().get(..2))
        .is_some_and(|first| first.eq_ignore_ascii_case("es"));
    let (status, english, spanish) = match came {
        Came::Back(Ok(_)) => (
            StatusCode::OK,
            "Done. You can close this page and go back to SpelaionAPI.",
            "Hecho. Puedes cerrar esta página y volver a SpelaionAPI.",
        ),
        Came::Back(Err(_)) => (
            StatusCode::OK,
            "There is no permission. SpelaionAPI says why: you can close this page.",
            "No hay permiso. SpelaionAPI dice por qué: puedes cerrar esta página.",
        ),
        Came::Elsewhere => (
            StatusCode::NOT_FOUND,
            "There is nothing here.",
            "Aquí no hay nada.",
        ),
        Came::NotOurs => (
            StatusCode::BAD_REQUEST,
            "SpelaionAPI is not waiting for this answer.",
            "SpelaionAPI no espera esta respuesta.",
        ),
    };
    let (language, says) = if is_spanish {
        ("es", spanish)
    } else {
        ("en", english)
    };
    let html = format!(
        "<!doctype html><html lang=\"{language}\"><meta charset=\"utf-8\"><meta name=\"color-scheme\" content=\"light dark\"><title>SpelaionAPI</title><style>body{{font:1rem system-ui,sans-serif;margin:4rem auto;max-width:36rem;padding:0 1rem}}</style><p>{says}</p></html>\n"
    );
    let mut response = Response::new(Text(Some(Bytes::from(html))));
    *response.status_mut() = status;
    for (name, value) in [
        ("content-type", "text/html; charset=utf-8"),
        (
            "content-security-policy",
            "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'",
        ),
        // Its address has the code.
        ("cache-control", "no-store"),
        ("referrer-policy", "no-referrer"),
        ("x-content-type-options", "nosniff"),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    response
}

/// A page, in one piece.
struct Text(Option<Bytes>);

impl Body for Text {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        std::task::Poll::Ready(self.0.take().map(|text| Ok(Frame::data(text))))
    }

    fn is_end_stream(&self) -> bool {
        self.0.is_none()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.0.as_ref().map_or(0, |text| text.len() as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(method: &Method, asked: &str, hosts: &[&str]) -> Came {
        let expected = Expected {
            path: "/callback".into(),
            port: 8765,
            state: "s-1".into(),
        };
        let mut headers = HeaderMap::new();
        for host in hosts {
            headers.append(HOST, HeaderValue::from_str(host).unwrap());
        }
        expected.who(method, &asked.parse().unwrap(), &headers)
    }

    fn get(asked: &str) -> Came {
        who(&Method::GET, asked, &["127.0.0.1:8765"])
    }

    #[test]
    fn only_the_answer_of_this_login_is_taken() {
        let code = |code: &str| Came::Back(Ok(code.to_owned()));
        assert_eq!(get("/callback?code=c%2B1&state=s-1"), code("c+1"));
        assert_eq!(
            get("/callback?state=s-1&code=c&iss=https%3A%2F%2Fa"),
            code("c")
        );
        for asked in [
            "/callback",
            "/callback?code=c",
            "/callback?code=c&state=",
            "/callback?code=c&state=s-2",
            "/callback?code=c&state=S-1",
            "/callback?code=c&state=s-1&state=s-2",
            "/callback?code=c&state=s-2&state=s-1",
            "/callback?code=c&code=d&state=s-1",
            "/callback?code=&state=s-1",
            "/callback?state=s-1",
            "/callback?code=c&error=e&state=s-1",
            // Its answer to an attacker's error is not this login's either.
            "/callback?error=access_denied",
            "/callback?error=access_denied&state=s-2",
        ] {
            assert_eq!(get(asked), Came::NotOurs, "{asked}");
        }
        for asked in ["/", "/favicon.ico", "/callback/?code=c&state=s-1"] {
            assert_eq!(get(asked), Came::Elsewhere, "{asked}");
        }
    }

    #[test]
    fn a_no_is_told_as_it_was_said() {
        assert_eq!(
            get("/callback?error=access_denied&error_description=The+person+said+no&state=s-1"),
            Came::Back(Err(Denied {
                error: "access_denied".into(),
                description: "The person said no".into(),
            }))
        );
    }

    #[test]
    fn a_page_of_elsewhere_is_told_nothing() {
        let asked = "/callback?code=c&state=s-1";
        for hosts in [
            &["evil.example"][..],
            &["evil.example:8765"],
            &["localhost:8765"],
            &["127.0.0.1"],
            &["127.0.0.1:80"],
            &["127.0.0.1:8765", "evil.example"],
            &[],
        ] {
            assert_eq!(
                who(&Method::GET, asked, hosts),
                Came::Elsewhere,
                "{hosts:?}"
            );
        }
        for method in [Method::POST, Method::HEAD, Method::OPTIONS] {
            assert_eq!(who(&method, asked, &["127.0.0.1:8765"]), Came::Elsewhere);
        }
        let whole = "http://127.0.0.1:8765/callback?code=c&state=s-1";
        assert_eq!(get(whole), Came::Elsewhere);
    }

    #[test]
    fn a_page_repeats_nothing_and_runs_nothing() {
        let mut headers = HeaderMap::new();
        for (language, word) in [("es-ES,es;q=0.9", "Hecho"), ("en", "Done"), ("e", "Done")] {
            headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static(language));
            let mut page = page(&Came::Back(Ok("the-code".into())), &headers);
            let text = page.body_mut().0.take().unwrap();
            let text = std::str::from_utf8(&text).unwrap();
            assert!(
                text.contains(word) && !text.contains("the-code"),
                "{language}: {text}"
            );
            let policy = &page.headers()["content-security-policy"];
            assert!(policy.to_str().unwrap().starts_with("default-src 'none'"));
            assert_eq!(page.headers()["cache-control"], "no-store");
        }
    }
}
