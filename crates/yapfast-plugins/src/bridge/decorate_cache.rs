//! What each plugin answered about each message on screen, so a row that
//! scrolls back into view costs a lookup and not a call into a guest.
//!
//! An answer is filed under the plugin, the version of it that answered, the
//! message and a hash of what the plugin was allowed to see. A new
//! version of the plugin — an update, a folder plugin's rebuild — and an edit
//! of the message each make a key nothing was filed under, so the plugin is
//! asked again; a settings change forgets the plugin's answers, since a
//! translator's target language is a setting. Anything else is answered from
//! here, and handed to the interface the way a fresh answer is, because the
//! interface keeps fewer decorations than this does and may have let one go.

use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use yapfast_plugin_api::PluginId;
use yapfast_plugin_api::message::DecorateRequest;

use crate::slots;

/// How many (plugin, message) answers are kept, the least recently asked
/// going first: four screenfuls each for a handful of plugins.
pub(crate) const DECORATE_CACHE: usize = 2048;

/// How long a question stays out before a pass asks it again: an answer that
/// never came — a deadline, a refused tree, a helper that went away — must not
/// leave the row plain for good.
pub(crate) const ASK_AGAIN: Duration = Duration::from_secs(2);

/// Where one answer is filed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    plugin: PluginId,
    message: String,
}

/// One answer, or the question still out.
#[derive(Clone, Debug)]
struct Kept {
    /// The plugin's version and module, hashed: an update is a new key.
    version: u64,
    content: u64,
    /// Position of the latest lookup in the eviction queue.
    last: u64,
    /// `None` while the plugin hasn't answered yet; `Some(None)` for an answer
    /// that drew nothing, which is kept so it isn't asked again.
    answer: Option<Option<slots::Output>>,
    /// When it was asked.
    asked: Instant,
}

/// What a pass over the rows on screen should do about one (plugin, row).
#[derive(Debug, PartialEq)]
pub(crate) enum Look {
    /// Nothing is kept for it: ask the plugin.
    Ask,
    /// The plugin was asked and hasn't answered: nothing to do.
    Waiting,
    /// The answer is kept: hand it to the interface again.
    Answered(Option<Box<slots::Output>>),
}

#[derive(Debug, Default)]
pub(crate) struct DecorateCache {
    kept: HashMap<Key, Kept>,
    /// Oldest first; a key may appear more than once, and only its last place
    /// counts, which keeps a lookup from walking the queue.
    order: VecDeque<(u64, Key)>,
    next: u64,
    /// The rows each plugin's last answer drew something on, which an empty
    /// answer has to take back. Kept apart from the answers: a setting change
    /// forgets those, and the interface still shows what they drew.
    drawn: std::collections::HashSet<Key>,
}

/// How many drawn rows are remembered; past it, the oldest are not told
/// apart (they keep what they drew until they are asked about again).
const DRAWN: usize = 4096;

/// A plugin's version key: its manifest version and the module that runs.
pub(crate) fn version_key(version: &str, module: Option<&str>) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    version.hash(&mut hasher);
    module.hash(&mut hasher);
    hasher.finish()
}

/// The message and the fields visible to one decorator. Both the throttle
/// and the answer cache must notice a changed row, including its grouping.
#[derive(Clone, Copy, Hash)]
pub(super) struct RowKey<'a> {
    message: &'a str,
    content: u64,
}

impl<'a> RowKey<'a> {
    pub(super) fn new(row: &'a DecorateRequest, reads: bool) -> Self {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        row.room.hash(&mut hash);
        row.author.hash(&mut hash);
        row.author_name.hash(&mut hash);
        row.own.hash(&mut hash);
        row.pinned.hash(&mut hash);
        row.stickers.hash(&mut hash);
        row.previous_message.hash(&mut hash);
        row.previous_author.hash(&mut hash);
        row.first_of_group.hash(&mut hash);
        reads.hash(&mut hash);
        if reads {
            row.body.hash(&mut hash);
            row.body_raw.hash(&mut hash);
        }
        Self {
            message: &row.message,
            content: hash.finish(),
        }
    }
}

impl DecorateCache {
    /// What to do about `plugin` and `row`, and the question filed as asked
    /// when the answer is to ask.
    pub(super) fn look(&mut self, plugin: &PluginId, version: u64, row: RowKey<'_>) -> Look {
        let key = Key {
            plugin: plugin.clone(),
            message: row.message.to_owned(),
        };
        let last = self.next;
        self.next = last.wrapping_add(1);
        let look = match self.kept.get_mut(&key) {
            Some(kept)
                if kept.version == version
                    && kept.content == row.content
                    && (kept.answer.is_some() || kept.asked.elapsed() < ASK_AGAIN) =>
            {
                kept.last = last;
                match &kept.answer {
                    None => Look::Waiting,
                    Some(answer) => Look::Answered(answer.clone().map(Box::new)),
                }
            }
            _ => {
                self.kept.insert(
                    key.clone(),
                    Kept {
                        version,
                        content: row.content,
                        last,
                        answer: None,
                        asked: Instant::now(),
                    },
                );
                Look::Ask
            }
        };
        self.order.push_back((last, key));
        self.trim();
        look
    }

    /// Files a plugin's answer about a message it was asked about. An answer
    /// for a question nobody filed — the cache let it go, or a settings change
    /// forgot it — is not kept, and is still drawn.
    pub(crate) fn answered(
        &mut self,
        plugin: &PluginId,
        message: &str,
        answer: Option<slots::Output>,
    ) {
        let key = Key {
            plugin: plugin.clone(),
            message: message.to_owned(),
        };
        if let Some(kept) = self.kept.get_mut(&key) {
            kept.answer = Some(answer);
        }
    }

    /// Notes whether `plugin`'s answer for `message` drew anything, and says
    /// whether it drew there before: an empty answer then takes that back.
    pub(crate) fn drew(&mut self, plugin: &PluginId, message: &str, drawn: bool) -> bool {
        let key = Key {
            plugin: plugin.clone(),
            message: message.to_owned(),
        };
        if drawn {
            if self.drawn.len() >= DRAWN {
                self.drawn.clear();
            }
            !self.drawn.insert(key)
        } else {
            self.drawn.remove(&key)
        }
    }

    /// Forgets every answer of one plugin: its settings changed, or it went.
    pub(crate) fn forget(&mut self, plugin: &PluginId) {
        self.kept.retain(|key, _| &key.plugin != plugin);
        self.order.retain(|(_, key)| &key.plugin != plugin);
    }

    fn trim(&mut self) {
        // Repeated hits leave older entries behind. Keep the latest in
        // place, without cloning keys into another queue or a temporary set.
        if self.order.len() > DECORATE_CACHE * 4 {
            self.order
                .retain(|(at, key)| self.kept.get(key).is_some_and(|kept| kept.last == *at));
        }
        while self.kept.len() > DECORATE_CACHE {
            let Some((at, key)) = self.order.pop_front() else {
                break;
            };
            if self.kept.get(&key).is_some_and(|kept| kept.last == at) {
                self.kept.remove(&key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row<'a>(message: &'a str, body: &str) -> RowKey<'a> {
        let request = DecorateRequest {
            room: "room-1".into(),
            message: message.into(),
            author: "person-1".into(),
            body: body.into(),
            own: false,
            pinned: false,
            stickers: Vec::new(),
            ..Default::default()
        };
        RowKey {
            message,
            content: RowKey::new(&request, true).content,
        }
    }

    fn plugin() -> PluginId {
        PluginId::parse("dev.local.translate").expect("an id")
    }

    #[test]
    fn a_row_is_asked_once_per_plugin_version_and_text() {
        let mut cache = DecorateCache::default();
        let v1 = version_key("1.0.0", Some("aa"));
        assert_eq!(cache.look(&plugin(), v1, row("m1", "hola")), Look::Ask);
        assert_eq!(
            cache.look(&plugin(), v1, row("m1", "hola")),
            Look::Waiting,
            "asked and not answered yet"
        );
        cache.answered(&plugin(), "m1", None);
        assert_eq!(
            cache.look(&plugin(), v1, row("m1", "hola")),
            Look::Answered(None),
            "an answer of nothing is kept too"
        );
        assert_eq!(
            cache.look(&plugin(), v1, row("m1", "hola, editado")),
            Look::Ask,
            "an edit asks again"
        );
        cache.answered(&plugin(), "m1", None);
        let v2 = version_key("1.0.1", Some("bb"));
        assert_eq!(
            cache.look(&plugin(), v2, row("m1", "hola, editado")),
            Look::Ask,
            "a new version asks again"
        );
    }

    #[test]
    fn a_settings_change_forgets_a_plugin_s_answers_and_no_one_else_s() {
        let mut cache = DecorateCache::default();
        let other = PluginId::parse("dev.local.other").expect("an id");
        let v = version_key("1.0.0", None);
        cache.look(&plugin(), v, row("m1", "a"));
        cache.answered(&plugin(), "m1", None);
        cache.look(&other, v, row("m1", "a"));
        cache.answered(&other, "m1", None);
        cache.forget(&plugin());
        assert_eq!(cache.look(&plugin(), v, row("m1", "a")), Look::Ask);
        assert_eq!(cache.look(&other, v, row("m1", "a")), Look::Answered(None));
    }

    #[test]
    fn the_cache_keeps_at_most_its_size() {
        let mut cache = DecorateCache::default();
        let v = version_key("1.0.0", None);
        for at in 0..DECORATE_CACHE {
            let message = format!("m{at}");
            cache.look(&plugin(), v, row(&message, "x"));
            cache.answered(&plugin(), &message, None);
        }
        for _ in 0..DECORATE_CACHE * 4 {
            assert_eq!(
                cache.look(&plugin(), v, row("m0", "x")),
                Look::Answered(None)
            );
        }
        cache.look(&plugin(), v, row("new", "x"));
        assert_eq!(cache.kept.len(), DECORATE_CACHE);
        assert_eq!(
            cache.look(&plugin(), v, row("m0", "x")),
            Look::Answered(None)
        );
        assert_eq!(
            cache.look(&plugin(), v, row("m1", "x")),
            Look::Ask,
            "the oldest went first"
        );
    }
}
