//! The tokens that there are, each for what it was asked for with and for its environment. They
//! are only in memory: they are gone when the app closes.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use hyper::header::HeaderValue;
use spelaion_files::Secret;
use tokio::sync::Semaphore;

use super::needed::NeededToken;
use super::problem::TokenProblem;

/// How long before its end a token is not used any more: the request takes a while to arrive.
const BEFORE_ITS_END: Duration = Duration::from_secs(10);

/// How many there are at most. The oldest that nobody uses goes first.
const MOST: usize = 200;

/// What a server of tokens gave. It has no `Debug`.
pub(super) struct Given {
    pub access: Secret,
    /// What renews it.
    pub refresh: Option<Secret>,
    /// `None`: it does not say.
    pub lasts: Option<Duration>,
    /// Whether another one was renewed for it, and no server has taken it yet.
    pub is_renewed: bool,
}

impl Given {
    /// It was given for `before`, which goes on renewing when the server gave no other (RFC
    /// 6749, 6).
    pub fn renewed(self, before: Secret) -> Self {
        Self {
            refresh: self.refresh.or(Some(before)),
            is_renewed: true,
            ..self
        }
    }
}

/// What there is of a token.
#[derive(Default)]
enum Kept {
    #[default]
    Nothing,
    Token {
        given: Given,
        /// `None`: until a server refuses it.
        until: Option<SystemTime>,
    },
    /// A server refused the token, and this gets another.
    Refresh(Secret),
}

/// Where the token of what was asked for with the same is.
pub(super) struct Place {
    /// Whoever has it is the one that asks for the token.
    pub turn: Arc<Semaphore>,
    kept: Mutex<Kept>,
    failure: Mutex<Failure>,
}

/// The last time that there was no token.
#[derive(Default)]
struct Failure {
    /// How many there have been.
    number: u64,
    problem: Option<TokenProblem>,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            turn: Arc::new(Semaphore::new(1)),
            kept: Mutex::default(),
            failure: Mutex::default(),
        }
    }
}

impl Place {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The token that a request can go with.
    pub fn access(&self, now: SystemTime) -> Option<Secret> {
        match &*self.kept() {
            Kept::Token { given, until } => {
                let is_over = until.is_some_and(|until| until <= now);
                (!is_over).then(|| given.access.clone())
            }
            Kept::Nothing | Kept::Refresh(_) => None,
        }
    }

    /// What gets another one without asking the person.
    pub fn refresh(&self) -> Option<Secret> {
        match &*self.kept() {
            Kept::Token { given, .. } => given.refresh.clone(),
            Kept::Refresh(refresh) => Some(refresh.clone()),
            Kept::Nothing => None,
        }
    }

    pub fn keep(&self, given: Given, now: SystemTime) {
        let lasts = given.lasts;
        let until = lasts.and_then(|lasts| now.checked_add(lasts.saturating_sub(BEFORE_ITS_END)));
        *self.kept() = Kept::Token { given, until };
    }

    fn failure(&self) -> MutexGuard<'_, Failure> {
        self.failure.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How many times there was no token.
    pub fn failures(&self) -> u64 {
        self.failure().number
    }

    /// There is no token, for whoever waits for it too. Not when nobody answered, which may be by
    /// the limits of one send: each of them asks then.
    pub fn fail(&self, problem: &TokenProblem) {
        if !matches!(problem, TokenProblem::NotAsked(_)) {
            let mut failure = self.failure();
            failure.number += 1;
            failure.problem = Some(problem.clone());
        }
    }

    /// Why there was none since there had been `before` failures.
    pub fn failed_since(&self, before: u64) -> Option<TokenProblem> {
        let failure = self.failure();
        let problem = (failure.number != before).then_some(failure.problem.as_ref());
        problem.flatten().cloned()
    }

    pub fn forget(&self) {
        *self.kept() = Kept::Nothing;
    }

    /// Whether a server took the token `sent`, as the `Authorization` had it. It says nothing of
    /// a newer one. When one that was just renewed is not taken either, renewing is of no use:
    /// the next send starts again, and the person can say that they are somebody else.
    fn answered(&self, sent: &HeaderValue, is_taken: bool) {
        let mut kept = self.kept();
        if let Kept::Token { given, .. } = &mut *kept
            && sent.as_bytes() == format!("Bearer {}", given.access.expose()).as_bytes()
        {
            if is_taken {
                given.is_renewed = false;
            } else {
                let refresh = given.refresh.take().filter(|_| !given.is_renewed);
                *kept = refresh.map_or(Kept::Nothing, Kept::Refresh);
            }
        }
    }
}

struct Key {
    environment: Option<String>,
    needed: NeededToken,
}

impl Key {
    fn is(&self, environment: &Option<String>, needed: &NeededToken) -> bool {
        self.environment == *environment && self.needed == *needed
    }
}

#[derive(Default)]
pub(in crate::send) struct Tokens {
    places: Mutex<Vec<(Key, Arc<Place>)>>,
}

impl Tokens {
    fn places(&self) -> MutexGuard<'_, Vec<(Key, Arc<Place>)>> {
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn place(&self, environment: &Option<String>, needed: &NeededToken) -> Arc<Place> {
        let mut places = self.places();
        if let Some((_, place)) = places.iter().find(|(key, _)| key.is(environment, needed)) {
            return place.clone();
        }
        if places.len() >= MOST
            && let Some(oldest) = places
                .iter()
                .position(|(_, place)| Arc::strong_count(place) == 1)
        {
            places.remove(oldest);
        }
        let place = Arc::new(Place::default());
        let key = Key {
            environment: environment.clone(),
            needed: needed.clone(),
        };
        places.push((key, place.clone()));
        place
    }

    /// The server that a request goes to answered to the token that it went with, `sent`, with
    /// this status. After a 401 the next send asks for another.
    pub fn answered(
        &self,
        environment: &Option<String>,
        needed: &NeededToken,
        sent: Option<&HeaderValue>,
        status: u16,
    ) {
        let place = {
            let places = self.places();
            let found = places.iter().find(|(key, _)| key.is(environment, needed));
            found.map(|(_, place)| place.clone())
        };
        if let (Some(place), Some(sent)) = (place, sent) {
            place.answered(sent, status != 401);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(access: &str, refresh: Option<&str>, lasts: Option<u64>) -> Given {
        Given {
            access: Secret::new(access),
            refresh: refresh.map(Secret::new),
            lasts: lasts.map(Duration::from_secs),
            is_renewed: false,
        }
    }

    fn sent(token: &str) -> HeaderValue {
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap()
    }

    #[test]
    fn a_token_is_used_until_a_moment_before_its_end() {
        let start = SystemTime::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let place = Place::default();
        assert!(place.access(start).is_none());
        place.keep(given("a", None, Some(60)), start);
        assert_eq!(place.access(after(49)), Some(Secret::new("a")));
        assert!(place.access(after(50)).is_none());
        assert!(place.refresh().is_none());
        // One that is over at once, and one that does not say.
        place.keep(given("b", Some("r"), Some(3)), start);
        assert!(place.access(start).is_none());
        assert_eq!(place.refresh(), Some(Secret::new("r")));
        place.keep(given("c", None, None), start);
        assert!(place.access(after(1_000_000)).is_some());
    }

    #[test]
    fn one_that_a_server_refuses_is_not_used_again() {
        let now = SystemTime::now();
        let place = Place::default();
        place.keep(given("a", Some("r"), None), now);
        // Another send had gone with an older one.
        place.answered(&sent("older"), false);
        assert!(place.access(now).is_some());
        place.answered(&sent("a"), false);
        assert!(place.access(now).is_none());
        assert_eq!(place.refresh(), Some(Secret::new("r")));
        // Renewing does not help: the person is asked again.
        place.keep(given("b", None, None).renewed(Secret::new("r")), now);
        assert_eq!(place.refresh(), Some(Secret::new("r")));
        place.answered(&sent("b"), false);
        assert!(place.access(now).is_none() && place.refresh().is_none());
        // It had helped, and the server says no later: it can help again.
        place.keep(given("c", None, None).renewed(Secret::new("r")), now);
        place.answered(&sent("c"), true);
        assert!(place.access(now).is_some());
        place.answered(&sent("c"), false);
        assert!(place.access(now).is_none());
        assert_eq!(place.refresh(), Some(Secret::new("r")));
    }
}
