//! The one shape each kind of id takes on its way to a plugin, and the other
//! shapes a call takes from one ([`accept`]).
//!
//! Every event, menu target, slot subject, request and answer names a thing
//! of one kind the same way (`docs/plugins/abi.md`, "Ids"):
//!
//! | Kind | Sent as | Also taken |
//! | --- | --- | --- |
//! | person | a bare Discord snowflake, or a Matrix id `@name:server` | `discord:<id>`, `<@id>`, `<@!id>` |
//! | the account | its person id, as above | the old `Discord` |
//! | server | a bare guild snowflake | `discord:<guild>` |
//! | room | `discord:<guild>:<channel>`, `discord:@me:<channel>` for a DM, or a Matrix room id | |
//! | message | `d:<snowflake>` (Matrix `e:`/`t:`) | a bare snowflake, and an own message's `n:<nonce>` row id where the room is on screen |
//! | attachment | `<message>:<index>`, `d:<snowflake>:0` | `<snowflake>:<index>` |
//! | emoji | `name:id` for a custom one, the character itself for unicode | `<:name:id>`, `<a:name:id>`, `a:name:id`, and `:name:` where the host knows the name |
//! | role | a bare role snowflake; a role's menu target is `<server>:<role>` | `discord:<role>` |
//!
//! A plugin compares ids as sent; this module is what lets an older plugin
//! that kept another shape keep working.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A person by the id every surface sends: `discord:<id>`, `<@id>` and
/// `<@!id>` become the bare snowflake, and anything else (a Matrix id, a bare
/// snowflake) is already that.
pub fn person(id: &str) -> &str {
    let id = id.trim();
    if let Some(inner) = id
        .strip_prefix("<@")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        let inner = inner.strip_prefix('!').unwrap_or(inner);
        if snowflake(inner) {
            return inner;
        }
    }
    match id.strip_prefix("discord:") {
        Some(bare) if snowflake(bare) => bare,
        _ => id,
    }
}

/// A server by the id every surface sends: `discord:<guild>` becomes the
/// bare guild.
pub fn server(id: &str) -> &str {
    let id = id.trim();
    match id.strip_prefix("discord:") {
        Some(bare) if snowflake(bare) => bare,
        _ => id,
    }
}

/// Whether text is a Discord snowflake: digits only.
pub fn snowflake(text: &str) -> bool {
    !text.is_empty() && text.len() <= 20 && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// A custom emoji, or a unicode one, as an emoji's menu target, a reaction
/// and a pick describe it beside its id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmojiView {
    /// `name:id` for a custom emoji, the character for a unicode one: the
    /// emoji's one id, which `messages.react` takes.
    pub key: String,
    /// The custom emoji's snowflake; none for a unicode one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Its name, without colons, or the character.
    pub name: String,
    #[serde(default)]
    pub animated: bool,
    /// Its picture on Discord's CDN, for a custom one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl EmojiView {
    /// A custom emoji by its name and snowflake.
    pub fn custom(name: &str, id: &str, animated: bool) -> EmojiView {
        EmojiView {
            key: format!("{name}:{id}"),
            id: Some(id.to_owned()),
            name: name.to_owned(),
            animated,
            url: Some(emoji_url(id, animated)),
        }
    }

    /// A unicode emoji.
    pub fn unicode(character: &str) -> EmojiView {
        EmojiView {
            key: character.to_owned(),
            name: character.to_owned(),
            ..EmojiView::default()
        }
    }

    /// Discord's markup for it in a message, `<:name:id>`, `<a:name:id>`, or
    /// the character.
    pub fn markup(&self) -> String {
        match &self.id {
            Some(id) if self.animated => format!("<a:{}:{id}>", self.name),
            Some(id) => format!("<:{}:{id}>", self.name),
            None => self.key.clone(),
        }
    }
}

/// A custom emoji's picture on Discord's CDN: a GIF for an animated one, a
/// PNG for a still one, as Discord's client asks.
pub fn emoji_url(id: &str, animated: bool) -> String {
    let kind = if animated { "gif" } else { "png" };
    format!("https://cdn.discordapp.com/emojis/{id}.{kind}")
}

/// An emoji named by any of the shapes [`EmojiView::key`], markup or a pick
/// use: `name:id`, `a:name:id`, `<:name:id>` and `<a:name:id>` are a custom
/// one. `None` for `:name:`, which says no id, and for nothing at all; any
/// other text is taken as a unicode emoji.
pub fn emoji(text: &str) -> Option<EmojiView> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let inner = text
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
        .unwrap_or(text);
    // `a:` says it moves only before a name and an id: `a:<id>` alone is the
    // emoji named `a`.
    let (animated, inner) = match inner.strip_prefix("a:") {
        Some(rest) if rest.contains(':') => (true, rest),
        _ => (false, inner.strip_prefix(':').unwrap_or(inner)),
    };
    if let Some((name, id)) = inner.rsplit_once(':')
        && !name.is_empty()
        && snowflake(id)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'~')
    {
        return Some(EmojiView::custom(name, id, animated));
    }
    if text.len() > 2 && text.starts_with(':') && text.ends_with(':') {
        return None;
    }
    Some(EmojiView::unicode(text))
}

/// The keys of a call's payload that name a person, and those that name a
/// server: each takes the other shapes the table above lists.
const PERSON_KEYS: &[&str] = &["person", "user", "member", "people", "users", "members"];
const SERVER_KEYS: &[&str] = &["server", "guild", "servers"];

/// A call's payload with its people and servers in the shape every surface
/// sends, so a plugin that kept `discord:<id>` from an older build, or a
/// mention's `<@id>`, reaches the same person or server: the top level's
/// `person`, `user`, `member` (and their lists), `server`, `guild` and
/// `servers`. Anything else is left as the plugin wrote it.
pub fn accept(payload: &mut Value) {
    let Value::Object(fields) = payload else {
        return;
    };
    for (key, value) in fields.iter_mut() {
        let shape: fn(&str) -> &str = if PERSON_KEYS.contains(&key.as_str()) {
            person
        } else if SERVER_KEYS.contains(&key.as_str()) {
            server
        } else {
            continue;
        };
        match value {
            Value::String(id) => {
                let canonical = shape(id);
                if canonical != id {
                    *id = canonical.to_owned();
                }
            }
            Value::Array(ids) => {
                for id in ids {
                    if let Value::String(id) = id {
                        let canonical = shape(id);
                        if canonical != id {
                            *id = canonical.to_owned();
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_takes_every_shape_a_plugin_kept() {
        for shape in [
            "1206166457415639041",
            "discord:1206166457415639041",
            "<@1206166457415639041>",
            "<@!1206166457415639041>",
        ] {
            assert_eq!(person(shape), "1206166457415639041", "{shape}");
        }
        assert_eq!(person("@ann:matrix.org"), "@ann:matrix.org");
        assert_eq!(person("<@&1>"), "<@&1>", "a role's mention is no person");
        assert_eq!(person("discord:1:2"), "discord:1:2", "a room is no person");
    }

    #[test]
    fn a_server_takes_its_prefixed_shape() {
        assert_eq!(server("discord:81384788765712384"), "81384788765712384");
        assert_eq!(server("81384788765712384"), "81384788765712384");
        assert_eq!(server("discord:1:2"), "discord:1:2");
    }

    #[test]
    fn an_emoji_takes_markup_keys_and_characters() {
        let pog = emoji("<a:pog:123>").expect("markup");
        assert_eq!(pog.key, "pog:123");
        assert!(pog.animated);
        assert_eq!(
            pog.url.as_deref(),
            Some("https://cdn.discordapp.com/emojis/123.gif")
        );
        assert_eq!(pog.markup(), "<a:pog:123>");
        for shape in ["pog:123", "<:pog:123>", ":pog:123"] {
            let still = emoji(shape).expect(shape);
            assert_eq!(still.key, "pog:123", "{shape}");
            assert!(!still.animated);
        }
        assert_eq!(emoji("a:pog:123").map(|view| view.animated), Some(true));
        // An emoji named `a`: one colon is a name and an id, never the prefix.
        for shape in [
            "a:1500000000000000444",
            "<:a:1500000000000000444>",
            ":a:1500000000000000444",
        ] {
            let named = emoji(shape).expect(shape);
            assert_eq!(
                (named.name.as_str(), named.animated),
                ("a", false),
                "{shape}"
            );
            assert_eq!(named.key, "a:1500000000000000444", "{shape}");
        }
        let moving = emoji("<a:a:1500000000000000444>").expect("an animated `a`");
        assert_eq!((moving.name.as_str(), moving.animated), ("a", true));
        assert_eq!(emoji(":pog:"), None, "a name alone says no id");
        assert_eq!(emoji("😀").map(|view| view.key), Some("😀".to_owned()));
        assert_eq!(emoji(""), None);
    }

    #[test]
    fn a_payload_is_given_the_shapes_every_surface_sends() {
        let mut payload = serde_json::json!({
            "person": "discord:11",
            "server": "discord:22",
            "people": ["<@33>", "44"],
            "room": "discord:22:55",
            "message": "d:66",
        });
        accept(&mut payload);
        assert_eq!(
            payload,
            serde_json::json!({
                "person": "11",
                "server": "22",
                "people": ["33", "44"],
                "room": "discord:22:55",
                "message": "d:66",
            })
        );
    }
}
