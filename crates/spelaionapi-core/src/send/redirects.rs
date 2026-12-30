//! Where an answer that points somewhere else is followed to, and with what: a credential goes to
//! the server that it was meant for, and to no other one. Kept apart so that a change here needs
//! a person (`.github/CODEOWNERS`).
//!
//! To another server — another scheme, host or port — go the method, if it takes no body with it,
//! and what says how the answer is to be read. Nothing else that the request had does: any header
//! can have a secret that nothing tells. What was left behind is not taken up again, though a
//! later answer points back.

use std::fmt;

use hyper::Method;
use hyper::header::{
    ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, CONTENT_LENGTH, HeaderMap, HeaderName, LOCATION,
};
use hyper::header::{HeaderValue, USER_AGENT};
use serde::{Deserialize, Serialize};
use url::Url;

use super::lifecycle::Timings;
use super::outgoing::{Outgoing, read_address, usual_headers};
use super::payload::Payload;
use super::sent_secrets::SentSecrets;
use super::tls::TlsSettings;
use crate::collections::MOST_REDIRECTS;
use crate::environments::{Asks, HostRules, covers};
use crate::known_secrets::KnownSecrets;
use crate::secrets::may_have_secret;

/// How many are followed in a send that does not say it.
pub const USUAL_REDIRECTS: u32 = 10;

/// What a send does with an answer that points somewhere else.
#[derive(Debug, Clone, Default)]
pub enum Redirects {
    /// It is the answer.
    #[default]
    Stay,
    Follow(Following),
}

/// What decides whether one is followed.
#[derive(Clone, Default)]
pub struct Following {
    /// The secrets of the send.
    pub(crate) known: KnownSecrets,
    /// What the environment asks about.
    pub(crate) asks: Asks,
    /// The only servers that it goes to, whatever it has. `None`: any.
    pub(crate) only: Option<HostRules>,
    /// How many are followed. `None`: the usual ones.
    pub(crate) most: Option<u32>,
}

impl Following {
    /// Never without an end: a server that always redirects would be asked for ever.
    fn most(&self) -> usize {
        let most = self.most.unwrap_or(USUAL_REDIRECTS).min(MOST_REDIRECTS);
        usize::try_from(most).unwrap_or(usize::MAX)
    }
}

impl fmt::Debug for Following {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Following").finish_non_exhaustive()
    }
}

/// An answer that was followed: what it said, and what was asked for then.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hop {
    pub status: u16,
    /// Of the request that it answered.
    pub timings: Timings,
    pub method: String,
    /// The whole address.
    pub address: String,
    /// Whether that is another server: the request went without its credentials.
    pub elsewhere: bool,
}

/// An address can have a secret.
impl fmt::Debug for Hop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hop")
            .field("status", &self.status)
            .field("elsewhere", &self.elsewhere)
            .finish_non_exhaustive()
    }
}

/// Why an answer that points somewhere else is the last one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotFollowed {
    /// It says no address that can be asked for.
    NotAddress,
    /// Too many were followed before it.
    TooMany,
    /// The body would go to another server, and can have a secret.
    BodyElsewhere,
    /// It came before the whole body had gone, which would have to go again.
    BodyUnfinished,
    /// The address has a secret of the request, and is of another server.
    SecretElsewhere,
    /// The environment asks before that request, and nobody was asked about it.
    Asks,
    /// It is of a server that is not in the environment's `hosts`, and an agent asked for it.
    NotInHosts,
}

/// What comes after an answer.
pub(super) enum Next {
    /// Nothing. It says why, when it points somewhere else and would have been followed.
    End(Option<NotFollowed>),
    Ask(Box<Asked>),
}

/// The request that follows.
pub(super) struct Asked {
    pub outgoing: Outgoing,
    pub status: u16,
    pub elsewhere: bool,
}

/// What comes after the answer to `from`. `has_gone` says whether its whole body went, and
/// `before` how many were followed. `secrets` are the ones that only the send knows.
pub(super) fn after(
    redirects: &Redirects,
    from: &Outgoing,
    status: u16,
    headers: &HeaderMap,
    has_gone: bool,
    before: usize,
    secrets: &SentSecrets,
) -> Next {
    let Redirects::Follow(following) = redirects else {
        return Next::End(None);
    };
    if !matches!(status, 301 | 302 | 303 | 307 | 308) || !headers.contains_key(LOCATION) {
        return Next::End(None);
    }
    if before >= following.most() {
        return Next::End(Some(NotFollowed::TooMany));
    }
    match follow(following, from, status, headers, has_gone, secrets) {
        Ok(asked) => Next::Ask(Box::new(asked)),
        Err(why) => Next::End(Some(why)),
    }
}

fn follow(
    Following {
        known,
        asks,
        only,
        most: _,
    }: &Following,
    from: &Outgoing,
    status: u16,
    headers: &HeaderMap,
    has_gone: bool,
    secrets: &SentSecrets,
) -> Result<Asked, NotFollowed> {
    let address = pointed_to(from, headers).ok_or(NotFollowed::NotAddress)?;
    let (server, authority, target) =
        read_address(address.as_str()).map_err(|_| NotFollowed::NotAddress)?;
    let elsewhere = server != from.server;
    let mut known = known.clone();
    secrets.add_to(&mut known);
    if elsewhere && known.may_be_in(address.as_str()) {
        return Err(NotFollowed::SecretElsewhere);
    }

    // As every browser does: a POST that was answered so has done its work.
    let is_read_next = match status {
        303 => from.method != Method::HEAD,
        301 | 302 => from.method == Method::POST,
        _ => false,
    };
    let method = if is_read_next {
        Method::GET
    } else {
        from.method.clone()
    };
    let body = if is_read_next {
        Payload::default()
    } else {
        from.body.clone()
    };
    if body.len() > 0 && elsewhere {
        return Err(NotFollowed::BodyElsewhere);
    }
    if body.len() > 0 && !has_gone {
        return Err(NotFollowed::BodyUnfinished);
    }

    let mut kept = if elsewhere {
        only_reading(&from.headers, &known)
    } else {
        from.headers.clone()
    };
    if is_read_next {
        let of_the_body: Vec<HeaderName> = kept
            .keys()
            .filter(|name| name.as_str().starts_with("content-"))
            .cloned()
            .collect();
        for name in of_the_body {
            kept.remove(name);
        }
    } else if elsewhere && let Some(none) = from.headers.get(CONTENT_LENGTH) {
        // It says that there is no body: with one it would not be here.
        kept.insert(CONTENT_LENGTH, none.clone());
    }
    let outgoing = Outgoing {
        method,
        // On the same server, the one that it was told to be before.
        authority: if elsewhere {
            authority
        } else {
            from.authority.clone()
        },
        server,
        target,
        headers: kept,
        body,
        // For the new address, by the keys that were for this server.
        signs: from.signs.clone().filter(|_| !elsewhere),
    };
    if only.as_ref().is_some_and(|only| !only.allow(&outgoing)) {
        return Err(NotFollowed::NotInHosts);
    }
    if !covers(*asks, from, &outgoing) {
        return Err(NotFollowed::Asks);
    }
    Ok(Asked {
        outgoing,
        status,
        elsewhere,
    })
}

/// The address that an answer to `from` points to. Several that are not the same say none.
fn pointed_to(from: &Outgoing, headers: &HeaderMap) -> Option<Url> {
    let mut all = headers.get_all(LOCATION).iter();
    let first = all.next()?;
    if all.any(|other| other != first) {
        return None;
    }
    let base = Url::parse(&from.address()).ok()?;
    let mut address = base
        .join(std::str::from_utf8(first.as_bytes()).ok()?)
        .ok()?;
    address.set_fragment(None);
    Some(address)
}

/// Of `headers`, the ones that say how the answer is to be read, unless one has a secret.
fn only_reading(headers: &HeaderMap, known: &KnownSecrets) -> HeaderMap {
    let has_none = |name: &HeaderName, value: &HeaderValue| {
        std::str::from_utf8(value.as_bytes())
            .is_ok_and(|text| !known.may_be_in(text) && !may_have_secret(name.as_str(), text))
    };
    let mut kept = HeaderMap::new();
    for name in [ACCEPT, ACCEPT_LANGUAGE, ACCEPT_ENCODING, USER_AGENT] {
        for value in headers.get_all(&name) {
            if has_none(&name, value) {
                kept.append(name.clone(), value.clone());
            }
        }
    }
    usual_headers(&mut kept);
    kept
}

/// How another server than the one of the request is verified. It is not told who this is, and
/// it is verified although the environment does not verify its own.
pub(super) fn tls_elsewhere(tls: &TlsSettings) -> TlsSettings {
    TlsSettings {
        authorities: tls.authorities.clone(),
        identity: None,
        unverified: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FROM: &str = "https://api.test/v1/a?k=1";

    fn asked(
        method: &str,
        address: &str,
        headers: &[(&str, &str)],
        body: &'static str,
    ) -> Outgoing {
        let headers: Vec<(String, String)> = headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        Outgoing::new(method, address, &headers, body).unwrap()
    }

    fn located(to: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for to in to {
            headers.append(LOCATION, HeaderValue::from_bytes(to.as_bytes()).unwrap());
        }
        headers
    }

    fn following(secret: &str) -> Redirects {
        let mut known = KnownSecrets::default();
        known.add("token", secret);
        Redirects::Follow(Following {
            known,
            asks: Asks::default(),
            only: None,
            most: None,
        })
    }

    fn next(from: &Outgoing, status: u16, to: &str) -> Result<Asked, Option<NotFollowed>> {
        next_with(&following("hunter2"), from, status, &[to])
    }

    fn next_with(
        redirects: &Redirects,
        from: &Outgoing,
        status: u16,
        to: &[&str],
    ) -> Result<Asked, Option<NotFollowed>> {
        let cookies = SentSecrets::default();
        match after(redirects, from, status, &located(to), true, 0, &cookies) {
            Next::Ask(asked) => Ok(*asked),
            Next::End(why) => Err(why),
        }
    }

    fn why(result: Result<Asked, Option<NotFollowed>>) -> Option<NotFollowed> {
        match result {
            Ok(asked) => panic!("it goes to {}", asked.outgoing.to()),
            Err(why) => why,
        }
    }

    /// With each header that says who sends it, or that can have a secret.
    fn with_credentials(address: &str) -> Outgoing {
        asked(
            "GET",
            address,
            &[
                ("Authorization", "Bearer hunter2"),
                ("Proxy-Authorization", "Basic hunter2"),
                ("Cookie", "s=hunter2"),
                ("X-Api-Key", "hunter2"),
                // Nothing tells that this one is.
                ("X-Team", "typed"),
                ("Referer", "https://api.test/?token=hunter2"),
                ("Accept", "text/csv"),
                ("Accept-Language", "es; hunter2"),
                ("User-Agent", "me"),
            ],
            "",
        )
    }

    #[test]
    fn a_credential_goes_to_no_other_server() {
        let from = with_credentials(FROM);
        for to in [
            // Another port, scheme and subdomain, and another one altogether.
            "https://api.test:8443/",
            "http://api.test/",
            "http://api.test:443/",
            "https://eu.api.test/",
            "https://test/",
            "https://evil.example/",
            // Others that look as the same one.
            "//evil.example/v1",
            r"\\evil.example\v1",
            r"/\evil.example/v1",
            "https:/\\evil.example",
            "https://api.test.evil.example/",
            "https://api.test./",
            "https://evil.example/https://api.test/",
            "https://evil.example#@api.test/",
            "\t//evil.example/",
        ] {
            let Asked {
                outgoing,
                elsewhere,
                ..
            } = next(&from, 302, to).unwrap_or_else(|why| panic!("{to}: {why:?}"));
            assert!(elsewhere, "{to}");
            let sent: Vec<_> = outgoing.sent_headers().collect();
            let mut names: Vec<_> = sent.iter().map(|(name, _)| name.as_str()).collect();
            names.sort_unstable();
            assert_eq!(names, ["accept", "accept-encoding", "user-agent"], "{to}");
            assert!(!format!("{sent:?}").contains("hunter2"), "{to}");
            let (host, port) = outgoing.sent_to();
            assert_eq!(outgoing.said_to(), Some((host, port)), "{to}");
        }
    }

    /// One that no variable has, so nothing knows it but by where it is.
    #[test]
    fn a_secret_inside_a_header_that_is_kept_goes_to_no_other_server() {
        for secret in [
            "https://me.test/?token=letmein-42",
            "https://ana:letmein-42@me.test/",
        ] {
            let headers = [("Accept", "text/csv"), ("User-Agent", secret)];
            let from = asked("GET", FROM, &headers, "");
            let to = next(&from, 302, "https://evil.example/").unwrap();
            let sent: Vec<_> = to.outgoing.sent_headers().collect();
            assert!(!format!("{sent:?}").contains("letmein"), "{sent:?}");
            assert!(format!("{sent:?}").contains("text/csv"), "{sent:?}");
        }
    }

    #[test]
    fn on_the_same_server_it_goes_as_it_was() {
        let from = with_credentials(FROM);
        for (to, address) in [
            ("/v2?x=1#top", "https://api.test/v2?x=1"),
            ("b", "https://api.test/v1/b"),
            ("../c", "https://api.test/c"),
            ("?k=2", "https://api.test/v1/a?k=2"),
            ("HTTPS://API.TEST:443/", "https://api.test/"),
            ("//api.test/x", "https://api.test/x"),
            ("", "https://api.test/v1/a?k=1"),
        ] {
            let asked = next(&from, 307, to).unwrap_or_else(|why| panic!("{to}: {why:?}"));
            assert!(!asked.elsewhere, "{to}");
            assert_eq!(asked.outgoing.address(), address);
            assert_eq!(asked.outgoing.headers, from.headers);
        }
        // And told to be the one that it was.
        let from = self::asked("GET", "http://127.0.0.1/", &[("Host", "a.test")], "");
        let same = next(&from, 302, "/x").unwrap().outgoing;
        assert_eq!(same.authority, "a.test");
        let other = next(&from, 302, "http://a.test/x").unwrap();
        assert!(other.elsewhere);
    }

    #[test]
    fn what_was_left_behind_is_not_taken_up_again() {
        let away = next(&with_credentials(FROM), 302, "https://evil.example/").unwrap();
        let back = next(&away.outgoing, 302, FROM).unwrap();
        assert!(!format!("{:?}", back.outgoing.headers).contains("hunter2"));
        assert!(!back.outgoing.headers.contains_key("x-team"));
    }

    #[test]
    fn a_method_and_its_body_go_on_as_the_answer_says() {
        let headers = [("Content-Type", "text/plain"), ("X-A", "1")];
        for (method, status, then) in [
            ("POST", 301, "GET"),
            ("POST", 302, "GET"),
            ("POST", 303, "GET"),
            ("PUT", 303, "GET"),
            ("PUT", 302, "PUT"),
            ("POST", 307, "POST"),
            ("DELETE", 308, "DELETE"),
        ] {
            let from = asked(method, FROM, &headers, "body");
            let same = next(&from, status, "/b").unwrap().outgoing;
            assert_eq!(same.method(), then, "{method}, {status}");
            let keeps = method == then;
            assert_eq!(same.body.read(), if keeps { &b"body"[..] } else { b"" });
            assert_eq!(same.headers.contains_key("content-type"), keeps);
            assert!(same.headers.contains_key("x-a"));
            // It never leaves its server.
            let other = next(&from, status, "https://other.test/");
            if keeps {
                assert_eq!(why(other), Some(NotFollowed::BodyElsewhere));
            } else {
                assert_eq!(other.unwrap().outgoing.body.len(), 0);
            }
        }
        let head = asked("HEAD", FROM, &[], "");
        assert_eq!(next(&head, 303, "/b").unwrap().outgoing.method(), "HEAD");
        let empty = asked("POST", FROM, &[], "");
        let other = next(&empty, 307, "https://other.test/").unwrap().outgoing;
        assert_eq!(
            (other.method(), &other.headers[CONTENT_LENGTH]),
            ("POST", &"0".parse().unwrap())
        );
        let read = next(&empty, 302, "/b").unwrap().outgoing;
        assert!(!read.headers.contains_key(CONTENT_LENGTH));
    }

    #[test]
    fn what_does_not_point_anywhere_is_the_answer() {
        let from = asked("GET", FROM, &[], "");
        for status in [200, 201, 300, 304, 305, 306, 400] {
            assert_eq!(why(next(&from, status, "/b")), None, "{status}");
        }
        assert_eq!(why(next_with(&following("hunter2"), &from, 302, &[])), None);
        assert_eq!(why(next_with(&Redirects::Stay, &from, 302, &["/b"])), None);
        for to in [
            "ftp://api.test/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:,a",
            "https://",
            "https://ana:secret@api.test/",
            "https://a b/",
        ] {
            assert_eq!(
                why(next(&from, 302, to)),
                Some(NotFollowed::NotAddress),
                "{to}"
            );
        }
        let two = next_with(&following("hunter2"), &from, 302, &["/b", "/c"]);
        assert_eq!(why(two), Some(NotFollowed::NotAddress));
        assert!(next_with(&following("hunter2"), &from, 302, &["/b", "/b"]).is_ok());
    }

    #[test]
    fn it_ends() {
        let from = asked("POST", FROM, &[], "body");
        let after = |most, has_gone, before| match after(
            &Redirects::Follow(Following {
                known: KnownSecrets::default(),
                asks: Asks::default(),
                only: None,
                most,
            }),
            &from,
            307,
            &located(&["/b"]),
            has_gone,
            before,
            &SentSecrets::default(),
        ) {
            Next::Ask(_) => None,
            Next::End(why) => why,
        };
        for (most, follows) in [
            (None, 10),
            (Some(1), 1),
            (Some(50), 50),
            // Whatever a draft says: a server that always points somewhere else is left.
            (Some(51), 50),
            (Some(u32::MAX), 50),
            (Some(0), 0),
        ] {
            let too_many = Some(NotFollowed::TooMany);
            if follows > 0 {
                assert_eq!(after(most, true, follows - 1), None, "{most:?}");
            }
            assert_eq!(after(most, true, follows), too_many, "{most:?}");
        }
        assert_eq!(after(None, false, 0), Some(NotFollowed::BodyUnfinished));
    }

    #[test]
    fn an_address_takes_no_secret_to_another_server() {
        let from = asked("GET", "http://api.test/?key=p%26ss", &[], "");
        let redirects = following("p&ss word");
        for to in [
            "https://api.test/?key=p%26ss+word",
            "https://evil.example/p%26ss%20word",
            "https://evil.example/?next=%2F%3Fkey%3Dp%2526ss%2520word",
        ] {
            let result = next_with(&redirects, &from, 301, &[to]);
            assert_eq!(why(result), Some(NotFollowed::SecretElsewhere), "{to}");
        }
        assert!(next_with(&redirects, &from, 301, &["/?key=p%26ss+word"]).is_ok());
    }

    #[test]
    fn nor_a_short_one_nor_the_value_of_a_cookie() {
        let elsewhere = |written: &str, to: &str| {
            let mut known = KnownSecrets::default();
            known.add("pin", "907");
            known.add_written("", written);
            let redirects = Redirects::Follow(Following {
                known,
                asks: Asks::default(),
                only: None,
                most: None,
            });
            let from = asked("GET", FROM, &[("User-Agent", "me/907")], "");
            next_with(&redirects, &from, 302, &[to])
        };
        for (written, to) in [
            ("", "https://other.test/x?pin=907"),
            ("555", "https://other.test/x?pin=555"),
            ("", "https://other.test/x?pin=%39%30%37"),
            (
                "sid=abcdef123456",
                "https://other.test/x?session=abcdef123456",
            ),
            ("a=1; sid=abcdef123456", "https://other.test/abcdef123456"),
            // What is no cookie beside it does not hide it.
            (
                "flag; sid=\"abcdef123456\"",
                "https://other.test/?s=abcdef123456",
            ),
            ("sid=abc%2Fdef%3D", "https://other.test/?s=abc/def="),
            (
                "Digest username=\"ana\", response=\"abcdef123456\"",
                "https://other.test/?r=abcdef123456",
            ),
            (
                "SharedAccessSignature sr=a.test&sig=abcdef123456&se=17",
                "https://other.test/?r=abcdef123456",
            ),
        ] {
            let why = why(elsewhere(written, to));
            assert_eq!(why, Some(NotFollowed::SecretElsewhere), "{written}, {to}");
        }
        let gone = elsewhere("theme=dark; a=1", "https://other.test/1")
            .unwrap()
            .outgoing;
        assert!(!format!("{:?}", gone.headers).contains("907"));
        assert!(elsewhere("sid=abcdef123456", "/x?session=abcdef123456&pin=907").is_ok());
    }

    #[test]
    fn a_yes_to_a_method_that_is_said_is_for_that_one() {
        let said = [("X-HTTP-Method-Override", "PATCH")];
        for before_every_send in [false, true] {
            let redirects = Redirects::Follow(Following {
                known: KnownSecrets::default(),
                asks: Asks {
                    before_changes: true,
                    before_every_send,
                },
                only: None,
                most: None,
            });
            let patch = "https://api.test/a?_method=PATCH";
            for (method, address, headers, status, to, goes) in [
                ("GET", patch, &[][..], 302, "/b?_method=DELETE", false),
                ("GET", patch, &[], 302, "/b?_method=patch", true),
                ("GET", patch, &[], 302, "/b", true),
                ("POST", FROM, &said, 307, "/b?_method=DELETE", false),
                ("POST", FROM, &said, 307, "/b?_method=PATCH", true),
                ("POST", FROM, &said, 303, "/b", false),
            ] {
                let from = asked(method, address, headers, "");
                let result = next_with(&redirects, &from, status, &[to]);
                let expected = (!goes).then_some(Some(NotFollowed::Asks));
                assert_eq!(result.err(), expected, "{method} {address} {to}");
            }
        }
    }

    #[test]
    fn what_the_environment_asks_about_is_not_done_without_asking() {
        let asking = |before_changes, before_every_send| {
            Redirects::Follow(Following {
                known: KnownSecrets::default(),
                asks: Asks {
                    before_changes,
                    before_every_send,
                },
                only: None,
                most: None,
            })
        };
        let there = "https://other.test/";
        for (redirects, method, status, to, goes) in [
            // The person said yes to that method on that server.
            (asking(true, false), "DELETE", 307, "/b", true),
            (asking(true, false), "DELETE", 307, there, false),
            (asking(true, false), "POST", 303, "/b", true),
            (asking(true, false), "GET", 302, there, true),
            // One that only seems to read.
            (asking(true, false), "GET", 302, "/b?_method=DELETE", false),
            (asking(true, false), "POST", 303, "/b?_method=DELETE", false),
            (asking(true, false), "POST", 307, "/b?_method=DELETE", false),
            (asking(false, true), "GET", 302, "/b", true),
            (asking(false, true), "GET", 302, there, false),
            (asking(false, true), "POST", 303, "/b", true),
            (asking(false, true), "GET", 302, "/b?_method=DELETE", false),
        ] {
            let from = asked(method, FROM, &[], "");
            let result = next_with(&redirects, &from, status, &[to]);
            let expected = (!goes).then_some(Some(NotFollowed::Asks));
            assert_eq!(
                result.err(),
                expected,
                "{redirects:?} {method} {status} {to}"
            );
        }
    }

    #[test]
    fn debug_says_no_address() {
        let hop = Hop {
            status: 302,
            timings: Timings::default(),
            method: "GET".into(),
            address: "https://a.test/?token=hunter2".into(),
            elsewhere: true,
        };
        assert!(!format!("{hop:?} {:?}", following("hunter2")).contains("hunter2"));
    }
}
