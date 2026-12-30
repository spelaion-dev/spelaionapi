//! What the person is asked while the way to a server is opened: whether an SSH server is the one
//! they mean, and what only they know. The transport asks (`route`), a state of the send says so
//! (`lifecycle`), and their answer comes back by the number of the question.

use std::fmt;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use spelaion_files::Secret;
use tokio::sync::oneshot;

/// What is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteQuestion {
    /// No file says what the key of this hop is. A yes keeps it in the person's `known_hosts`.
    UnknownHost {
        /// From 1.
        hop: usize,
        host: String,
        port: u16,
        algorithm: String,
        /// `SHA256:…`, as OpenSSH shows it.
        fingerprint: String,
    },
    /// Of the file of a private key.
    Passphrase {
        hop: usize,
        file: PathBuf,
        /// The one before did not open it.
        again: bool,
        can_be_kept: bool,
    },
    Password {
        hop: usize,
        user: String,
        host: String,
        can_be_kept: bool,
    },
    ProxyPassword {
        user: String,
        host: String,
        can_be_kept: bool,
    },
    /// What the server of a hop asks in its own words, as a code of one use.
    Challenge {
        hop: usize,
        host: String,
        instructions: Said,
        prompt: Said,
        /// Whether what is typed can be seen.
        echo: bool,
    },
}

/// What a server wrote, to be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Text(String),
    /// It may have a password that is too short to be taken out of it.
    Hidden,
}

/// A question, with the number that its answer has to have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub number: u32,
    pub question: RouteQuestion,
}

/// What the person says.
#[derive(Debug, Clone)]
pub enum RouteAnswer {
    /// To `UnknownHost`: it is that one.
    Yes,
    /// To any other.
    Text {
        secret: Secret,
        /// Whether it goes to the keychain, once it is known to be right. Only one that can be
        /// kept does.
        keep: bool,
    },
    /// Nothing is sent.
    No,
}

impl RouteQuestion {
    fn takes(&self, answer: &RouteAnswer) -> bool {
        match (self, answer) {
            (_, RouteAnswer::No) | (Self::UnknownHost { .. }, RouteAnswer::Yes) => true,
            (Self::UnknownHost { .. }, RouteAnswer::Text { .. }) => false,
            (
                Self::Passphrase { .. }
                | Self::Password { .. }
                | Self::ProxyPassword { .. }
                | Self::Challenge { .. },
                answer,
            ) => matches!(answer, RouteAnswer::Text { .. }),
        }
    }
}

/// The question of a send that waits for its answer.
#[derive(Default)]
pub(super) struct Waiting {
    last: Mutex<Last>,
}

#[derive(Default)]
struct Last {
    number: u32,
    /// The send is over: nothing more is asked, and no answer is taken.
    is_closed: bool,
    asked: Option<(RouteQuestion, oneshot::Sender<RouteAnswer>)>,
}

impl fmt::Debug for Waiting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Waiting")
    }
}

impl Waiting {
    pub fn ask(&self, question: RouteQuestion, answer: oneshot::Sender<RouteAnswer>) -> Asked {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        last.number += 1;
        // One let go is a no.
        last.asked = (!last.is_closed).then(|| (question.clone(), answer));
        Asked {
            number: last.number,
            question,
        }
    }

    /// The send is over. What waits for an answer may be in a task of its own, which goes on until
    /// it has a no.
    pub fn close(&self) {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        last.is_closed = true;
        last.asked = None;
    }

    /// An answer that is not to the question that waits changes nothing: a yes to one host is
    /// never a yes to the next.
    pub fn answer(&self, number: u32, answer: RouteAnswer) -> bool {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if last.number != number {
            return false;
        }
        match last.asked.take() {
            Some((question, waits)) if question.takes(&answer) => waits.send(answer).is_ok(),
            other => {
                last.asked = other;
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> RouteQuestion {
        RouteQuestion::UnknownHost {
            hop: 1,
            host: "bastion".into(),
            port: 22,
            algorithm: "ssh-ed25519".into(),
            fingerprint: "SHA256:a".into(),
        }
    }

    #[test]
    fn an_answer_is_only_for_the_question_that_waits() {
        let waiting = Waiting::default();
        let (send, mut first) = oneshot::channel();
        assert!(!waiting.answer(0, RouteAnswer::Yes), "nothing is asked");
        let one = waiting.ask(host(), send);
        let text = || RouteAnswer::Text {
            secret: Secret::new("x"),
            keep: false,
        };
        assert!(!waiting.answer(one.number, text()), "it is not a yes");
        assert!(first.try_recv().is_err());
        assert!(waiting.answer(one.number, RouteAnswer::Yes));
        assert!(matches!(first.try_recv(), Ok(RouteAnswer::Yes)));
        assert!(!waiting.answer(one.number, RouteAnswer::Yes), "only once");

        let (send, mut second) = oneshot::channel();
        let two = waiting.ask(host(), send);
        assert!(!waiting.answer(one.number, RouteAnswer::Yes));
        assert!(second.try_recv().is_err());
        assert!(waiting.answer(two.number, RouteAnswer::No));
    }

    #[test]
    fn what_is_closed_takes_no_answer_and_asks_no_more() {
        let waiting = Waiting::default();
        for _ in 0..2 {
            let (send, mut answer) = oneshot::channel();
            let asked = waiting.ask(host(), send);
            waiting.close();
            assert!(!waiting.answer(asked.number, RouteAnswer::Yes));
            assert_eq!(
                answer.try_recv().unwrap_err(),
                oneshot::error::TryRecvError::Closed
            );
        }
    }
}
