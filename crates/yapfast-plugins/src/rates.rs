//! How each plugin's Discord requests meet Discord's rate limits.
//!
//! Discord gives every route a bucket of requests that refills, and refusing
//! too many of an account's requests gets it blocked for a while. Yapfast
//! already waits rather than send a request Discord would refuse (that is
//! `yapfast_discord::limits`); a plugin that asks for a lot is the one thing
//! that waiting can't fix, so the person is told, and nothing is capped: the
//! plugin goes on asking, Discord's own limits pace it, and the person decides.
//!
//! Each request Yapfast makes on a plugin's behalf comes here as a [`Note`]:
//! its route, how long Yapfast held it to stay inside a limit, what Discord
//! said is left of the bucket, and whether Discord refused it. What is kept is
//! a few numbers per route; what comes out is a [`Warning`] the first time a
//! route of a plugin's comes close to, reaches or goes over its limit, and
//! again only once a minute has passed or it got worse.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use yapfast_plugin_api::PluginId;

/// How far back "how often" reaches.
pub const RECENT: Duration = Duration::from_secs(60);

/// The most requests a route keeps the times of, for "how often".
const KEPT: usize = 600;

/// The routes kept per plugin, the least recently used dropped first.
const ROUTES: usize = 32;

/// How long a warning about one route keeps another of the same weight from
/// showing.
pub const QUIET: Duration = Duration::from_secs(60);

/// A hold shorter than this is the limiter's bookkeeping, not a wait.
const HELD: Duration = Duration::from_millis(50);

/// How one request on a plugin's behalf met Discord's limits.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// The route as Discord counts it: `POST /channels/<id>/messages`.
    pub route: String,
    /// How long Yapfast held the request so it stayed inside a limit.
    pub held_ms: u64,
    /// What Discord said is left of the route's bucket, and its size.
    pub remaining: Option<u64>,
    pub limit: Option<u64>,
    /// Discord refused it as too many, asking for this long a wait.
    pub refused_ms: Option<u64>,
    /// The refusal or the wait was for every route of the account.
    pub global: bool,
}

/// How close a route came.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    #[default]
    Fine,
    /// A fifth or less of the bucket was left.
    Close,
    /// The bucket ran out, or Yapfast held a request to wait for it.
    Reached,
    /// Discord refused a request as too many.
    Refused,
}

/// What one route of a plugin's did this session.
#[derive(Clone, Debug, Default)]
pub struct Route {
    /// When each request went, for the last minute.
    times: VecDeque<Instant>,
    pub requests: u64,
    /// Requests Yapfast held to stay inside the limit, and for how long in all.
    pub held: u64,
    pub held_for: Duration,
    /// Answers that left a fifth or less of the bucket, and none of it.
    pub close: u64,
    pub emptied: u64,
    /// Requests Discord refused as too many.
    pub refused: u64,
    /// The bucket's size, as Discord last said.
    pub limit: Option<u64>,
    pub last: Option<Instant>,
    /// The worst this route did, and the last warning about it.
    pub worst: Level,
    warned: Option<(Instant, Level)>,
}

impl Route {
    /// Requests in the last minute.
    pub fn recent(&self, now: Instant) -> usize {
        self.times
            .iter()
            .filter(|at| now.duration_since(**at) <= RECENT)
            .count()
    }
}

/// A route that came close, reached or went over its limit, to tell the
/// person about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub plugin: PluginId,
    pub route: String,
    pub level: Level,
    /// Requests on it in the last minute.
    pub recent: usize,
    pub held: u64,
    pub refused: u64,
    pub global: bool,
}

/// Every plugin's routes.
#[derive(Clone, Debug, Default)]
pub struct Rates {
    plugins: BTreeMap<PluginId, BTreeMap<String, Route>>,
}

/// One route as the plugin's page shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub route: String,
    pub level: Level,
    pub recent: usize,
    pub requests: u64,
    pub held: u64,
    pub held_for: Duration,
    pub close: u64,
    pub emptied: u64,
    pub refused: u64,
    pub limit: Option<u64>,
    /// How long ago the last request went.
    pub ago: Option<Duration>,
}

impl Rates {
    /// Counts one request, and says when it is one the person should hear of.
    pub fn note(&mut self, plugin: &PluginId, note: &Note, now: Instant) -> Option<Warning> {
        let routes = self.plugins.entry(plugin.clone()).or_default();
        if !routes.contains_key(&note.route) && routes.len() >= ROUTES {
            let oldest = routes
                .iter()
                .min_by_key(|(_, route)| route.last)
                .map(|(name, _)| name.clone());
            if let Some(oldest) = oldest {
                routes.remove(&oldest);
            }
        }
        let route = routes.entry(note.route.clone()).or_default();
        route.requests += 1;
        route.last = Some(now);
        if route.times.len() == KEPT {
            route.times.pop_front();
        }
        route.times.push_back(now);
        while route
            .times
            .front()
            .is_some_and(|at| now.duration_since(*at) > RECENT)
        {
            route.times.pop_front();
        }
        if note.limit.is_some() {
            route.limit = note.limit;
        }
        let mut level = Level::Fine;
        let held = Duration::from_millis(note.held_ms);
        if held >= HELD {
            route.held += 1;
            route.held_for += held;
            level = Level::Reached;
        }
        match (note.remaining, note.limit) {
            (Some(0), _) => {
                route.emptied += 1;
                level = level.max(Level::Reached);
            }
            (Some(left), Some(limit)) if limit >= 2 && left * 5 <= limit => {
                route.close += 1;
                level = level.max(Level::Close);
            }
            _ => {}
        }
        if note.refused_ms.is_some() {
            route.refused += 1;
            level = Level::Refused;
        }
        route.worst = route.worst.max(level);
        if level == Level::Fine {
            return None;
        }
        // Once a minute a route, sooner when it got worse.
        let quiet = route
            .warned
            .is_some_and(|(at, said)| now.duration_since(at) < QUIET && said >= level);
        if quiet {
            return None;
        }
        route.warned = Some((now, level));
        Some(Warning {
            plugin: plugin.clone(),
            route: note.route.clone(),
            level,
            recent: route.recent(now),
            held: route.held,
            refused: route.refused,
            global: note.global,
        })
    }

    /// The routes of a plugin's that came close to their limit or past it this
    /// session, the worst first.
    pub fn shown(&self, plugin: &PluginId, now: Instant) -> Vec<Shown> {
        let Some(routes) = self.plugins.get(plugin) else {
            return Vec::new();
        };
        let mut shown: Vec<Shown> = routes
            .iter()
            .filter(|(_, route)| route.worst > Level::Fine)
            .map(|(name, route)| Shown {
                route: name.clone(),
                level: route.worst,
                recent: route.recent(now),
                requests: route.requests,
                held: route.held,
                held_for: route.held_for,
                close: route.close,
                emptied: route.emptied,
                refused: route.refused,
                limit: route.limit,
                ago: route.last.map(|last| now.duration_since(last)),
            })
            .collect();
        shown.sort_by(|a, b| b.level.cmp(&a.level).then(b.recent.cmp(&a.recent)));
        shown
    }

    /// How many requests a plugin made on Discord this session, across its
    /// routes.
    pub fn requests(&self, plugin: &PluginId) -> u64 {
        self.plugins.get(plugin).map_or(0, |routes| {
            routes.values().map(|route| route.requests).sum()
        })
    }
}

impl Warning {
    /// What the warning says, with the plugin's name and the route as the
    /// person reads it.
    pub fn words(&self, name: &str, route: &str) -> String {
        let how = match self.level {
            Level::Refused if self.global => {
                "Discord refused its requests for a moment, for every route of your account"
                    .to_owned()
            }
            Level::Refused => format!(
                "Discord refused {} of its requests as too many",
                self.refused
            ),
            Level::Reached => "it reached Discord's limit and Yapfast is pacing it".to_owned(),
            Level::Close | Level::Fine => "it is close to Discord's limit".to_owned(),
        };
        format!(
            "{name}: {how} on {route} ({} in the last minute). Too many refused requests can get your account blocked for a while.",
            requests(self.recent)
        )
    }
}

/// `1 request`, `14 requests`.
pub fn requests(count: usize) -> String {
    if count == 1 {
        "1 request".to_owned()
    } else {
        format!("{count} requests")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> PluginId {
        PluginId::parse("com.example.spammy").expect("an id")
    }

    fn sent(remaining: u64) -> Note {
        Note {
            route: "POST /channels/1/messages".into(),
            remaining: Some(remaining),
            limit: Some(5),
            ..Note::default()
        }
    }

    #[test]
    fn a_route_is_said_once_as_it_comes_close_and_again_as_it_runs_out() {
        let mut rates = Rates::default();
        let now = Instant::now();
        assert_eq!(rates.note(&id(), &sent(4), now), None, "plenty left");
        let close = rates.note(&id(), &sent(1), now).expect("a fifth left");
        assert_eq!(close.level, Level::Close);
        assert_eq!(close.recent, 2);
        assert_eq!(rates.note(&id(), &sent(1), now), None, "said already");
        let out = rates.note(&id(), &sent(0), now).expect("worse");
        assert_eq!(out.level, Level::Reached);
        let refused = Note {
            refused_ms: Some(1200),
            ..sent(0)
        };
        assert_eq!(
            rates.note(&id(), &refused, now).map(|w| w.level),
            Some(Level::Refused)
        );
        assert_eq!(rates.note(&id(), &refused, now), None);
        // A minute later the same is said again.
        let later = now + QUIET + Duration::from_secs(1);
        assert!(rates.note(&id(), &refused, later).is_some());
    }

    #[test]
    fn a_held_request_reached_the_limit_and_the_page_lists_the_worst_first() {
        let mut rates = Rates::default();
        let now = Instant::now();
        let held = Note {
            route: "PUT /channels/1/messages/:id/reactions/:emoji/@me".into(),
            held_ms: 400,
            ..Note::default()
        };
        assert_eq!(
            rates.note(&id(), &held, now).map(|w| w.level),
            Some(Level::Reached)
        );
        rates.note(&id(), &sent(1), now);
        rates.note(
            &id(),
            &Note {
                route: "GET /users/@me".into(),
                ..Note::default()
            },
            now,
        );
        let shown = rates.shown(&id(), now);
        assert_eq!(shown.len(), 2, "a route that never came close isn't listed");
        assert_eq!(shown[0].level, Level::Reached);
        assert_eq!(shown[0].held, 1);
        assert_eq!(rates.requests(&id()), 3);
        let words = rates
            .note(
                &id(),
                &Note {
                    refused_ms: Some(1),
                    ..sent(0)
                },
                now,
            )
            .expect("refused")
            .words("Spammy", "POST #general messages");
        assert!(
            words.starts_with("Spammy: Discord refused 1 of its requests"),
            "{words}"
        );
        assert!(words.contains("(2 requests in the last minute)"), "{words}");
    }
}
