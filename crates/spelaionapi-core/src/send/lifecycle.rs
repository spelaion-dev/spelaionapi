//! The states of a send, and the only place that changes them. Each change also ends one of its
//! parts and starts the next: that is how every part has its time.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::{oneshot, watch};

use super::error::{Arrival, SendError, SendProblem};
use super::receive::{Answer, Cut, Head};
use super::redirects::{Hop, NotFollowed};
use super::route_questions::{Asked, RouteAnswer, RouteQuestion, Waiting};
use super::way::Way;
use crate::body::Events;

/// How often a download says how much has arrived.
pub(super) const PROGRESS: Duration = Duration::from_millis(100);

/// How long it takes to find the person's proxy for its time to be told.
const NOTICED: Duration = Duration::from_millis(100);

/// Where a send is. It only moves forward, and the last three are its end.
#[derive(Debug, Clone)]
pub enum SendState {
    /// Taken, with nothing asked of the network yet.
    Preparing,
    /// Opening a connection. A send by a connection already open skips it.
    Connecting {
        phase: ConnectPhase,
    },
    /// Opening the way to the server, which waits for the person: `Sending::answer`.
    Asking(Arc<Asked>),
    /// The request is going, or gone, and nothing has come back.
    Waiting,
    Downloading {
        head: Arc<Head>,
        /// Bytes of the body so far, as they came.
        received: u64,
        /// The events that have come, to be read while the rest comes. `None`: the answer is not a
        /// stream.
        events: Option<Events>,
    },
    /// Also a stream that was cut or that the person stopped: it has what had come.
    Done(Arc<Answer>),
    Failed(Arc<Failure>),
    Cancelled,
}

/// A send that failed, and how long each part took until then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub error: SendError,
    /// The part that failed has its time too.
    pub timings: Timings,
    /// The answers that were followed before: it is what the last one pointed to that failed.
    pub hops: Vec<Hop>,
    /// Which way it was going. `None`: it was not known yet.
    pub way: Option<Way>,
}

/// A part of opening a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectPhase {
    Route,
    Dns,
    Tcp,
    Tls,
}

/// A part of a send (ADR-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    /// Going through the proxy and the SSH hops of a network profile, or finding the person's
    /// proxy and going through it.
    Route,
    /// Looking up the host's addresses.
    Dns,
    Tcp,
    Tls,
    /// Until the body's last piece is handed over.
    Upload,
    /// Until the answer's status and headers.
    Wait,
    /// Until its body ends.
    Download,
}

impl From<ConnectPhase> for Phase {
    fn from(phase: ConnectPhase) -> Self {
        match phase {
            ConnectPhase::Route => Self::Route,
            ConnectPhase::Dns => Self::Dns,
            ConnectPhase::Tcp => Self::Tcp,
            ConnectPhase::Tls => Self::Tls,
        }
    }
}

/// How long each part took. `None`: that part did not happen. An address in numbers has no DNS,
/// and a connection already open has only the last three.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timings {
    /// Without what the person took to answer.
    #[serde(default)]
    pub route: Option<Duration>,
    pub dns: Option<Duration>,
    pub tcp: Option<Duration>,
    pub tls: Option<Duration>,
    pub upload: Option<Duration>,
    pub wait: Option<Duration>,
    pub download: Option<Duration>,
}

impl Timings {
    fn of(&mut self, phase: Phase) -> &mut Option<Duration> {
        match phase {
            Phase::Route => &mut self.route,
            Phase::Dns => &mut self.dns,
            Phase::Tcp => &mut self.tcp,
            Phase::Tls => &mut self.tls,
            Phase::Upload => &mut self.upload,
            Phase::Wait => &mut self.wait,
            Phase::Download => &mut self.download,
        }
    }

    /// The parts that happened, in order.
    pub fn parts(&self) -> Vec<(Phase, Duration)> {
        let Self {
            route,
            dns,
            tcp,
            tls,
            upload,
            wait,
            download,
        } = *self;
        [
            (Phase::Route, route),
            (Phase::Dns, dns),
            (Phase::Tcp, tcp),
            (Phase::Tls, tls),
            (Phase::Upload, upload),
            (Phase::Wait, wait),
            (Phase::Download, download),
        ]
        .into_iter()
        .filter_map(|(phase, time)| Some((phase, time?)))
        .collect()
    }

    pub fn total(&self) -> Duration {
        self.parts().into_iter().map(|(_, time)| time).sum()
    }

    /// With the requests that were followed before.
    pub fn total_after(&self, hops: &[Hop]) -> Duration {
        self.total() + hops.iter().map(|hop| hop.timings.total()).sum::<Duration>()
    }
}

impl SendState {
    /// Whether nothing more will happen.
    pub fn is_final(&self) -> bool {
        match self {
            Self::Preparing
            | Self::Connecting { .. }
            | Self::Asking(_)
            | Self::Waiting
            | Self::Downloading { .. } => false,
            Self::Done(_) | Self::Failed(_) | Self::Cancelled => true,
        }
    }

    /// Every transition there is.
    fn may_become(&self, next: &Self) -> bool {
        match (self, next) {
            (Self::Done(_) | Self::Failed(_) | Self::Cancelled, _) | (_, Self::Preparing) => false,
            (_, Self::Failed(_) | Self::Cancelled) => true,
            (Self::Preparing, Self::Connecting { .. } | Self::Waiting) => true,
            (Self::Connecting { phase: from }, Self::Connecting { phase: to }) => from != to,
            (Self::Connecting { .. }, Self::Waiting | Self::Asking(_)) => true,
            (Self::Asking(_), Self::Connecting { .. }) => true,
            // A connection already open turned out to be closed, and gave the request back with
            // nothing of it written: another is opened.
            (Self::Waiting, Self::Connecting { .. }) => true,
            (Self::Waiting | Self::Downloading { .. }, Self::Downloading { .. }) => true,
            (Self::Downloading { .. }, Self::Done(_)) => true,
            (Self::Waiting | Self::Downloading { .. }, Self::Waiting)
            | (
                Self::Preparing | Self::Connecting { .. },
                Self::Downloading { .. } | Self::Done(_),
            )
            | (
                Self::Asking(_),
                Self::Asking(_) | Self::Waiting | Self::Downloading { .. } | Self::Done(_),
            )
            | (Self::Preparing | Self::Waiting | Self::Downloading { .. }, Self::Asking(_))
            | (Self::Waiting, Self::Done(_))
            | (Self::Downloading { .. }, Self::Connecting { .. }) => false,
        }
    }
}

/// The part under way and the times of the ones before it.
#[derive(Default)]
struct Clock {
    now: Option<(Phase, Instant)>,
    timings: Timings,
    /// When the download last said how much had arrived.
    told: Option<Instant>,
    /// The requests before this one, each with its own times.
    hops: Vec<Hop>,
    /// Since when the person is asked something.
    asked: Option<Instant>,
    /// How long they took with the ones before.
    answering: Duration,
    /// The answer that is coming, if it is a stream: whatever ends it, what came is kept.
    stream: Option<Stream>,
    /// Which way the request goes, once it is known.
    way: Option<Way>,
}

/// An answer that comes one event at a time.
pub(super) struct Stream {
    pub head: Arc<Head>,
    pub events: Events,
    pub not_followed: Option<NotFollowed>,
    /// Bytes of the body so far, as they came.
    pub received: u64,
}

impl Stream {
    fn state(&self) -> SendState {
        SendState::Downloading {
            head: self.head.clone(),
            received: self.received,
            events: Some(self.events.clone()),
        }
    }
}

impl Clock {
    /// Starts to count again, for another connection or another request.
    fn restart(&mut self) {
        let hops = std::mem::take(&mut self.hops);
        *self = Self {
            hops,
            answering: self.answering,
            way: self.way.take(),
            ..Self::default()
        };
    }

    /// Ends the part under way at `at`.
    fn stop(&mut self, at: Instant) {
        self.answered(at);
        if let Some((phase, since)) = self.now.take() {
            // A way that was looked for and then opened is one part.
            let time = self.timings.of(phase);
            *time = Some(time.unwrap_or_default() + at.saturating_duration_since(since));
        }
    }

    /// The person was not asked anything any more at `at`: what they took is of no part.
    fn answered(&mut self, at: Instant) {
        if let Some(asked) = self.asked.take() {
            let took = at.saturating_duration_since(asked);
            self.answering += took;
            if let Some((_, since)) = &mut self.now {
                *since += took;
            }
        }
    }

    fn start(&mut self, phase: Phase, at: Instant) {
        self.stop(at);
        self.now = Some((phase, at));
    }
}

/// The send's own hold of its state. Dropped before the end, which only a panic does, it leaves
/// the send failed: nobody waits for ever.
pub(super) struct Lifecycle {
    clock: Mutex<Clock>,
    states: watch::Sender<SendState>,
    waiting: Arc<Waiting>,
}

impl Lifecycle {
    pub fn new() -> (Self, watch::Receiver<SendState>) {
        let (states, seen) = watch::channel(SendState::Preparing);
        let lifecycle = Self {
            clock: Mutex::default(),
            states,
            waiting: Arc::default(),
        };
        (lifecycle, seen)
    }

    /// Where the person's answers come by.
    pub fn waiting(&self) -> Arc<Waiting> {
        self.waiting.clone()
    }

    /// Asks the person, and waits for what they say. With a no the send is over, and with nobody
    /// to answer it is a no.
    pub async fn ask(&self, question: RouteQuestion) -> RouteAnswer {
        let (answer, answered) = oneshot::channel();
        let asked = self.waiting.ask(question, answer);
        self.clock().asked = Some(Instant::now());
        self.go(SendState::Asking(Arc::new(asked)));
        let answer = answered.await.unwrap_or(RouteAnswer::No);
        self.clock().answered(Instant::now());
        match answer {
            RouteAnswer::No => self.cancelled(),
            RouteAnswer::Yes | RouteAnswer::Text { .. } => {
                self.go(SendState::Connecting {
                    phase: ConnectPhase::Route,
                });
            }
        }
        answer
    }

    /// How long the person has taken to answer until now.
    pub fn answering(&self) -> Duration {
        self.clock().answering
    }

    /// Waits until `at`, later by as long as the person takes to answer from when it was set:
    /// they had taken `before` then.
    pub async fn passes(&self, at: tokio::time::Instant, before: Duration) {
        let mut states = self.states.subscribe();
        loop {
            let (is_asking, took) = {
                let clock = self.clock();
                (clock.asked.is_some(), clock.answering)
            };
            if is_asking {
                // The sender is here: it does not end before this does.
                let _ = states.changed().await;
                continue;
            }
            // Further than time can be counted: never.
            let Some(until) = at.checked_add(took.saturating_sub(before)) else {
                return std::future::pending().await;
            };
            if until <= tokio::time::Instant::now() {
                return;
            }
            tokio::select! {
                () = tokio::time::sleep_until(until) => {}
                _ = states.changed() => {}
            }
        }
    }

    fn clock(&self) -> MutexGuard<'_, Clock> {
        self.clock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn go(&self, next: SendState) {
        self.states.send_if_modified(|now| {
            let goes = now.may_become(&next);
            if goes {
                *now = next;
            }
            goes
        });
    }

    /// The part under way. Preparing waits for nothing, so nothing fails there: before the first
    /// part, it is that one.
    pub fn phase(&self) -> Phase {
        self.clock().now.map_or(Phase::Dns, |(phase, _)| phase)
    }

    /// Which way the request goes. `None`: it is not known yet.
    pub fn goes(&self, way: Option<Way>) {
        self.clock().way = way;
    }

    /// The person's proxy was looked for. When it took no time to speak of, it is no part of the
    /// send: a connection already open has none, and what goes directly goes through nothing.
    pub fn looked(&self) {
        let mut clock = self.clock();
        clock.stop(Instant::now());
        if clock.timings.route.is_some_and(|took| took < NOTICED) {
            clock.timings.route = None;
        }
    }

    pub fn connecting(&self, phase: ConnectPhase) {
        {
            let mut clock = self.clock();
            // A request given back unwritten starts again: what it took is not a part of it.
            if matches!(clock.now, Some((Phase::Upload | Phase::Wait, _))) {
                clock.restart();
            }
            clock.start(phase.into(), Instant::now());
        }
        self.go(SendState::Connecting { phase });
    }

    pub fn sending(&self) {
        self.clock().start(Phase::Upload, Instant::now());
        self.go(SendState::Waiting);
    }

    /// The last piece of the request was handed over at `at`.
    pub fn sent(&self, at: Instant) {
        self.clock().start(Phase::Wait, at);
    }

    pub fn answered(&self, head: Arc<Head>) {
        self.clock().start(Phase::Download, Instant::now());
        self.go(SendState::Downloading {
            head,
            received: 0,
            events: None,
        });
    }

    /// The same for one that is a stream.
    pub fn streams(&self, stream: Stream) {
        let state = stream.state();
        {
            let mut clock = self.clock();
            clock.start(Phase::Download, Instant::now());
            clock.stream = Some(stream);
        }
        self.go(state);
    }

    /// So much of the stream has arrived. Nobody is told until `shows`.
    pub fn arrived(&self, received: u64) {
        if let Some(stream) = &mut self.clock().stream {
            stream.received = received;
        }
    }

    /// Tells what has come of the stream until now.
    pub fn shows(&self) {
        let state = self.clock().stream.as_ref().map(Stream::state);
        if let Some(state) = state {
            self.go(state);
        }
    }

    /// The stream ended, by itself or by `cut`. `false`: the answer was not one.
    pub fn stream_ended(&self, cut: Option<Cut>) -> bool {
        let Some(stream) = self.clock().stream.take() else {
            return false;
        };
        // What was still being read does not change it any more.
        stream.events.close();
        self.done(|timings, hops| {
            let body = stream.events.raw();
            Answer::new(stream.head, body, stream.received, timings)
                .after(hops, stream.not_followed)
                .of_stream(stream.events, cut)
        });
        true
    }

    pub fn received(&self, head: &Arc<Head>, received: u64) {
        {
            let now = Instant::now();
            let mut clock = self.clock();
            if clock.told.is_some_and(|told| now - told < PROGRESS) {
                return;
            }
            clock.told = Some(now);
        }
        self.go(SendState::Downloading {
            head: head.clone(),
            received,
            events: None,
        });
    }

    fn stopped(&self) -> (Timings, Vec<Hop>, Option<Way>) {
        let mut clock = self.clock();
        clock.stop(Instant::now());
        (clock.timings, clock.hops.clone(), clock.way.clone())
    }

    /// The answer points somewhere else, and another request goes there: `hop` is made with the
    /// times of the one that it answers. From outside, the send still waits.
    pub fn followed(&self, hop: impl FnOnce(Timings) -> Hop) {
        let mut clock = self.clock();
        clock.stop(Instant::now());
        let hop = hop(clock.timings);
        clock.hops.push(hop);
        clock.restart();
    }

    /// The whole answer is here: `answer` is made with the times of every part, and with what
    /// was followed until it.
    pub fn done(&self, answer: impl FnOnce(Timings, Vec<Hop>) -> Answer) {
        let (timings, hops, way) = self.stopped();
        let answer = answer(timings, hops).by(way);
        self.go(SendState::Done(Arc::new(answer)));
    }

    /// One whose answer is a stream has what had come: nothing is asked for again.
    pub fn failed(&self, mut error: SendError) {
        self.waiting.close();
        if self.stream_ended(Some(Cut::Failed(error.clone()))) {
            return;
        }
        let (timings, hops, way) = self.stopped();
        // The first server had answered, though this one was not reached.
        if !hops.is_empty() && error.arrival == Arrival::No {
            error.arrival = Arrival::Yes;
        }
        self.go(SendState::Failed(Arc::new(Failure {
            error,
            timings,
            hops,
            way,
        })));
    }

    pub fn cancelled(&self) {
        self.waiting.close();
        if !self.stream_ended(Some(Cut::Stopped)) {
            self.go(SendState::Cancelled);
        }
    }
}

impl Drop for Lifecycle {
    fn drop(&mut self) {
        if !self.states.borrow().is_final() {
            let phase = self.phase();
            self.failed(SendError::new(phase, SendProblem::Internal));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head() -> Arc<Head> {
        Arc::new(Head {
            status: 200,
            reason: String::new(),
            version: super::super::HttpVersion::Http1_1,
            headers: Vec::new(),
        })
    }

    #[test]
    fn nothing_follows_the_end() {
        let (lifecycle, states) = Lifecycle::new();
        lifecycle.connecting(ConnectPhase::Dns);
        lifecycle.cancelled();
        // A connection that was being opened says so late, and is not heard.
        lifecycle.connecting(ConnectPhase::Tls);
        lifecycle.sending();
        lifecycle.answered(head());
        lifecycle.failed(SendError::new(Phase::Wait, SendProblem::Internal));
        assert!(matches!(*states.borrow(), SendState::Cancelled));
    }

    #[test]
    fn a_send_that_is_let_go_ends_as_failed() {
        let (lifecycle, states) = Lifecycle::new();
        lifecycle.connecting(ConnectPhase::Dns);
        lifecycle.sending();
        drop(lifecycle);
        let SendState::Failed(failure) = states.borrow().clone() else {
            panic!("{:?}", states.borrow());
        };
        assert_eq!(
            failure.error,
            SendError::new(Phase::Upload, SendProblem::Internal)
        );
    }

    #[test]
    fn a_request_given_back_starts_its_times_again() {
        let (lifecycle, states) = Lifecycle::new();
        lifecycle.sending();
        lifecycle.connecting(ConnectPhase::Tcp);
        assert!(matches!(
            *states.borrow(),
            SendState::Connecting {
                phase: ConnectPhase::Tcp
            }
        ));
        lifecycle.failed(SendError::new(Phase::Tcp, SendProblem::Internal));
        let SendState::Failed(failure) = states.borrow().clone() else {
            panic!("{:?}", states.borrow());
        };
        assert!(failure.timings.tcp.is_some() && failure.timings.upload.is_none());
    }
}
