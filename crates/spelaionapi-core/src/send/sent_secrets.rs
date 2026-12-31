//! The secrets of a send that are known only once it is on its way: the cookies that go with it, what
//! it is signed with, and the passwords that the proxy and the SSH servers that it goes by are told.
//! Kept apart so that a change here needs a person (`.github/CODEOWNERS`).
//!
//! What comes back may have the cookies and the signature, and the proxy's password, since a proxy
//! can answer in the server's place. Whoever keeps or shows any of it takes them out first, and asks for them then:
//! more may have gone since (`add_to`). An SSH server only carries what others say, so its password
//! is looked for just in what it says itself, as the way fails (`out_of`): an answer has it by
//! chance alone, as `admin`.
//!
//! Each one is noted before whoever is told it can say anything: a connection that fails halfway
//! has told it too.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use spelaion_files::Secret;

use super::error::{SendError, SendProblem};
use super::route_error::RouteProblem;
use crate::known_secrets::{KnownSecrets, is_too_short};

/// Its clones are of the same send, or of the same way.
#[derive(Clone, Default)]
pub(crate) struct SentSecrets(Arc<Mutex<Vec<Sent>>>);

/// It has no `Debug`.
enum Sent {
    /// As their `Cookie` header had them.
    Cookies(String),
    /// What was made for this request alone, as a signature.
    Whole(String),
    /// What a proxy is told of who goes by it.
    Proxy { user: String, password: Secret },
    /// What an SSH server is told to let the person in.
    Hop(Secret),
    /// All that is told to open the way that it goes by, which other sends may go by too.
    Way(SentSecrets),
}

impl fmt::Debug for SentSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SentSecrets").finish_non_exhaustive()
    }
}

impl SentSecrets {
    fn all(&self) -> MutexGuard<'_, Vec<Sent>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn note_cookies(&self, cookies: &str) {
        self.all().push(Sent::Cookies(cookies.to_owned()));
    }

    pub(super) fn note_whole(&self, secret: &str) {
        self.all().push(Sent::Whole(secret.to_owned()));
    }

    pub(super) fn note_proxy(&self, user: &str, password: &Secret) {
        self.all().push(Sent::Proxy {
            user: user.to_owned(),
            password: password.clone(),
        });
    }

    pub(super) fn note_hop(&self, password: &Secret) {
        self.all().push(Sent::Hop(password.clone()));
    }

    /// What an SSH server asked with a question of its own. It may be which way to be let in the
    /// person wants, `1`, and then no error with a `1` would say why: one that is too short to be
    /// looked for is not noted.
    pub(super) fn note_answer(&self, answer: &Secret) {
        if !is_too_short(answer.expose()) {
            self.note_hop(answer);
        }
    }

    /// The ones of `way` are of this send from now on, also the ones that it is still to be told.
    pub(super) fn note_way(&self, way: &Self) {
        self.all().push(Sent::Way(way.clone()));
    }

    /// Adds to what is `known` the ones that have gone until now and may come back in an answer.
    pub fn add_to(&self, known: &mut KnownSecrets) {
        for sent in self.all().iter() {
            match sent {
                Sent::Cookies(cookies) => known.add_written("", cookies),
                Sent::Whole(secret) => known.add("", secret),
                Sent::Proxy { user, password } => known.add_basic(user, password.expose()),
                Sent::Hop(_) => {}
                Sent::Way(way) => way.add_to(known),
            }
        }
    }

    /// Adds the others: the ones that only an SSH server can repeat.
    fn add_hops_to(&self, known: &mut KnownSecrets) {
        for sent in self.all().iter() {
            match sent {
                Sent::Hop(password) => known.add("", password.expose()),
                Sent::Way(way) => way.add_hops_to(known),
                Sent::Cookies(_) | Sent::Whole(_) | Sent::Proxy { .. } => {}
            }
        }
    }

    /// `error`, to be shown, without them in what others wrote of it: whoever was told one may
    /// repeat it. The names in it are the person's own, and stay.
    pub(super) fn out_of(&self, mut error: SendError) -> SendError {
        let said = match &mut error.problem {
            SendProblem::NameNotFound { detail, .. }
            | SendProblem::NotReached { detail, .. }
            | SendProblem::NotReachedFromRoute { detail, .. }
            | SendProblem::NotReachedFromProxy { detail, .. }
            | SendProblem::Tls { detail, .. }
            | SendProblem::FileUnread { detail, .. }
            | SendProblem::Lost { detail }
            | SendProblem::NotHttp { detail }
            | SendProblem::NotDecoded { detail, .. }
            | SendProblem::NotKept { detail } => Some(detail),
            SendProblem::Route(error) => match &mut error.problem {
                RouteProblem::Other { detail } => Some(detail),
                RouteProblem::KeyChanged { .. }
                | RouteProblem::KeyRevoked { .. }
                | RouteProblem::HybridKeyMissing { .. }
                | RouteProblem::NotConfirmed
                | RouteProblem::NotLetIn { .. }
                | RouteProblem::NoAnswer { .. } => None,
            },
            // A proxy that says in which ways it is told who goes by it has been told nothing.
            SendProblem::Proxy(_)
            | SendProblem::FileCut { .. }
            | SendProblem::BodyChanged
            | SendProblem::HeadersTooLarge
            | SendProblem::OtherHttp { .. }
            | SendProblem::NeedsMemory { .. }
            | SendProblem::TooLong
            | SendProblem::TimedOut { .. }
            | SendProblem::KeychainSilent { .. }
            | SendProblem::Internal => None,
        };
        if let Some(said) = said {
            *said = self.out_of_said(said).unwrap_or_default();
        }
        error
    }

    /// `said`, what whoever is told them on the way wrote, without them. `None` if it may have one
    /// that is too short to be taken out: where it was would say it.
    pub(super) fn out_of_said(&self, said: &str) -> Option<String> {
        let mut known = KnownSecrets::default();
        self.add_to(&mut known);
        self.add_hops_to(&mut known);
        if known.can_be_found() {
            Some(known.out_of(said))
        } else if known.may_be_in(said) {
            None
        } else {
            Some(said.to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::send::{Phase, RouteError, RouteStep};

    /// Whoever hides them has a clone since before anything went.
    #[test]
    fn all_that_may_come_back_is_known_whatever_it_is() {
        let sent = SentSecrets::default();
        let hides = sent.clone();
        let out_of = |text: &str| {
            let mut known = KnownSecrets::default();
            hides.add_to(&mut known);
            known.out_of(text)
        };
        // `me:proxied-by-me`, as a proxy is told it.
        let said = "c00kie-of-mine, proxied-by-me, bWU6cHJveGllZC1ieS1tZQ==, h0p-of-mine";
        assert_eq!(out_of(said), said);
        sent.note_cookies("sid=c00kie-of-mine");
        let without_cookie = "***, proxied-by-me, bWU6cHJveGllZC1ieS1tZQ==, h0p-of-mine";
        assert_eq!(out_of(said), without_cookie);
        sent.note_whole("s1gned-by-me");
        assert_eq!(out_of("Signature=s1gned-by-me"), "Signature=***");
        // The way is noted before it is told anything.
        let way = SentSecrets::default();
        sent.note_way(&way);
        way.note_proxy("me", &Secret::new("proxied-by-me"));
        assert_eq!(out_of(said), "***, ***, ***, h0p-of-mine");
        // Whoever answers was never told it.
        way.note_hop(&Secret::new("h0p-of-mine"));
        assert_eq!(out_of(said), "***, ***, ***, h0p-of-mine");
    }

    #[test]
    fn an_error_is_shown_without_what_was_told() {
        let shown = |told: &SentSecrets, detail: &str| {
            let problem = SendProblem::Route(RouteError {
                step: RouteStep::Proxy,
                host: "abc.test".into(),
                problem: RouteProblem::Other {
                    detail: detail.into(),
                },
            });
            told.out_of(SendError::new(Phase::Route, problem))
                .problem
                .to_string()
        };
        let told = SentSecrets::default();
        assert_eq!(shown(&told, "502 abcd"), "the proxy (abc.test): 502 abcd");
        // The person chooses among what an SSH server offers.
        told.note_answer(&Secret::new("1"));
        told.note_answer(&Secret::new("abcd"));
        told.note_answer(&Secret::new("2\u{200d}\u{200d}"));
        assert_eq!(
            shown(&told, "1, 2: abcd"),
            "the proxy (abc.test): 1, 2: ***"
        );
        assert_eq!(shown(&told, "ab\u{2060}cd"), "the proxy (abc.test): ***");
        // What an SSH server says as it closes is written as a text of Rust's.
        told.note_hop(&Secret::new("pa\"ss\\word"));
        let said = format!("{:?}", "no pa\"ss\\word here");
        assert_eq!(shown(&told, &said), "the proxy (abc.test): \"no *** here\"");
        told.note_hop(&Secret::new("cafe\u{301}-12"));
        let said = format!("{:?}", "no cafe\u{301}-12 here");
        assert!(said.contains(r"\u{301}"));
        assert_eq!(shown(&told, &said), "the proxy (abc.test): \"no *** here\"");
        // Where one so short was would say it.
        told.note_proxy("me", &Secret::new("abc"));
        assert_eq!(shown(&told, "502 abc"), "the proxy (abc.test): ");
        assert_eq!(
            shown(&told, "502 abcd ef"),
            "the proxy (abc.test): ",
            "one that is found does not show the other"
        );
        assert_eq!(shown(&told, "refused"), "the proxy (abc.test): refused");
    }
}
