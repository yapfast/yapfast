//! What plugins put on the places Yapfast lists that aren't a channel's rows:
//! a server, a folder or the DM home on the rail, one of the plugin's own
//! rail buttons, and a person on the friends page. A plugin pushes a mark
//! with `ui.mark_place` and takes it back with `ui.clear_places`; nothing is
//! asked of it while the lists draw, so a rail nobody marks pays one test.
//!
//! A mark is data, never a tree: badges in a member badge's shape, a tooltip,
//! the place kept out of its list, and for the rail a name, a picture, an
//! unread dot and a folder's colour in place of Discord's, and an order the
//! friends page sorts by. Every plugin's marks are kept apart, so two plugins
//! badge one server side by side, and the first that renames it wins.

use std::collections::HashMap;

use crate::slots::Badge;

/// How many places plugins may mark at once, all of them together: every
/// server and friend an account has, and a bound on what a plugin marking in
/// a loop holds in the window's memory.
pub const PLACE_MARKS: usize = 4096;

/// Which list a marked place is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PlaceKind {
    /// A server's tile on the rail, by the server's id.
    Server,
    /// A folder on the rail, by the folder's id.
    Folder,
    /// The DM home at the rail's top; its id is empty.
    Home,
    /// One of the plugin's own rail buttons, by its action: its label and
    /// badges may change while it runs.
    RailItem,
    /// A person's row on the friends page, in any of its tabs, by their id.
    Friend,
}

impl PlaceKind {
    pub const ALL: [Self; 5] = [
        Self::Server,
        Self::Folder,
        Self::Home,
        Self::RailItem,
        Self::Friend,
    ];

    /// Its name, as `ui.mark_place` writes it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Folder => "folder",
            Self::Home => "home",
            Self::RailItem => "rail_item",
            Self::Friend => "friend",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }
}

/// What a plugin puts on one place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlaceMark {
    /// After the name, as a member's badges; on a rail tile the first one is
    /// the pill at its corner, where Discord counts mentions.
    pub badges: Vec<Badge>,
    /// Lines under the place's own tooltip, or on the friend's row on hover.
    pub tooltip: String,
    /// Kept out of its list. The server on screen and the call's server stay.
    pub hidden: bool,
    /// The name shown in place of Discord's.
    pub name: Option<String>,
    /// A picture's address (`https://`, from the plugin's `images.web` hosts
    /// or Discord's CDN) or one of the kit's icons, in place of the place's.
    pub icon: Option<String>,
    /// The unread dot forced on or off.
    pub unread: Option<bool>,
    /// A folder's colour, or the tile's ground, `0xRRGGBB`.
    pub colour: Option<u32>,
    /// Where it sorts in its list, lowest first; places no plugin orders keep
    /// Yapfast's order after them.
    pub order: Option<i32>,
}

impl PlaceMark {
    /// A mark that shows nothing, which is a mark taken away.
    pub fn is_empty(&self) -> bool {
        self.badges.is_empty()
            && self.tooltip.is_empty()
            && !self.hidden
            && self.name.is_none()
            && self.icon.is_none()
            && self.unread.is_none()
            && self.colour.is_none()
            && self.order.is_none()
    }
}

/// One plugin's mark on one place, by the plugin's place in the names.
#[derive(Clone, Debug, PartialEq)]
struct Marked {
    plugin: usize,
    mark: PlaceMark,
}

/// Every plugin's marks, by list and id, and a count of changes.
#[derive(Clone, Debug, Default)]
pub struct Places {
    marks: HashMap<PlaceKind, HashMap<String, Vec<Marked>>>,
    count: usize,
    changes: u64,
}

impl Places {
    /// Puts a plugin's mark on a place in place of its last one there; `None`,
    /// or a mark of nothing, takes it away. False when nothing changed, or
    /// when [`PLACE_MARKS`] are held already and this is a new one.
    pub fn mark(
        &mut self,
        plugin: usize,
        kind: PlaceKind,
        id: &str,
        mark: Option<PlaceMark>,
    ) -> bool {
        let mark = mark.filter(|mark| !mark.is_empty());
        let marks = match self.marks.get_mut(&kind).and_then(|list| list.get_mut(id)) {
            Some(marks) => marks,
            None if mark.is_none() || self.count >= PLACE_MARKS => return false,
            None => self
                .marks
                .entry(kind)
                .or_default()
                .entry(id.to_owned())
                .or_default(),
        };
        let place = marks.iter().position(|kept| kept.plugin == plugin);
        let changed = match (place, mark) {
            (Some(place), Some(mark)) if marks[place].mark == mark => false,
            (Some(place), Some(mark)) => {
                marks[place].mark = mark;
                true
            }
            (Some(place), None) => {
                marks.remove(place);
                self.count -= 1;
                true
            }
            (None, Some(mark)) if self.count < PLACE_MARKS => {
                marks.push(Marked { plugin, mark });
                self.count += 1;
                true
            }
            (None, _) => false,
        };
        if marks.is_empty()
            && let Some(list) = self.marks.get_mut(&kind)
        {
            list.remove(id);
            if list.is_empty() {
                self.marks.remove(&kind);
            }
        }
        if changed {
            self.changes += 1;
        }
        changed
    }

    /// Takes away a plugin's marks: on one place, every place of one list, or
    /// everywhere. False when it had marked none of them.
    pub fn clear(&mut self, plugin: usize, kind: Option<PlaceKind>, id: Option<&str>) -> bool {
        if let (Some(kind), Some(id)) = (kind, id) {
            return self.mark(plugin, kind, id, None);
        }
        let before = self.count;
        self.marks.retain(|place, list| {
            if kind.is_none_or(|kind| kind == *place) {
                list.retain(|place_id, marks| {
                    if id.is_none_or(|id| id == place_id) {
                        let had = marks.len();
                        marks.retain(|kept| kept.plugin != plugin);
                        self.count -= had - marks.len();
                    }
                    !marks.is_empty()
                });
            }
            !list.is_empty()
        });
        if self.count == before {
            return false;
        }
        self.changes += 1;
        true
    }

    /// Takes every mark away; false when there was none.
    pub fn clear_all(&mut self) -> bool {
        if self.marks.is_empty() {
            return false;
        }
        self.marks.clear();
        self.count = 0;
        self.changes += 1;
        true
    }

    /// Each plugin's mark on a place, in the order they first marked it, with
    /// the plugin's place in the names.
    pub fn marks<'a>(
        &'a self,
        kind: PlaceKind,
        id: &str,
    ) -> impl Iterator<Item = (usize, &'a PlaceMark)> + use<'a> {
        self.marks
            .get(&kind)
            .and_then(|list| list.get(id))
            .into_iter()
            .flatten()
            .map(|kept| (kept.plugin, &kept.mark))
    }

    /// Every picture address the marks name, for the window to fetch.
    pub fn pictures(&self) -> impl Iterator<Item = &str> {
        self.marks
            .values()
            .flat_map(HashMap::values)
            .flatten()
            .filter_map(|kept| kept.mark.icon.as_deref())
            .filter(|icon| icon.starts_with("https://"))
    }

    /// Whether any plugin marked any place of a list.
    pub fn any(&self, kind: PlaceKind) -> bool {
        self.marks.contains_key(&kind)
    }

    /// How many times the marks changed, for a list to tell whether to build
    /// its rows again.
    pub fn changes(&self) -> u64 {
        self.changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> PlaceMark {
        PlaceMark {
            name: Some(name.into()),
            ..PlaceMark::default()
        }
    }

    #[test]
    fn marks_are_each_plugins_own_and_an_empty_one_takes_it_back() {
        let mut places = Places::default();
        assert!(!places.any(PlaceKind::Server));
        assert!(places.mark(0, PlaceKind::Server, "s", Some(named("One"))));
        assert!(!places.mark(0, PlaceKind::Server, "s", Some(named("One"))));
        assert!(places.mark(1, PlaceKind::Server, "s", Some(named("Two"))));
        assert!(places.mark(0, PlaceKind::Friend, "s", Some(named("Ann"))));
        let names: Vec<_> = places
            .marks(PlaceKind::Server, "s")
            .filter_map(|(_, mark)| mark.name.as_deref())
            .collect();
        assert_eq!(names, ["One", "Two"]);
        assert!(places.any(PlaceKind::Friend) && !places.any(PlaceKind::Home));
        let changes = places.changes();
        assert!(places.mark(1, PlaceKind::Server, "s", Some(PlaceMark::default())));
        assert!(places.changes() > changes);
        assert_eq!(places.marks(PlaceKind::Server, "s").count(), 1);
        assert!(places.clear(0, Some(PlaceKind::Server), None));
        assert!(!places.clear(0, Some(PlaceKind::Server), None));
        assert_eq!(places.marks(PlaceKind::Friend, "s").count(), 1);
        assert!(places.clear(0, None, None));
        assert!(!places.clear_all());
    }

    #[test]
    fn a_full_list_takes_no_new_mark_but_changes_one_it_holds() {
        let mut places = Places::default();
        for n in 0..PLACE_MARKS {
            assert!(places.mark(0, PlaceKind::Friend, &n.to_string(), Some(named("x"))));
        }
        assert!(!places.mark(0, PlaceKind::Friend, "new", Some(named("x"))));
        assert!(places.mark(0, PlaceKind::Friend, "1", Some(named("y"))));
        assert!(places.clear_all());
    }
}
