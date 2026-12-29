//! What a send does with the captures of its request, once the whole answer is here.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use spelaion_files::Secret;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout_at};

use super::captured_secrets::{CapturedNow, Captures, Place, ToKeep, may_be_shown};
use super::{NotTaken, ToTake};
use crate::body::Body;
use crate::collections::{NamedCapture, RequestProblem, is_variable_name};
use crate::paths::Stop;
use crate::send::{DraftProblem, Head};

/// How long all the captures of a request may take. The answer is shown after them.
const LONGEST: Duration = Duration::from_secs(10);

/// What became of one of the captures of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureResult {
    /// The variable's.
    pub name: String,
    pub took: Result<ShownValue, NotTaken>,
}

/// A value that was taken, as it can be shown. `Debug` says only whether it can.
#[derive(Clone, PartialEq, Eq)]
pub struct ShownValue {
    /// `None`: it is a secret, or it may be one.
    pub text: Option<String>,
    /// How many there were: this is the first.
    pub found: usize,
}

impl fmt::Debug for ShownValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShownValue")
            .field("is_shown", &self.text.is_some())
            .field("found", &self.found)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
struct Wanted {
    name: String,
    to_take: ToTake,
    is_secret: bool,
}

/// What a send has to take of its answer, and where it is kept.
#[derive(Clone)]
pub struct Capturing {
    wanted: Vec<Wanted>,
    captures: Captures,
    place: Place,
    /// How many times what it is kept with had been cleared when the send was prepared.
    cleared: u32,
    now: CapturedNow,
}

impl fmt::Debug for Capturing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Capturing").finish_non_exhaustive()
    }
}

/// Stops what is looked for when nobody waits for it.
struct StopsOnDrop(Stop);

impl Drop for StopsOnDrop {
    fn drop(&mut self) {
        self.0.stop();
    }
}

impl Capturing {
    /// `None`: it takes nothing. `is_secret` says of which variables what it takes is a secret,
    /// whatever its capture says.
    pub(crate) fn new(
        all: &[NamedCapture],
        captures: &Captures,
        place: Place,
        is_secret: impl Fn(&str) -> bool,
    ) -> Result<Option<Self>, DraftProblem> {
        let mut wanted = Vec::new();
        let mut names = BTreeSet::new();
        for NamedCapture { name, says } in all {
            let wrong = |problem| DraftProblem::Capture {
                name: name.clone(),
                problem,
            };
            if !is_variable_name(name) {
                return Err(wrong(RequestProblem::NotVariableName));
            }
            if !names.insert(name) {
                return Err(DraftProblem::CapturedTwice { name: name.clone() });
            }
            wanted.push(Wanted {
                name: name.clone(),
                to_take: ToTake::read(says).map_err(|(_, problem)| wrong(problem))?,
                is_secret: says.secret || is_secret(name),
            });
        }
        Ok((!wanted.is_empty()).then(|| Self {
            wanted,
            captures: captures.clone(),
            cleared: captures.times_cleared(&place.environment),
            place,
            now: CapturedNow::default(),
        }))
    }

    pub(crate) fn now(&self) -> CapturedNow {
        self.now.clone()
    }

    /// Takes them of an answer and keeps them, each with what it took or with why it took
    /// nothing. Dropped before its end, it keeps none.
    pub(crate) async fn take(self, head: &Arc<Head>, body: &Body) -> Vec<CaptureResult> {
        self.take_until(head, body, Instant::now() + LONGEST).await
    }

    async fn take_until(self, head: &Arc<Head>, body: &Body, until: Instant) -> Vec<CaptureResult> {
        let stop = StopsOnDrop(Stop::default());
        let (tell, mut told) = mpsc::unbounded_channel();
        let all: Vec<ToTake> = self.wanted.iter().map(|one| one.to_take.clone()).collect();
        let (head, body, stopped) = (head.clone(), body.clone(), stop.0.clone());
        // An expression that is being looked for does not stop: it ends on its own, and nobody
        // waits for it.
        tokio::task::spawn_blocking(move || {
            for one in all {
                if stopped.is_stopped() || tell.send(one.take(&head, &body, &stopped)).is_err() {
                    return;
                }
            }
        });
        let mut taken = Vec::new();
        while Instant::now() < until
            && let Ok(Some(took)) = timeout_at(until, told.recv()).await
        {
            taken.push(took);
        }
        drop(stop);

        // Nothing waits from here on: all of it is kept, or none.
        let taken = taken.into_iter().map(Some).chain(std::iter::repeat(None));
        let mut to_keep = Vec::new();
        let mut results = Vec::new();
        for (one, took) in self.wanted.into_iter().zip(taken) {
            let took = took.unwrap_or(Err(NotTaken::Stopped));
            results.push(CaptureResult {
                name: one.name.clone(),
                took: took.as_ref().map_err(Clone::clone).map(|taken| {
                    let is_shown = !one.is_secret && may_be_shown(&one.name, taken.value());
                    ShownValue {
                        text: is_shown.then(|| taken.value().to_owned()),
                        found: taken.found,
                    }
                }),
            });
            to_keep.push(ToKeep {
                name: one.name,
                took: took.map(|taken| Secret::new(taken.value())),
                is_secret: one.is_secret,
            });
        }
        self.now.note(&to_keep);
        self.captures.keep(&self.place, self.cleared, to_keep);
        results
    }
}

#[cfg(test)]
mod tests {
    use super::super::captured_secrets::Whose;
    use super::*;
    use crate::collections::{Capture, CaptureFrom};
    use crate::send::HttpVersion;

    fn capturing(captures: &Captures, names: &[&str]) -> Capturing {
        let place = Place {
            environment: None,
            is_teams: false,
            whose: Whose::Person,
        };
        let status = |name: &&str| NamedCapture {
            name: (*name).to_owned(),
            says: Capture::new(CaptureFrom::Status),
        };
        let all: Vec<_> = names.iter().map(status).collect();
        Capturing::new(&all, captures, place, |_| false)
            .unwrap()
            .unwrap()
    }

    fn answer() -> (Arc<Head>, Body) {
        let head = Head {
            status: 200,
            reason: String::new(),
            version: HttpVersion::Http1_1,
            headers: Vec::new(),
        };
        (Arc::new(head), Body::of(b"").unwrap())
    }

    #[tokio::test]
    async fn what_takes_too_long_is_told_and_leaves_no_older_value() {
        let captures = Captures::default();
        let (head, body) = answer();
        let first = capturing(&captures, &["a", "b"]);
        let place = first.place.clone();
        let results = first.take(&head, &body).await;
        assert!(results.iter().all(|one| one.took.is_ok()), "{results:?}");
        assert!(captures.get(&place, "b").unwrap().took.is_ok());

        let again = capturing(&captures, &["a", "b"]);
        let results = again.take_until(&head, &body, Instant::now()).await;
        for one in &results {
            assert_eq!(one.took, Err(NotTaken::Stopped));
        }
        let kept = captures.get(&place, "b").unwrap();
        assert_eq!(kept.took.map(|_| ()), Err(NotTaken::Stopped));
    }

    /// A team's file does not take the place of the person's by having many.
    #[tokio::test]
    async fn the_ones_of_a_team_leave_the_persons() {
        let captures = Captures::default();
        let (head, body) = answer();
        let mine = capturing(&captures, &["mine"]);
        let place = mine.place.clone();
        mine.take(&head, &body).await;
        let names: Vec<String> = (0..1100).map(|n| format!("n{n:04}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut theirs = capturing(&captures, &names);
        theirs.place.whose = Whose::Team("team".into());
        theirs.take(&head, &body).await;
        assert!(captures.get(&place, "mine").is_some());
    }

    /// Requests make no more names than there is room for.
    #[tokio::test]
    async fn the_oldest_go_when_there_are_too_many() {
        let captures = Captures::default();
        let (head, body) = answer();
        let names: Vec<String> = (0..1100).map(|n| format!("n{n:04}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let all = capturing(&captures, &names);
        let place = all.place.clone();
        all.take(&head, &body).await;
        assert!(captures.get(&place, "n0099").is_none());
        assert!(captures.get(&place, "n0100").is_some());
        assert!(captures.get(&place, "n1099").is_some());
    }
}
