//! The servers and channels this account uses, as Discord's client counts
//! them to rank places: `FrecencyUserSettings.guild_and_channel_frecency`,
//! in the second settings protobuf, a map from a server's or channel's id to
//! a `FrecencyItem`. Discord's client ranks from the uses alone, working
//! the item's `frecency` and `score` out again. The same protobuf keeps the
//! account's favourite emoji and the emoji it uses, which every client of
//! the account shares.

use base64::Engine;

use crate::settings::{Field, fields, varint};

/// `FrecencyUserSettings.favorite_stickers` (`sticker_ids`, repeated
/// `fixed64`) and `sticker_frecency` (a map from a sticker's id).
const FAVORITE_STICKERS: u64 = 3;
const STICKER_FRECENCY: u64 = 4;
const STICKER_IDS: u64 = 1;
const STICKERS: u64 = 1;
const FAVORITE_EMOJIS: u64 = 5;
const EMOJI_FRECENCY: u64 = 6;
const GUILD_AND_CHANNEL_FRECENCY: u64 = 12;
const EMOJI_REACTION_FRECENCY: u64 = 13;
const GUILD_AND_CHANNELS: u64 = 1;
/// `FavoriteEmojis.emojis` and `EmojiFrecency.emojis`, which both emoji
/// frecencies use.
const EMOJIS: u64 = 1;
/// A map entry's key and value.
const KEY: u64 = 1;
const VALUE: u64 = 2;
/// `FrecencyItem`'s fields.
const TOTAL_USES: u64 = 1;
const RECENT_USES: u64 = 2;

/// How often a place was used: in all, and when lately.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    pub total: u32,
    /// Unix milliseconds, oldest first; Discord's client keeps ten.
    pub recent: Vec<u64>,
}

/// The places used, by server or channel id, in base64 `FrecencyUserSettings`
/// as GET `/users/@me/settings-proto/2` or USER_SETTINGS_PROTO_UPDATE carries
/// them; `None` when they don't say, as a partial update may not.
pub fn read_places(encoded: &str) -> Option<Vec<(String, Uses)>> {
    let data = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let places = fields(&data).find_map(|(number, value)| match value {
        Field::Bytes(bytes) if number == GUILD_AND_CHANNEL_FRECENCY => Some(bytes),
        _ => None,
    })?;
    let mut read = Vec::new();
    for (number, value) in fields(places) {
        let (GUILD_AND_CHANNELS, Field::Bytes(entry)) = (number, value) else {
            continue;
        };
        let mut id = None;
        let mut uses = Uses::default();
        for (number, value) in fields(entry) {
            match (number, value) {
                (KEY, Field::Fixed64(key)) => id = Some(key),
                (VALUE, Field::Bytes(item)) => uses = read_uses(item),
                _ => {}
            }
        }
        if let Some(id) = id {
            read.push((id.to_string(), uses));
        }
    }
    Some(read)
}

/// A `FrecencyItem`'s uses, the recent ones oldest first.
fn read_uses(item: &[u8]) -> Uses {
    let mut uses = Uses::default();
    for (number, value) in fields(item) {
        match (number, value) {
            (TOTAL_USES, Field::Varint(total)) => uses.total = total as u32,
            (RECENT_USES, Field::Varint(at)) => uses.recent.push(at),
            // Packed, as proto3 writes a repeated number.
            (RECENT_USES, Field::Bytes(mut packed)) => {
                while let Some(at) = varint(&mut packed) {
                    uses.recent.push(at);
                }
            }
            _ => {}
        }
    }
    uses.recent.retain(|at| *at > 0);
    uses.recent.sort_unstable();
    uses
}

/// The account's favourite emoji and the emoji it uses, in messages and in
/// reactions, each a custom emoji's id or a Unicode emoji's Discord name, such
/// as `skull_crossbones`; `None` for one the settings leave out, as a partial
/// update does when it didn't change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Emojis {
    /// In the order the account favourited them.
    pub favorites: Option<Vec<String>>,
    pub used: Option<Vec<(String, Uses)>>,
    pub reactions: Option<Vec<(String, Uses)>>,
    /// The favourite stickers' ids, in the order the account favourited them:
    /// the same settings hold them.
    pub sticker_favorites: Option<Vec<String>>,
    /// The stickers used, by id.
    pub stickers_used: Option<Vec<(String, Uses)>>,
}

/// A `FavoriteStickers`' ids, packed as Discord's client writes them or one
/// by one.
fn read_sticker_ids(message: &[u8]) -> Vec<String> {
    let mut ids = Vec::new();
    for (number, value) in fields(message) {
        match (number, value) {
            (STICKER_IDS, Field::Fixed64(id)) => ids.push(id.to_string()),
            (STICKER_IDS, Field::Bytes(packed)) => ids.extend(
                packed
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|id| u64::from_le_bytes(*id).to_string()),
            ),
            _ => {}
        }
    }
    ids
}

/// A `StickerFrecency`'s stickers and their uses, by id.
fn read_sticker_uses(frecency: &[u8]) -> Vec<(String, Uses)> {
    let mut read = Vec::new();
    for (number, value) in fields(frecency) {
        let (STICKERS, Field::Bytes(entry)) = (number, value) else {
            continue;
        };
        let mut id = None;
        let mut uses = Uses::default();
        for (number, value) in fields(entry) {
            match (number, value) {
                (KEY, Field::Fixed64(key)) => id = Some(key),
                (VALUE, Field::Bytes(item)) => uses = read_uses(item),
                _ => {}
            }
        }
        if let Some(id) = id {
            read.push((id.to_string(), uses));
        }
    }
    read
}

/// An `EmojiFrecency`'s emoji and their uses.
fn read_emoji_uses(frecency: &[u8]) -> Vec<(String, Uses)> {
    let mut read = Vec::new();
    for (number, value) in fields(frecency) {
        let (EMOJIS, Field::Bytes(entry)) = (number, value) else {
            continue;
        };
        let mut name = None;
        let mut uses = Uses::default();
        for (number, value) in fields(entry) {
            match (number, value) {
                (KEY, Field::Bytes(key)) => name = String::from_utf8(key.to_vec()).ok(),
                (VALUE, Field::Bytes(item)) => uses = read_uses(item),
                _ => {}
            }
        }
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            read.push((name, uses));
        }
    }
    read
}

/// The favourite and used emoji in base64 `FrecencyUserSettings`, as for
/// [`read_places`]; `None` when it has none of them.
pub fn read_emojis(encoded: &str) -> Option<Emojis> {
    let data = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let mut emojis = Emojis::default();
    for (number, value) in fields(&data) {
        let Field::Bytes(bytes) = value else { continue };
        match number {
            FAVORITE_EMOJIS => {
                emojis.favorites = Some(
                    fields(bytes)
                        .filter_map(|(number, value)| match value {
                            Field::Bytes(name) if number == EMOJIS => {
                                String::from_utf8(name.to_vec()).ok()
                            }
                            _ => None,
                        })
                        .collect(),
                );
            }
            FAVORITE_STICKERS => emojis.sticker_favorites = Some(read_sticker_ids(bytes)),
            STICKER_FRECENCY => emojis.stickers_used = Some(read_sticker_uses(bytes)),
            EMOJI_FRECENCY => emojis.used = Some(read_emoji_uses(bytes)),
            EMOJI_REACTION_FRECENCY => emojis.reactions = Some(read_emoji_uses(bytes)),
            _ => {}
        }
    }
    (emojis != Emojis::default()).then_some(emojis)
}

/// The most favourite stickers Discord's client keeps.
pub const MOST_FAVORITE_STICKERS: usize = 250;

/// The favourite stickers' ids, as base64 `FrecencyUserSettings` holding only
/// them, which a PATCH of `/users/@me/settings-proto/2` puts in place of the
/// old; packed, as Discord's client writes them.
pub fn write_favorite_stickers(favorites: &[String]) -> String {
    let mut ids = Vec::new();
    for id in favorites.iter().filter_map(|id| id.parse::<u64>().ok()) {
        ids.extend(id.to_le_bytes());
    }
    let mut message = Vec::new();
    if !ids.is_empty() {
        crate::settings::put_bytes(&mut message, STICKER_IDS, &ids);
    }
    let mut settings = Vec::new();
    crate::settings::put_bytes(&mut settings, FAVORITE_STICKERS, &message);
    base64::engine::general_purpose::STANDARD.encode(settings)
}

/// The most favourite emoji Discord's client keeps.
pub const MOST_FAVORITE_EMOJIS: usize = 250;

/// The favourite emoji, each a custom emoji's id or a Unicode emoji's Discord
/// name, as base64 `FrecencyUserSettings` holding only them, which a PATCH of
/// `/users/@me/settings-proto/2` puts in place of the old.
pub fn write_favorite_emojis(favorites: &[String]) -> String {
    let mut message = Vec::new();
    for name in favorites {
        crate::settings::put_bytes(&mut message, EMOJIS, name.as_bytes());
    }
    let mut settings = Vec::new();
    crate::settings::put_bytes(&mut settings, FAVORITE_EMOJIS, &message);
    base64::engine::general_purpose::STANDARD.encode(settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::put_bytes;

    #[test]
    fn writes_the_favourite_emoji_as_it_reads_them() {
        let favorites = vec![
            "1400000000000000300".to_owned(),
            "skull_crossbones".to_owned(),
        ];
        let read = read_emojis(&write_favorite_emojis(&favorites)).expect("they read back");
        assert_eq!(read.favorites, Some(favorites));
        // Only the favourites: the uses aren't said, so a PATCH leaves them.
        assert_eq!((read.used, read.reactions), (None, None));
        // None at all is said too, as an empty list.
        let none = base64::engine::general_purpose::STANDARD
            .decode(write_favorite_emojis(&[]))
            .unwrap();
        assert_eq!(none, [(FAVORITE_EMOJIS << 3 | 2) as u8, 0]);
    }

    #[test]
    fn reads_the_places_used_and_when() {
        let mut item = vec![(TOTAL_USES << 3) as u8, 7];
        let mut packed = Vec::new();
        for at in [1_700_000_000_000u64, 1_600_000_000_000, 0] {
            crate::settings::put_varint(&mut packed, at);
        }
        put_bytes(&mut item, RECENT_USES, &packed);
        let mut entry = vec![(KEY << 3 | 1) as u8];
        entry.extend(81_384_788_765_712_384u64.to_le_bytes());
        put_bytes(&mut entry, VALUE, &item);
        let mut map = Vec::new();
        put_bytes(&mut map, GUILD_AND_CHANNELS, &entry);
        let mut settings = Vec::new();
        put_bytes(&mut settings, GUILD_AND_CHANNEL_FRECENCY, &map);
        let encoded = base64::engine::general_purpose::STANDARD.encode(settings);
        assert_eq!(
            read_places(&encoded),
            Some(vec![(
                "81384788765712384".into(),
                Uses {
                    total: 7,
                    recent: vec![1_600_000_000_000, 1_700_000_000_000],
                }
            )])
        );
        assert_eq!(read_places(""), None, "an update without them");
    }

    #[test]
    fn reads_the_favourite_and_used_emoji() {
        let mut favorites = Vec::new();
        put_bytes(&mut favorites, EMOJIS, b"skull_crossbones");
        put_bytes(&mut favorites, EMOJIS, b"1234567890");
        let mut item = vec![(TOTAL_USES << 3) as u8, 3];
        let mut packed = Vec::new();
        crate::settings::put_varint(&mut packed, 1_700_000_000_000);
        put_bytes(&mut item, RECENT_USES, &packed);
        let mut entry = Vec::new();
        put_bytes(&mut entry, KEY, b"joy");
        put_bytes(&mut entry, VALUE, &item);
        let mut used = Vec::new();
        put_bytes(&mut used, EMOJIS, &entry);
        let mut settings = Vec::new();
        put_bytes(&mut settings, FAVORITE_EMOJIS, &favorites);
        put_bytes(&mut settings, EMOJI_FRECENCY, &used);
        put_bytes(&mut settings, EMOJI_REACTION_FRECENCY, &used);
        let encoded = base64::engine::general_purpose::STANDARD.encode(settings);
        let joy = vec![(
            "joy".to_owned(),
            Uses {
                total: 3,
                recent: vec![1_700_000_000_000],
            },
        )];
        assert_eq!(
            read_emojis(&encoded),
            Some(Emojis {
                favorites: Some(vec!["skull_crossbones".into(), "1234567890".into()]),
                used: Some(joy.clone()),
                reactions: Some(joy),
                ..Emojis::default()
            })
        );
        assert_eq!(read_emojis(""), None, "an update without them");
        // A partial update leaves out what didn't change.
        let mut only = Vec::new();
        put_bytes(&mut only, FAVORITE_EMOJIS, &favorites);
        let only = base64::engine::general_purpose::STANDARD.encode(only);
        assert_eq!(read_emojis(&only).unwrap().used, None);
    }

    #[test]
    fn reads_and_writes_the_favourite_and_used_stickers() {
        let ids = vec!["749044136589393960".to_owned(), "5".to_owned()];
        let read = read_emojis(&write_favorite_stickers(&ids)).expect("they read back");
        assert_eq!(read.sticker_favorites, Some(ids));
        assert_eq!(read.stickers_used, None, "a PATCH leaves the uses");
        // Written one by one, as an older client may.
        let mut message = Vec::new();
        crate::settings::put_fixed64(&mut message, STICKER_IDS, 7);
        let mut settings = Vec::new();
        put_bytes(&mut settings, FAVORITE_STICKERS, &message);
        let encoded = base64::engine::general_purpose::STANDARD.encode(settings);
        assert_eq!(
            read_emojis(&encoded).unwrap().sticker_favorites,
            Some(vec!["7".to_owned()])
        );
        // Used: a map from a sticker's id to its FrecencyItem.
        let mut item = vec![(TOTAL_USES << 3) as u8, 4];
        let mut packed = Vec::new();
        crate::settings::put_varint(&mut packed, 1_700_000_000_000);
        put_bytes(&mut item, RECENT_USES, &packed);
        let mut entry = vec![(KEY << 3 | 1) as u8];
        entry.extend(749_044_136_589_393_960u64.to_le_bytes());
        put_bytes(&mut entry, VALUE, &item);
        let mut used = Vec::new();
        put_bytes(&mut used, STICKERS, &entry);
        let mut settings = Vec::new();
        put_bytes(&mut settings, STICKER_FRECENCY, &used);
        let encoded = base64::engine::general_purpose::STANDARD.encode(settings);
        assert_eq!(
            read_emojis(&encoded).unwrap().stickers_used,
            Some(vec![(
                "749044136589393960".to_owned(),
                Uses {
                    total: 4,
                    recent: vec![1_700_000_000_000],
                }
            )])
        );
    }
}
