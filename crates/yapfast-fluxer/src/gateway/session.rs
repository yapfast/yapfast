//! One connection's life: Hello, heartbeats, the sequence the tracker has
//! applied, and what each way a line can end means.
//!
//! The rules that matter are about the sequence. A dispatch is not acknowledged
//! when it arrives, but when the tracker has applied it, so a resume replays
//! exactly what the account has not seen. The replay comes from a bounded
//! buffer of the frames since the last acknowledged one: an instance that is
//! gone for longer than that buffer asks for a fresh identify instead.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::codec::{Envelope, Opcode};
use super::commands::{Command, Identify, Resume};
use crate::error::Error;

/// Where a connection is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    /// The socket is open and Hello has not arrived.
    Connecting,
    /// Hello arrived and the connection is alive.
    Alive,
    /// The session is ready.
    Ready,
    /// The line dropped or the instance asked to reconnect: resuming.
    Reconnecting,
    /// The session is gone and the connection must identify again.
    Identifying,
    /// The instance refused the session; the account must sign in again.
    Ended,
    /// The person closed it, or the account was removed.
    Closed,
}

impl State {
    /// Whether the connection is up and may send commands.
    #[must_use]
    pub const fn is_alive(self) -> bool {
        matches!(self, Self::Alive | Self::Ready)
    }

    /// Whether the session can be resumed rather than identified again.
    #[must_use]
    pub const fn is_resumable(self) -> bool {
        matches!(self, Self::Ready | Self::Reconnecting)
    }
}

/// Why a connection ended, which decides what happens next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The socket closed or the network went away.
    Lost,
    /// The instance sent opcode 7.
    ReconnectAsked,
    /// The instance sent opcode 9 with `d`.
    InvalidSession {
        /// Whether the instance said the session may be resumed.
        resumable: bool,
    },
    /// The instance refused the token: only signing in again helps.
    AuthFailed(String),
    /// The protocol was broken, with what was wrong.
    Protocol(String),
    /// The person closed it, or the account was removed.
    Closed,
}

/// One connection's state, and what it knows across reconnects.
#[derive(Debug)]
pub struct Session {
    state: State,
    /// The session id, as `READY` gave it.
    session_id: Option<String>,
    /// The last sequence the tracker applied, which is what a resume names.
    acknowledged: Option<u64>,
    /// The last sequence seen, applied or not.
    received: Option<u64>,
    /// Frames after the acknowledged sequence, for a resume's replay.
    replay: VecDeque<(u64, Envelope)>,
    /// The interval Hello asked for.
    heartbeat_interval: Duration,
    /// When the next heartbeat is due.
    next_heartbeat: Option<Instant>,
    /// Whether the last heartbeat is still unanswered.
    awaiting_ack: bool,
    /// How many reconnects have been tried in a row.
    attempts: u32,
    /// Events kept for a replay.
    max_replay: usize,
    /// A command that has been built and not yet sent, kept so a failed send
    /// does not lose it.
    queued: VecDeque<Command>,
    /// The most commands that may wait.
    max_queued: usize,
}

impl Session {
    /// A session that has not connected yet.
    #[must_use]
    pub fn new(max_replay: usize, max_queued: usize) -> Self {
        Self {
            state: State::Connecting,
            session_id: None,
            acknowledged: None,
            received: None,
            replay: VecDeque::new(),
            heartbeat_interval: Duration::from_secs(41_250 / 1000),
            next_heartbeat: None,
            awaiting_ack: false,
            attempts: 0,
            max_replay,
            max_queued,
            queued: VecDeque::new(),
        }
    }

    /// Where the connection is.
    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// The session id, once `READY` gave one.
    #[must_use]
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    /// The sequence the tracker has applied.
    #[must_use]
    pub const fn acknowledged(&self) -> Option<u64> {
        self.acknowledged
    }

    /// The interval Hello asked for.
    #[must_use]
    pub const fn heartbeat_interval(&self) -> Duration {
        self.heartbeat_interval
    }

    /// When the next heartbeat is due.
    #[must_use]
    pub const fn next_heartbeat(&self) -> Option<Instant> {
        self.next_heartbeat
    }

    /// Whether a heartbeat is still unanswered.
    #[must_use]
    pub const fn is_awaiting_ack(&self) -> bool {
        self.awaiting_ack
    }

    /// Takes Hello, which starts the heartbeat clock.
    ///
    /// The first heartbeat is jittered into the interval, as the protocol asks,
    /// so many accounts on one instance do not beat together.
    pub fn hello(&mut self, interval_ms: u64, jitter: f64, now: Instant) -> Result<(), Error> {
        if !matches!(
            self.state,
            State::Connecting | State::Reconnecting | State::Identifying
        ) {
            return Err(Error::api("Hello came when no connection was opening"));
        }
        self.heartbeat_interval = Duration::from_millis(interval_ms.max(1));
        let first = self
            .heartbeat_interval
            .mul_f64(0.5 + jitter.clamp(0.0, 1.0) * 0.5);
        self.next_heartbeat = Some(now + first);
        self.awaiting_ack = false;
        self.state = State::Alive;
        Ok(())
    }

    /// Takes a heartbeat answer.
    pub fn heartbeat_ack(&mut self) {
        self.awaiting_ack = false;
    }

    /// Whether a heartbeat is due at `now`, and what to send if so.
    pub fn heartbeat_due(&mut self, now: Instant) -> Option<Command> {
        if !self.state.is_alive() {
            return None;
        }
        let due = self.next_heartbeat?;
        if now < due {
            return None;
        }
        // A missed answer is not waited on again: the connection is treated as
        // dead, which the caller sees through `has_missed_heartbeat`.
        self.next_heartbeat = Some(now + self.heartbeat_interval);
        self.awaiting_ack = true;
        Some(Command::Heartbeat {
            sequence: self.acknowledged,
        })
    }

    /// A dispatch the tracker has not applied yet.
    ///
    /// The sequence is kept for the replay and returned so the caller can apply
    /// the event; nothing is acknowledged until [`Session::applied`].
    pub fn dispatch(&mut self, sequence: u64, envelope: Envelope) -> Option<u64> {
        // A frame the account has already seen, or one out of order behind an
        // acknowledged sequence, is not applied twice.
        if self
            .acknowledged
            .is_some_and(|acknowledged| sequence <= acknowledged)
        {
            return None;
        }
        if let Some(received) = self.received
            && sequence <= received
        {
            return None;
        }
        self.received = Some(sequence);
        if self.replay.len() >= self.max_replay {
            self.replay.pop_front();
        }
        self.replay.push_back((sequence, envelope));
        Some(sequence)
    }

    /// Records that the tracker has applied `sequence`, which the next
    /// heartbeat and any resume will then name.
    pub fn applied(&mut self, sequence: u64) {
        self.acknowledged = Some(
            self.acknowledged
                .map_or(sequence, |current| current.max(sequence)),
        );
        while let Some((kept, _)) = self.replay.front() {
            if *kept <= sequence {
                self.replay.pop_front();
            } else {
                break;
            }
        }
    }

    /// The session is ready, from `READY` or `RESUMED`.
    pub fn ready(&mut self, session_id: Option<String>) -> Result<(), Error> {
        if !self.state.is_alive() && self.state != State::Identifying {
            return Err(Error::api("Ready came before Hello"));
        }
        if let Some(session_id) = session_id {
            self.session_id = Some(session_id);
        }
        self.attempts = 0;
        self.state = State::Ready;
        Ok(())
    }

    /// What to send on a connection that has just opened.
    ///
    /// A session that may be resumed resumes; one that may not identifies. The
    /// token is the caller's, since the session never holds a credential.
    pub fn opening_command(&self, token: &str, identify: &Identify) -> Command {
        match (&self.session_id, self.acknowledged) {
            (Some(session_id), _) if self.state != State::Identifying => Command::Resume(Resume {
                token: token.to_owned(),
                session_id: session_id.clone(),
                sequence: self.acknowledged,
            }),
            _ => Command::Identify(Identify {
                token: token.to_owned(),
                ..identify.clone()
            }),
        }
    }

    /// The frames a resume replays, in order, after the acknowledged sequence.
    #[must_use]
    pub fn replay(&self) -> Vec<(u64, Envelope)> {
        self.replay
            .iter()
            .filter(|(sequence, _)| Some(*sequence) > self.acknowledged)
            .cloned()
            .collect()
    }

    /// The line ended, and what happens next follows from why.
    ///
    /// A lost or asked-for reconnect resumes; an invalid session the instance
    /// said may be resumed resumes too; one it said may not, or a refused
    /// token, has to identify or stop. Both of the latter lift the replay and
    /// the sequence, since nothing past this point can be resumed.
    pub fn ended(&mut self, ending: Ending) -> Transition {
        match ending {
            Ending::Lost => {
                self.state = State::Reconnecting;
                self.awaiting_ack = false;
                Transition::Reconnect {
                    attempt: self.attempts,
                    duration: super::backoff(self.attempts, 0.5, &super::Bounds::default()),
                }
            }
            Ending::ReconnectAsked => {
                self.state = State::Reconnecting;
                self.awaiting_ack = false;
                Transition::Reconnect {
                    attempt: self.attempts,
                    duration: super::backoff(self.attempts, 0.5, &super::Bounds::default()),
                }
            }
            Ending::InvalidSession { resumable } => {
                if resumable {
                    self.state = State::Reconnecting;
                    self.awaiting_ack = false;
                    Transition::Resume
                } else {
                    self.forget_session();
                    self.state = State::Identifying;
                    Transition::Identify
                }
            }
            Ending::AuthFailed(reason) => {
                self.forget_session();
                self.state = State::Ended;
                Transition::Stop(reason)
            }
            Ending::Protocol(reason) => {
                self.forget_session();
                self.state = State::Ended;
                Transition::Stop(reason)
            }
            Ending::Closed => {
                self.forget_session();
                self.state = State::Closed;
                Transition::Stop("the connection was closed".to_owned())
            }
        }
    }

    /// Counts a reconnect attempt, so the next backoff is longer.
    pub fn attempted(&mut self) {
        self.attempts = self.attempts.saturating_add(1);
    }

    /// Queues a command, refusing to grow without a bound.
    pub fn queue(&mut self, command: Command) -> Result<(), Error> {
        if self.queued.len() >= self.max_queued {
            return Err(Error::capability(
                "too many commands are waiting for the Gateway",
            ));
        }
        self.queued.push_back(command);
        Ok(())
    }

    /// The next command to send.
    pub fn next_queued(&mut self) -> Option<Command> {
        self.queued.pop_front()
    }

    /// How many commands are waiting.
    #[must_use]
    pub fn queued(&self) -> usize {
        self.queued.len()
    }

    /// Forgets the session, which no resume may name afterwards.
    fn forget_session(&mut self) {
        self.session_id = None;
        self.replay.clear();
        self.received = None;
        // A new session counts from one again, so the old sequence would
        // refuse every event it sends.
        self.acknowledged = None;
    }
}

/// What a caller does after an [`Session::ended`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Transition {
    /// Wait, then resume on a fresh socket.
    Reconnect {
        /// Which attempt this is.
        attempt: u32,
        /// How long to wait first.
        duration: Duration,
    },
    /// Resume, and replay what is buffered.
    Resume,
    /// Identify from nothing.
    Identify,
    /// Stop, showing why.
    Stop(String),
}

impl Transition {
    /// Whether another connection will be opened.
    #[must_use]
    pub const fn will_reconnect(&self) -> bool {
        !matches!(self, Self::Stop(_))
    }
}

/// Reads a frame into what it changes in a session, without applying events.
pub fn opcode_of(envelope: &Envelope) -> Option<Opcode> {
    envelope.opcode()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn envelope(sequence: u64, name: &str) -> Envelope {
        Envelope {
            op: Opcode::Dispatch.number(),
            d: Some(json!({"id": sequence.to_string()})),
            s: Some(sequence),
            t: Some(name.to_owned()),
        }
    }

    fn alive() -> (Session, Instant) {
        let now = Instant::now();
        let mut session = Session::new(4, 2);
        session.hello(41_250, 0.0, now).expect("Hello");
        (session, now)
    }

    #[test]
    fn hello_starts_the_heartbeat_clock_and_bounds_it() {
        let now = Instant::now();
        let mut session = Session::new(4, 2);
        assert_eq!(session.state(), State::Connecting);
        assert!(session.heartbeat_due(now).is_none());

        session.hello(1_000, 0.0, now).unwrap();
        assert_eq!(session.state(), State::Alive);
        assert_eq!(session.heartbeat_interval(), Duration::from_millis(1_000));
        // Jitter at zero beats halfway through the interval, not at once.
        assert!(
            session
                .heartbeat_due(now + Duration::from_millis(499))
                .is_none()
        );
        let heartbeat = session
            .heartbeat_due(now + Duration::from_millis(500))
            .expect("due");
        assert_eq!(heartbeat, Command::Heartbeat { sequence: None });
        assert!(session.is_awaiting_ack());

        session.heartbeat_ack();
        assert!(!session.is_awaiting_ack());

        // Hello twice, on a live connection, is a protocol error.
        assert!(session.hello(1_000, 0.0, now).is_err());
        // Jitter at one waits the whole interval.
        let mut slow = Session::new(4, 2);
        slow.hello(1_000, 1.0, now).unwrap();
        assert!(
            slow.heartbeat_due(now + Duration::from_millis(999))
                .is_none()
        );
        // A zero interval is not a busy loop.
        let mut fast = Session::new(4, 2);
        fast.hello(0, 0.0, now).unwrap();
        assert_eq!(fast.heartbeat_interval(), Duration::from_millis(1));
    }

    #[test]
    fn a_sequence_is_acknowledged_only_once_the_tracker_applied_it() {
        let (mut session, now) = alive();
        session.ready(Some("session".to_owned())).unwrap();
        assert_eq!(session.state(), State::Ready);

        assert_eq!(session.dispatch(1, envelope(1, "MESSAGE_CREATE")), Some(1));
        // Received but not applied: a heartbeat still names nothing, and a
        // resume would replay it.
        assert_eq!(session.acknowledged(), None);
        assert_eq!(session.replay().len(), 1);

        session.applied(1);
        assert_eq!(session.acknowledged(), Some(1));
        assert!(session.replay().is_empty());

        let heartbeat = session
            .heartbeat_due(now + Duration::from_secs(60))
            .unwrap();
        assert_eq!(heartbeat, Command::Heartbeat { sequence: Some(1) });
    }

    #[test]
    fn a_repeated_or_old_dispatch_is_not_applied_twice() {
        let (mut session, _) = alive();
        session.ready(None).unwrap();
        assert_eq!(session.dispatch(2, envelope(2, "A")), Some(2));
        session.applied(2);
        assert_eq!(session.dispatch(2, envelope(2, "A")), None);
        assert_eq!(session.dispatch(1, envelope(1, "A")), None);
        assert_eq!(session.dispatch(3, envelope(3, "A")), Some(3));
        // Out of order, behind what was received, is refused.
        assert_eq!(session.dispatch(2, envelope(2, "A")), None);
    }

    #[test]
    fn the_replay_buffer_is_bounded() {
        let (mut session, _) = alive();
        session.ready(None).unwrap();
        for sequence in 1..=10 {
            session.dispatch(sequence, envelope(sequence, "A"));
        }
        // Only the last four are kept, so a longer absence asks for an
        // identify rather than a resume that would lose events.
        assert_eq!(session.replay().len(), 4);
        assert_eq!(session.replay()[0].0, 7);

        session.applied(8);
        let replay = session.replay();
        assert_eq!(replay.len(), 2);
        assert_eq!(replay[0].0, 9);
    }

    #[test]
    fn a_lost_line_and_an_asked_for_reconnect_resume() {
        let (mut session, _) = alive();
        session.ready(Some("s".to_owned())).unwrap();
        session.dispatch(1, envelope(1, "A"));
        session.applied(1);

        let transition = session.ended(Ending::Lost);
        assert!(matches!(transition, Transition::Reconnect { .. }));
        assert_eq!(session.state(), State::Reconnecting);
        assert!(session.state().is_resumable());

        let identify = Identify {
            token: String::new(),
            capabilities: 0,
            properties: Default::default(),
            compress: true,
        };
        match session.opening_command("token", &identify) {
            Command::Resume(resume) => {
                assert_eq!(resume.session_id, "s");
                assert_eq!(resume.sequence, Some(1));
                assert_eq!(resume.token, "token");
            }
            other => panic!("{other:?}"),
        }

        let transition = session.ended(Ending::ReconnectAsked);
        assert!(matches!(transition, Transition::Reconnect { .. }));
        assert_eq!(session.state(), State::Reconnecting);
    }

    #[test]
    fn an_invalid_session_identifies_when_it_may_not_resume() {
        let (mut session, _) = alive();
        session.ready(Some("s".to_owned())).unwrap();
        session.dispatch(1, envelope(1, "A"));
        session.applied(1);

        // `d: true`: the session survives a resume.
        let transition = session.ended(Ending::InvalidSession { resumable: true });
        assert_eq!(transition, Transition::Resume);
        assert_eq!(session.session_id(), Some("s"));

        // `d: false`: it does not, and nothing may name it again.
        let transition = session.ended(Ending::InvalidSession { resumable: false });
        assert_eq!(transition, Transition::Identify);
        assert_eq!(session.state(), State::Identifying);
        assert_eq!(session.session_id(), None);
        assert!(session.replay().is_empty());
        let identify = Identify {
            token: String::new(),
            capabilities: 0,
            properties: Default::default(),
            compress: true,
        };
        assert!(matches!(
            session.opening_command("token", &identify),
            Command::Identify(_)
        ));
    }

    #[test]
    fn a_refused_token_stops_and_says_why() {
        let (mut session, _) = alive();
        session.ready(None).unwrap();
        let transition = session.ended(Ending::AuthFailed("the session expired".to_owned()));
        assert_eq!(
            transition,
            Transition::Stop("the session expired".to_owned())
        );
        assert_eq!(session.state(), State::Ended);
        assert!(!transition.will_reconnect());
        assert!(!session.state().is_alive());

        let (mut session, _) = alive();
        assert!(matches!(
            session.ended(Ending::Protocol("a broken frame".to_owned())),
            Transition::Stop(_)
        ));
        assert_eq!(session.state(), State::Ended);

        let (mut session, _) = alive();
        assert!(matches!(session.ended(Ending::Closed), Transition::Stop(_)));
        assert_eq!(session.state(), State::Closed);
    }

    #[test]
    fn the_backoff_grows_is_jittered_and_is_capped() {
        let bounds = super::super::Bounds {
            max_backoff_ms: 8_000,
            ..super::super::Bounds::default()
        };
        let first = super::super::backoff(0, 0.0, &bounds);
        assert_eq!(first, Duration::from_millis(500));
        let second = super::super::backoff(1, 0.0, &bounds);
        assert_eq!(second, Duration::from_millis(1_000));
        assert!(super::super::backoff(4, 1.0, &bounds) <= Duration::from_millis(8_000));
        assert_eq!(
            super::super::backoff(40, 1.0, &bounds),
            Duration::from_millis(8_000)
        );
        // Neither jitter end is zero, so a reconnect always waits something.
        assert!(super::super::backoff(0, 0.0, &bounds) >= Duration::from_millis(1));
    }

    #[test]
    fn queued_commands_are_bounded() {
        let (mut session, _) = alive();
        session
            .queue(Command::Heartbeat { sequence: None })
            .expect("room for one");
        session
            .queue(Command::Heartbeat { sequence: None })
            .expect("room for two");
        assert_eq!(session.queued(), 2);
        assert!(
            session
                .queue(Command::Heartbeat { sequence: None })
                .is_err()
        );
        assert_eq!(
            session.next_queued(),
            Some(Command::Heartbeat { sequence: None })
        );
        assert_eq!(session.queued(), 1);
    }

    #[test]
    fn ready_before_hello_is_a_protocol_error() {
        let mut session = Session::new(4, 2);
        assert!(session.ready(None).is_err());
        session.hello(1_000, 0.0, Instant::now()).unwrap();
        assert!(session.ready(None).is_ok());
        // Identifying again ends at Ready too.
        let mut session = Session::new(4, 2);
        session.hello(1_000, 0.0, Instant::now()).unwrap();
        session.ended(Ending::InvalidSession { resumable: false });
        assert!(session.ready(Some("new".to_owned())).is_ok());
        assert_eq!(session.session_id(), Some("new"));
    }
}
