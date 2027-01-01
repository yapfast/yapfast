//! Where each plugin runs: in every server and in DMs, unless the person
//! turned it off in some of them, or chose the few it runs in.
//!
//! A plugin that is off somewhere is off there completely: the events that
//! happen there aren't handed to it, its hooks don't hold a send there, it
//! isn't asked to decorate a row, badge a member or dress a person there, and
//! what it draws in the window doesn't show while the person is there. It
//! still runs everywhere else, and its own settings page stays reachable.
//! Nothing it asks for is refused because of where it is off: a plugin that
//! sends to a conversation it is off in still sends, as the person allowed.
//!
//! The choice lives in `scopes.json` in the plugins directory, beside the lock
//! file, one entry per plugin that isn't everywhere. A file this build can't
//! read is left where it is and every plugin runs everywhere, with a line in
//! the log: the cost of a typo is a plugin showing somewhere for one run.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use yapfast_plugin_api::PluginId;

use crate::json_file::write_atomically;

/// The file's name, in the plugins directory.
const FILE: &str = "scopes.json";

/// The shape this build writes.
const VERSION: u32 = 1;

/// Counts every change to any [`Scopes`], so a registry read again from disk
/// never reuses a number an older one gave out.
static CHANGES: AtomicU64 = AtomicU64::new(1);

fn next_change() -> u64 {
    CHANGES.fetch_add(1, Ordering::Relaxed)
}

/// What Yapfast calls Discord's direct messages and group DMs, as a place.
pub const DMS: &str = "dms";

/// Where something happens, as a scope reads it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// A Discord server, by Yapfast's id for it: `discord:<guild>`.
    Server(String),
    /// Discord's direct messages and group DMs.
    Dms,
    /// Nowhere a scope names: a Matrix room, the home screen, Settings. A
    /// plugin always runs there.
    Unscoped,
}

impl Place {
    /// The place a room is in: `discord:<guild>:<channel>` is in its server,
    /// `discord:@me:<channel>` is a DM, and `discord:<guild>` is the server
    /// itself.
    pub fn of_room(room: &str) -> Place {
        let Some(rest) = room.strip_prefix("discord:") else {
            return Place::Unscoped;
        };
        let guild = rest.split_once(':').map_or(rest, |(guild, _)| guild);
        Place::of_guild(guild)
    }

    /// The place a server id names, as the member list and a profile give
    /// it: `discord:<guild>` or the bare guild id. None, or an empty one, is
    /// outside any server, which reads as DMs.
    pub fn of_server(server: Option<&str>) -> Place {
        match server.map(str::trim) {
            None | Some("") => Place::Dms,
            Some(server) => match server.strip_prefix("discord:") {
                Some(_) => Place::of_room(server),
                None => Place::of_guild(server),
            },
        }
    }

    fn of_guild(guild: &str) -> Place {
        match guild {
            "" => Place::Unscoped,
            "@me" => Place::Dms,
            guild => Place::Server(format!("discord:{guild}")),
        }
    }

    /// The place a page or a menu names: a server's id, or [`DMS`].
    pub fn named(name: &str) -> Place {
        if name == DMS {
            Place::Dms
        } else {
            Place::of_room(name)
        }
    }

    /// What a page or a menu names this place by: a server's id, or [`DMS`].
    pub fn name(&self) -> Option<&str> {
        match self {
            Place::Server(id) => Some(id),
            Place::Dms => Some(DMS),
            Place::Unscoped => None,
        }
    }
}

/// Where one plugin runs.
///
/// `only` says what happens in a place the lists don't name, a server joined
/// later included: off with `only`, on without. The lists name the exceptions,
/// so turning a plugin off in two servers is `servers` holding those two.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scope {
    /// It runs only in the places listed, rather than everywhere but them.
    pub only: bool,
    /// The servers listed, by Yapfast's id: `discord:<guild>`.
    pub servers: BTreeSet<String>,
    /// DMs are listed.
    pub dms: bool,
}

impl Scope {
    /// Whether it runs in `place`.
    pub fn allows(&self, place: &Place) -> bool {
        match place {
            Place::Unscoped => true,
            Place::Server(id) => self.servers.contains(id) == self.only,
            Place::Dms => self.dms == self.only,
        }
    }

    /// Runs everywhere: the default, which isn't written down.
    pub fn everywhere(&self) -> bool {
        !self.only && self.servers.is_empty() && !self.dms
    }

    /// Turns it on or off in one place, keeping what happens elsewhere.
    pub fn set(&mut self, place: &Place, on: bool) {
        let listed = on == self.only;
        match place {
            Place::Server(id) => {
                if listed {
                    self.servers.insert(id.clone());
                } else {
                    self.servers.remove(id);
                }
            }
            Place::Dms => self.dms = listed,
            Place::Unscoped => {}
        }
    }

    /// Changes what happens in places the lists don't name, keeping every
    /// place in `known` as it is now: the lists become their other half.
    pub fn set_only(&mut self, only: bool, known: &[String]) {
        if self.only == only {
            return;
        }
        let on: Vec<Place> = known
            .iter()
            .map(|id| Place::Server(id.clone()))
            .chain([Place::Dms])
            .filter(|place| self.allows(place))
            .collect();
        let off: Vec<Place> = known
            .iter()
            .map(|id| Place::Server(id.clone()))
            .chain([Place::Dms])
            .filter(|place| !self.allows(place))
            .collect();
        *self = Scope {
            only,
            ..Scope::default()
        };
        for place in on {
            self.set(&place, true);
        }
        for place in off {
            self.set(&place, false);
        }
    }

    /// How a row says where it runs, when that isn't everywhere: "Off in 2
    /// servers and DMs", "Only in 1 server".
    pub fn summary(&self) -> Option<String> {
        if self.everywhere() {
            return None;
        }
        let servers = match self.servers.len() {
            0 => None,
            1 => Some("1 server".to_owned()),
            n => Some(format!("{n} servers")),
        };
        let places = match (servers, self.dms) {
            (Some(servers), true) => format!("{servers} and DMs"),
            (Some(servers), false) => servers,
            (None, true) => "DMs".to_owned(),
            (None, false) => return Some("Runs nowhere: no place is chosen".to_owned()),
        };
        Some(if self.only {
            format!("Only in {places}")
        } else {
            format!("Off in {places}")
        })
    }
}

/// Every plugin's scope, and a count of changes the interface compares.
#[derive(Clone, Debug, Default)]
pub struct Scopes {
    scopes: BTreeMap<PluginId, Scope>,
    changes: u64,
}

/// The file's contents.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: u32,
    plugins: BTreeMap<PluginId, Scope>,
}

impl Scopes {
    /// Reads `<plugins>/scopes.json`, or nothing: every plugin everywhere.
    pub fn load(plugins: &Path) -> Scopes {
        let path = plugins.join(FILE);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Scopes::default(),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "the plugins' scopes couldn't be read; every plugin runs everywhere");
                return Scopes::default();
            }
        };
        match serde_json::from_slice::<Stored>(&bytes) {
            Ok(stored) if stored.version == VERSION => Scopes {
                scopes: stored
                    .plugins
                    .into_iter()
                    .filter(|(_, scope)| !scope.everywhere())
                    .collect(),
                changes: next_change(),
            },
            Ok(stored) => {
                tracing::warn!(path = %path.display(), found = stored.version, writes = VERSION, "the plugins' scopes were written by another version; every plugin runs everywhere");
                Scopes::default()
            }
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "the plugins' scopes aren't the shape this build writes; every plugin runs everywhere");
                Scopes::default()
            }
        }
    }

    /// Writes them down, replacing `scopes.json` whole.
    pub fn save(&self, plugins: &Path) -> Result<()> {
        let stored = Stored {
            version: VERSION,
            plugins: self.scopes.clone(),
        };
        let text =
            serde_json::to_vec_pretty(&stored).context("could not write the scopes as JSON")?;
        write_atomically(&plugins.join(FILE), &text)
    }

    /// One plugin's scope: everywhere unless the person chose otherwise.
    pub fn of(&self, plugin: &PluginId) -> Scope {
        self.scopes.get(plugin).cloned().unwrap_or_default()
    }

    /// Whether `plugin` runs in `place`.
    pub fn allows(&self, plugin: &PluginId, place: &Place) -> bool {
        match place {
            Place::Unscoped => true,
            place => self
                .scopes
                .get(plugin)
                .is_none_or(|scope| scope.allows(place)),
        }
    }

    /// Replaces one plugin's scope; true when it changed.
    pub fn set(&mut self, plugin: &PluginId, scope: Scope) -> bool {
        if self.of(plugin) == scope {
            return false;
        }
        if scope.everywhere() {
            self.scopes.remove(plugin);
        } else {
            self.scopes.insert(plugin.clone(), scope);
        }
        self.changes = next_change();
        true
    }

    /// A plugin that was uninstalled runs nowhere to be scoped.
    pub fn forget(&mut self, plugin: &PluginId) -> bool {
        let gone = self.scopes.remove(plugin).is_some();
        if gone {
            self.changes = next_change();
        }
        gone
    }

    /// Whether any plugin is off anywhere: while none is, nothing asks.
    pub fn any(&self) -> bool {
        !self.scopes.is_empty()
    }

    /// The count of changes, which the interface compares to know what it
    /// shows of the plugins in a place is stale.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// The plugins off in `place`.
    pub fn off_in(&self, place: &Place) -> Vec<PluginId> {
        self.scopes
            .iter()
            .filter(|(_, scope)| !scope.allows(place))
            .map(|(plugin, _)| plugin.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> PluginId {
        PluginId::parse(&format!("com.example.{name}")).expect("an id")
    }

    #[test]
    fn rooms_are_in_their_server_and_dms_are_dms() {
        assert_eq!(
            Place::of_room("discord:111:222"),
            Place::Server("discord:111".into())
        );
        assert_eq!(Place::of_room("discord:@me:5"), Place::Dms);
        assert_eq!(
            Place::of_room("discord:111"),
            Place::Server("discord:111".into())
        );
        assert_eq!(Place::of_room("!room:matrix.org"), Place::Unscoped);
        assert_eq!(
            Place::of_server(Some("111")),
            Place::Server("discord:111".into())
        );
        assert_eq!(
            Place::of_server(Some("discord:111")),
            Place::Server("discord:111".into())
        );
        assert_eq!(Place::of_server(None), Place::Dms);
        assert_eq!(Place::named(DMS), Place::Dms);
        assert_eq!(Place::named("discord:9").name(), Some("discord:9"));
    }

    #[test]
    fn off_in_a_server_is_off_there_and_on_everywhere_else() {
        let a = Place::Server("discord:1".into());
        let b = Place::Server("discord:2".into());
        let mut scope = Scope::default();
        scope.set(&a, false);
        assert!(!scope.allows(&a));
        assert!(scope.allows(&b) && scope.allows(&Place::Dms));
        assert!(scope.allows(&Place::Unscoped), "Matrix and the home screen");
        assert_eq!(scope.summary().as_deref(), Some("Off in 1 server"));
        scope.set(&Place::Dms, false);
        assert_eq!(scope.summary().as_deref(), Some("Off in 1 server and DMs"));
        scope.set(&a, true);
        scope.set(&Place::Dms, true);
        assert!(scope.everywhere());
        assert_eq!(scope.summary(), None);
    }

    #[test]
    fn only_some_servers_keeps_new_ones_off_and_switching_keeps_each_place() {
        let known = vec!["discord:1".to_owned(), "discord:2".to_owned()];
        let one = Place::Server("discord:1".into());
        let two = Place::Server("discord:2".into());
        let later = Place::Server("discord:3".into());
        let mut scope = Scope::default();
        scope.set(&two, false);
        scope.set_only(true, &known);
        assert!(scope.allows(&one) && !scope.allows(&two) && scope.allows(&Place::Dms));
        assert!(!scope.allows(&later), "a server joined later stays off");
        assert_eq!(scope.summary().as_deref(), Some("Only in 1 server and DMs"));
        scope.set_only(false, &known);
        assert!(scope.allows(&one) && !scope.allows(&two) && scope.allows(&later));
    }

    #[test]
    fn the_choice_round_trips_and_a_bad_file_is_everywhere() {
        let folder = tempfile::tempdir().expect("a folder");
        let mut scopes = Scopes::default();
        let mut scope = Scope::default();
        scope.set(&Place::Server("discord:7".into()), false);
        assert!(scopes.set(&id("a"), scope.clone()));
        assert!(!scopes.set(&id("a"), scope.clone()), "the same again");
        scopes.save(folder.path()).expect("written");
        let read = Scopes::load(folder.path());
        assert_eq!(read.of(&id("a")), scope);
        assert!(!read.allows(&id("a"), &Place::Server("discord:7".into())));
        assert!(read.allows(&id("b"), &Place::Server("discord:7".into())));
        assert_eq!(
            read.off_in(&Place::Server("discord:7".into())),
            vec![id("a")]
        );
        std::fs::write(folder.path().join(FILE), b"{ not json").expect("written");
        assert!(!Scopes::load(folder.path()).any());
    }
}
