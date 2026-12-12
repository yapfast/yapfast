//! One actor per account, so two accounts on one instance never share a limit,
//! a session or a failure.
//!
//! The supervisor is a map from account to actor. Adding an account starts one;
//! removing it stops that one and nothing else; an actor that fails backs off on
//! its own clock and says so, while the rest carry on.

pub mod account;
pub mod signin;
pub mod worker;

pub use account::{Account, Parts};
pub use signin::{Refusal, SignIn, SignedIn, Step as SignInStep};
pub use worker::{Command as WorkerCommand, Event as WorkerEvent, Worker};

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::error::Error;
use crate::id::{FluxerAccountId, FluxerAccountKey};

/// What a supervisor is told to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Add an account, which starts its actor.
    Add(FluxerAccountKey),
    /// Remove an account, which stops its actor and everything it holds.
    Remove(FluxerAccountId),
    /// Stop and start an account's actor, keeping its place.
    Restart(FluxerAccountId),
    /// Send an account a command it will act on.
    Send {
        /// The account.
        account: FluxerAccountId,
        /// What it should do.
        body: String,
    },
}

/// What a supervisor reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// An account's actor started.
    Started(FluxerAccountId),
    /// An account's actor stopped, and why.
    Stopped {
        /// The account.
        account: FluxerAccountId,
        /// Why, in words the window can show.
        reason: String,
    },
    /// An account is waiting before it tries again.
    BackingOff {
        /// The account.
        account: FluxerAccountId,
        /// How long, in milliseconds.
        for_ms: u64,
        /// Which attempt this is.
        attempt: u32,
    },
    /// An account's actor said something.
    Said {
        /// The account.
        account: FluxerAccountId,
        /// What it said.
        body: String,
    },
}

/// Where one account's actor is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Connected, or connecting.
    Running,
    /// Waiting before trying again, after `attempt` failures.
    BackingOff {
        /// Which attempt this is.
        attempt: u32,
        /// When it will try again.
        until: Instant,
    },
    /// Stopped, and why.
    Stopped(String),
}

impl Status {
    /// Whether the account is usable as it stands.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }

    /// What the window shows beside the account.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Running => "connected".to_owned(),
            Self::BackingOff { attempt, .. } => {
                format!("reconnecting (attempt {attempt})")
            }
            Self::Stopped(reason) => format!("stopped: {reason}"),
        }
    }
}

/// One account's actor: its own limits, session and backoff.
#[derive(Debug)]
pub struct Actor {
    /// Which account it is.
    pub key: FluxerAccountKey,
    /// Where it is.
    pub status: Status,
    /// How many times in a row it has failed.
    attempts: u32,
    /// What it has queued for itself.
    queued: std::collections::VecDeque<String>,
    /// The most it may queue.
    max_queued: usize,
    /// The longest it will wait between attempts.
    max_backoff: Duration,
    /// What went wrong last, kept to show with the status.
    reason: Option<String>,
}

impl Actor {
    /// A new actor for `key`.
    #[must_use]
    pub fn new(key: FluxerAccountKey, max_queued: usize, max_backoff: Duration) -> Self {
        Self {
            key,
            status: Status::Running,
            attempts: 0,
            queued: std::collections::VecDeque::new(),
            max_queued,
            max_backoff,
            reason: None,
        }
    }

    /// The account this actor is for.
    #[must_use]
    pub const fn account(&self) -> FluxerAccountId {
        self.key.account
    }

    /// Records a failure, and how long to wait before trying again.
    ///
    /// The wait doubles with each attempt and is capped, so an instance that is
    /// down is not hammered and this account's waiting does not touch another's.
    pub fn failed(&mut self, why: impl Into<String>, now: Instant) -> Duration {
        self.attempts = self.attempts.saturating_add(1);
        let wait = Duration::from_millis(
            1_000u64
                .saturating_mul(1 << self.attempts.min(16))
                .min(u64::try_from(self.max_backoff.as_millis()).unwrap_or(u64::MAX)),
        );
        self.status = Status::BackingOff {
            attempt: self.attempts,
            until: now + wait,
        };
        self.reason = Some(why.into());
        wait
    }

    /// Records that it is running again.
    pub fn recovered(&mut self) {
        self.attempts = 0;
        self.reason = None;
        self.status = Status::Running;
    }

    /// Stops it, for good, with the reason to show.
    pub fn stop(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        self.status = Status::Stopped(reason.clone());
        self.reason = Some(reason);
        self.queued.clear();
    }

    /// Whether the wait before the next attempt is over.
    #[must_use]
    pub fn is_due(&self, now: Instant) -> bool {
        match &self.status {
            Status::BackingOff { until, .. } => now >= *until,
            _ => false,
        }
    }

    /// Queues something for the account to do, refusing to grow without a bound.
    pub fn queue(&mut self, command: String) -> Result<(), Error> {
        if self.queued.len() >= self.max_queued {
            return Err(Error::capability(
                "too many commands are waiting for this Fluxer account",
            ));
        }
        self.queued.push_back(command);
        Ok(())
    }

    /// The next thing it has to do.
    pub fn next_command(&mut self) -> Option<String> {
        self.queued.pop_front()
    }

    /// How many things are waiting.
    #[must_use]
    pub fn queued(&self) -> usize {
        self.queued.len()
    }
}

/// Every account's actor.
#[derive(Debug, Default)]
pub struct Supervisor {
    actors: HashMap<FluxerAccountId, Actor>,
}

impl Supervisor {
    /// A supervisor with no accounts.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many accounts there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.actors.len()
    }

    /// Whether there are no accounts.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.actors.is_empty()
    }

    /// One account's actor.
    #[must_use]
    pub fn actor(&self, account: &FluxerAccountId) -> Option<&Actor> {
        self.actors.get(account)
    }

    /// The accounts, in the order they were added.
    #[must_use]
    pub fn accounts(&self) -> Vec<FluxerAccountId> {
        let mut accounts: Vec<FluxerAccountId> = self.actors.keys().copied().collect();
        accounts.sort();
        accounts
    }

    /// Adds an account, starting its actor.
    ///
    /// Adding the same account twice is not an error and does not restart it:
    /// a sign-in that arrives twice must not open two connections.
    pub fn add(
        &mut self,
        key: FluxerAccountKey,
        max_queued: usize,
        max_backoff: Duration,
    ) -> Event {
        if let Some(actor) = self.actors.get(&key.account) {
            return Event::Started(actor.key.account);
        }
        let account = key.account;
        self.actors
            .insert(account, Actor::new(key, max_queued, max_backoff));
        Event::Started(account)
    }

    /// Removes an account, stopping only its actor.
    ///
    /// Everything it held goes with it, and every other account is untouched.
    pub fn remove(&mut self, account: &FluxerAccountId) -> Option<Event> {
        self.actors.remove(account).map(|actor| Event::Stopped {
            account: *account,
            reason: match actor.status {
                Status::Stopped(reason) => reason,
                _ => "the account was removed".to_owned(),
            },
        })
    }

    /// Restarts an account's actor, keeping the account itself.
    pub fn restart(&mut self, account: &FluxerAccountId) -> Option<Event> {
        let actor = self.actors.get_mut(account)?;
        actor.recovered();
        Some(Event::Started(*account))
    }

    /// Records a failure for one account, which backs off alone.
    pub fn failed(
        &mut self,
        account: &FluxerAccountId,
        why: impl Into<String>,
        now: Instant,
    ) -> Option<Event> {
        let actor = self.actors.get_mut(account)?;
        let wait = actor.failed(why, now);
        Some(Event::BackingOff {
            account: *account,
            for_ms: u64::try_from(wait.as_millis()).unwrap_or(u64::MAX),
            attempt: actor.attempts,
        })
    }

    /// Records that one account is running again.
    pub fn recovered(&mut self, account: &FluxerAccountId) {
        if let Some(actor) = self.actors.get_mut(account) {
            actor.recovered();
        }
    }

    /// The accounts whose wait is over, which should try again now.
    #[must_use]
    pub fn due(&self, now: Instant) -> Vec<FluxerAccountId> {
        self.actors
            .values()
            .filter(|actor| actor.is_due(now))
            .map(|actor| actor.key.account)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::{FluxerInstanceKey, FluxerUserId};

    fn key() -> FluxerAccountKey {
        FluxerAccountKey::new(
            FluxerAccountId::new(),
            FluxerInstanceKey::official(),
            FluxerUserId::parse("10").unwrap(),
        )
    }

    fn supervisor() -> Supervisor {
        Supervisor::new()
    }

    fn add(supervisor: &mut Supervisor, key: FluxerAccountKey) -> FluxerAccountId {
        let account = key.account;
        supervisor.add(key, 4, Duration::from_secs(8));
        account
    }

    #[test]
    fn two_accounts_are_two_actors_even_on_one_instance() {
        let mut supervisor = supervisor();
        let first = key();
        let second = FluxerAccountKey {
            account: FluxerAccountId::new(),
            ..first.clone()
        };
        let one = add(&mut supervisor, first);
        let two = add(&mut supervisor, second);
        assert_eq!(supervisor.len(), 2);
        assert!(supervisor.actor(&one).is_some());
        assert!(supervisor.actor(&two).is_some());
        assert_ne!(one, two);
        assert_eq!(supervisor.accounts().len(), 2);
    }

    #[test]
    fn adding_the_same_account_twice_starts_it_once() {
        let mut supervisor = supervisor();
        let first = key();
        let account = add(&mut supervisor, first.clone());
        assert_eq!(
            supervisor.add(first, 4, Duration::from_secs(8)),
            Event::Started(account)
        );
        assert_eq!(supervisor.len(), 1);
    }

    #[test]
    fn removing_one_account_leaves_every_other_untouched() {
        let mut supervisor = supervisor();
        let one = add(&mut supervisor, key());
        let two = add(&mut supervisor, key());
        let now = Instant::now();
        supervisor.failed(&two, "the instance is down", now);
        assert!(supervisor.actor(&two).unwrap().status != Status::Running);

        let event = supervisor.remove(&one).expect("removed");
        assert!(matches!(event, Event::Stopped { .. }));
        assert!(supervisor.actor(&one).is_none());
        // The other account is exactly where it was.
        assert_eq!(supervisor.len(), 1);
        assert!(matches!(
            supervisor.actor(&two).unwrap().status,
            Status::BackingOff { attempt: 1, .. }
        ));
        assert!(supervisor.remove(&one).is_none());
    }

    #[test]
    fn one_accounts_failure_backs_off_on_its_own_clock() {
        let mut supervisor = supervisor();
        let one = add(&mut supervisor, key());
        let two = add(&mut supervisor, key());
        let now = Instant::now();
        let event = supervisor
            .failed(&one, "the Gateway dropped", now)
            .expect("a failure");
        assert_eq!(
            event,
            Event::BackingOff {
                account: one,
                for_ms: 2_000,
                attempt: 1
            }
        );
        assert!(supervisor.actor(&two).unwrap().status.is_running());
        assert_eq!(supervisor.due(now), Vec::new());
        assert_eq!(supervisor.due(now + Duration::from_secs(2)), vec![one]);

        // The wait doubles, and is capped.
        let event = supervisor.failed(&one, "again", now).unwrap();
        assert_eq!(
            event,
            Event::BackingOff {
                account: one,
                for_ms: 4_000,
                attempt: 2
            }
        );
        for _ in 0..10 {
            supervisor.failed(&one, "again", now);
        }
        let wait = supervisor
            .failed(&one, "again", now)
            .map(|event| match event {
                Event::BackingOff { for_ms, .. } => for_ms,
                _ => 0,
            })
            .unwrap();
        assert_eq!(wait, 8_000);
    }

    #[test]
    fn a_recovered_account_tries_from_the_start_again() {
        let mut supervisor = supervisor();
        let one = add(&mut supervisor, key());
        let now = Instant::now();
        supervisor.failed(&one, "down", now);
        supervisor.recovered(&one);
        assert!(supervisor.actor(&one).unwrap().status.is_running());
        let event = supervisor.failed(&one, "down again", now).unwrap();
        assert_eq!(
            event,
            Event::BackingOff {
                account: one,
                for_ms: 2_000,
                attempt: 1
            }
        );

        let restarted = supervisor.restart(&one).expect("restarted");
        assert_eq!(restarted, Event::Started(one));
        assert!(supervisor.actor(&one).unwrap().status.is_running());
        assert!(supervisor.restart(&FluxerAccountId::new()).is_none());
    }

    #[test]
    fn a_stopped_account_says_why_and_keeps_nothing_queued() {
        let mut supervisor = supervisor();
        let one = add(&mut supervisor, key());
        {
            let actor = supervisor.actors.get_mut(&one).unwrap();
            actor.queue("send".to_owned()).unwrap();
            assert_eq!(actor.queued(), 1);
            actor.stop("the session expired");
            assert_eq!(actor.queued(), 0);
        }
        let actor = supervisor.actor(&one).unwrap();
        assert_eq!(actor.status.describe(), "stopped: the session expired");
        assert!(!actor.status.is_running());
        assert!(
            Status::BackingOff {
                attempt: 3,
                until: Instant::now()
            }
            .describe()
            .starts_with("reconnecting")
        );
    }

    #[test]
    fn an_actors_queue_is_bounded() {
        let mut actor = Actor::new(key(), 2, Duration::from_secs(1));
        actor.queue("one".to_owned()).unwrap();
        actor.queue("two".to_owned()).unwrap();
        assert!(actor.queue("three".to_owned()).is_err());
        assert_eq!(actor.next_command().as_deref(), Some("one"));
        assert_eq!(actor.queued(), 1);
        actor.queue("three".to_owned()).unwrap();
        assert_eq!(actor.next_command().as_deref(), Some("two"));
        assert_eq!(actor.next_command().as_deref(), Some("three"));
        assert_eq!(actor.next_command(), None);
    }

    #[test]
    fn a_supervisor_with_no_accounts_is_empty_and_quiet() {
        let supervisor = supervisor();
        assert!(supervisor.is_empty());
        assert_eq!(supervisor.len(), 0);
        assert!(supervisor.accounts().is_empty());
        assert!(supervisor.due(Instant::now()).is_empty());
        assert_eq!(Status::Running.describe(), "connected");
    }
}
