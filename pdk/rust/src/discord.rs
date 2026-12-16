//! Discord's own things a plugin asks about or acts on as the person: an
//! invite, and the person's own moderation and server folders.
//!
//! Each is something Yapfast already does for the person, with its own token,
//! its rate limiter and the person's own Discord permissions: a plugin names
//! what it wants and never reaches Discord itself.
//!
//! And Discord's own text, from the ids Yapfast hands a plugin: mentions,
//! message links, emoji markup and timestamps ([`user_mention`],
//! [`message_link`], [`Emoji`], [`timestamp`]), so a plugin never writes an
//! internal id where Discord wants its own. Every surface sends one shape of
//! each id (`docs/plugins/abi.md`, "Ids"); these take the older shapes too.

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::call::{self, Pending};
use crate::wire::method;

/// What an invite shows before joining by it, as `discord.invite` answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    pub code: String,
    /// The server, by its id as `servers.list` names it.
    pub server: String,
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    /// The channel joining lands in, by its room id.
    pub room: String,
    pub channel: String,
    #[serde(default)]
    pub voice: bool,
    #[serde(default)]
    pub members: Option<u64>,
    #[serde(default)]
    pub online: Option<u64>,
    /// This account is in the server already.
    #[serde(default)]
    pub member: bool,
}

/// Looks up an invite by its code or a link holding one: `servers.read`,
/// answered later as an [`Invite`].
pub fn invite(code: &str) -> Result<Pending> {
    crate::account::ask(method::DISCORD_INVITE, serde_json::json!({ "code": code }))
}

/// Opens an invite as a click on its link does: the server for a member, else
/// Yapfast's Join a Server dialog showing it. Needs a recent click.
pub fn open_invite(code: &str) -> Result<()> {
    call::ok(method::UI_OPEN_INVITE, serde_json::json!({ "code": code }))?;
    Ok(())
}

/// A folder of servers on the rail: its id (none for one to make), name,
/// colour (`#rrggbb`) and whether it is open in the rail (as
/// `servers.folders` answers; `servers.arrange` ignores it).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<bool>,
}

/// One place in the rail's server list: a folder and its servers, or one
/// server on its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RailEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<Folder>,
    pub servers: Vec<String>,
}

/// A room the sidebar lists, or a Discord category by its id (`category`
/// true, with its name): `rooms.get`, `servers.read`. `None` for one it
/// doesn't list.
pub fn room(id: &str) -> Result<Option<crate::wire::RoomView>> {
    let value = call::ok(method::ROOMS_GET, serde_json::json!({ "room": id }))?;
    serde_json::from_value(value).map_err(|error| crate::Error::msg(error.to_string()))
}

/// A page of a conversation's messages, oldest first, at most `limit` (100
/// at most): `messages.history`, with `messages.read`. `before` a message's
/// id pages back; `after` one pages forward from it, asked of Discord, and
/// `after` `"0"` gives the conversation's first messages. The answer is `Ok`
/// with the page, or `Pending` for a page Discord answers later.
pub fn history(
    room: &str,
    before: Option<&str>,
    after: Option<&str>,
    limit: Option<usize>,
) -> Result<crate::wire::HostReturn> {
    call::send(
        method::MESSAGES_HISTORY,
        serde_json::json!({ "room": room, "before": before, "after": after, "limit": limit }),
    )
}

/// The rooms the sidebar lists, in its order, at most `limit` (200 at most):
/// `rooms.list`, with `group`, `category_id`, `category_name`, `unread`,
/// `mentions` and `muted`.
pub fn rooms(limit: Option<usize>) -> Result<Vec<crate::wire::RoomView>> {
    let value = call::ok(method::ROOMS_LIST, serde_json::json!({ "limit": limit }))?;
    serde_json::from_value(value).map_err(|error| crate::Error::msg(error.to_string()))
}

/// The rail's server list as Discord's settings keep it: `servers.read`.
pub fn folders() -> Result<Vec<RailEntry>> {
    let value = call::ok(method::SERVERS_FOLDERS, serde_json::json!({}))?;
    serde_json::from_value(value).map_err(|error| crate::Error::msg(error.to_string()))
}

/// Writes the whole server list back, moved, renamed or recoloured, as
/// Discord's settings keep it, everywhere the account is signed in; a server
/// left out keeps a place of its own at the end. `servers.arrange`, answered
/// later.
pub fn arrange(entries: &[RailEntry]) -> Result<Pending> {
    crate::account::ask(
        method::SERVERS_ARRANGE,
        serde_json::json!({ "entries": entries }),
    )
}

/// What `discord.moderate` does to a member, with what each needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moderation {
    Timeout { minutes: u64 },
    EndTimeout,
    Kick,
    Ban { delete_seconds: u32 },
    Unban,
    AddRole { role: String },
    RemoveRole { role: String },
    Mute(bool),
    Deafen(bool),
    Move { channel: String },
    Disconnect,
}

/// Moderates a member of `server` as the account: Discord's own permissions
/// decide whether it happens. `servers.manage`, answered later.
pub fn moderate(server: &str, person: &str, what: &Moderation, reason: &str) -> Result<Pending> {
    let mut payload = serde_json::json!({ "server": server, "person": person, "reason": reason });
    let action = match what {
        Moderation::Timeout { minutes } => {
            payload["minutes"] = (*minutes).into();
            "timeout"
        }
        Moderation::EndTimeout => "end_timeout",
        Moderation::Kick => "kick",
        Moderation::Ban { delete_seconds } => {
            payload["delete_seconds"] = (*delete_seconds).into();
            "ban"
        }
        Moderation::Unban => "unban",
        Moderation::AddRole { role } => {
            payload["role"] = role.as_str().into();
            "add_role"
        }
        Moderation::RemoveRole { role } => {
            payload["role"] = role.as_str().into();
            "remove_role"
        }
        Moderation::Mute(true) => "mute",
        Moderation::Mute(false) => "unmute",
        Moderation::Deafen(true) => "deafen",
        Moderation::Deafen(false) => "undeafen",
        Moderation::Move { channel } => {
            payload["channel"] = channel.as_str().into();
            "move"
        }
        Moderation::Disconnect => "disconnect",
    };
    payload["action"] = action.into();
    crate::account::ask(method::DISCORD_MODERATE, payload)
}

/// Whether text is a Discord snowflake: digits only.
pub fn is_snowflake(text: &str) -> bool {
    !text.is_empty() && text.len() <= 20 && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// A person by the id every surface sends, the bare snowflake: from
/// `discord:<id>`, `<@id>` or `<@!id>` as an older build or a mention gives
/// one. A Matrix id, or anything else, comes back as it is.
pub fn person_id(id: &str) -> &str {
    let id = id.trim();
    if let Some(inner) = id
        .strip_prefix("<@")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        let inner = inner.strip_prefix('!').unwrap_or(inner);
        if is_snowflake(inner) {
            return inner;
        }
    }
    match id.strip_prefix("discord:") {
        Some(bare) if is_snowflake(bare) => bare,
        _ => id,
    }
}

/// A server by the id every surface sends, the bare guild, from
/// `discord:<guild>` too.
pub fn server_id(id: &str) -> &str {
    let id = id.trim();
    match id.strip_prefix("discord:") {
        Some(bare) if is_snowflake(bare) => bare,
        _ => id,
    }
}

/// A Discord room id, `discord:<server>:<channel>`, as its server and
/// channel; a DM's server is `@me`.
pub fn room_parts(room: &str) -> Option<(&str, &str)> {
    let (server, channel) = room.strip_prefix("discord:")?.split_once(':')?;
    (!server.is_empty() && is_snowflake(channel)).then_some((server, channel))
}

/// Whether a room is a DM or a group DM.
pub fn is_dm(room: &str) -> bool {
    room_parts(room).is_some_and(|(server, _)| server == "@me")
}

/// A message's own Discord id, from `d:<id>` or a bare one; none for an own
/// message's `n:<nonce>`, which Discord hasn't named.
pub fn message_id(message: &str) -> Option<&str> {
    let message = message.trim();
    let id = message.strip_prefix("d:").unwrap_or(message);
    is_snowflake(id).then_some(id)
}

/// A person's mention as Discord writes it, `<@id>`, from any id Yapfast
/// hands a plugin (`1234`, `discord:1234`, `<@!1234>`). A Matrix id is its own
/// mention. `None` for anything else, so a caller falls back to the plain
/// name instead of sending an internal id.
pub fn user_mention(person: &str) -> Option<String> {
    let id = person_id(person);
    if id.starts_with('@') && id.contains(':') {
        return Some(id.to_owned());
    }
    is_snowflake(id).then(|| format!("<@{id}>"))
}

/// A channel's mention, `<#channel>`, from a room id or a bare channel id.
pub fn channel_mention(room: &str) -> Option<String> {
    let channel = room_parts(room).map_or(room.trim(), |(_, channel)| channel);
    is_snowflake(channel).then(|| format!("<#{channel}>"))
}

/// A role's mention, `<@&role>`, from a role's id or a role menu's target,
/// `<server>:<role>`.
pub fn role_mention(role: &str) -> Option<String> {
    let role = role_target(role).1;
    let role = role.strip_prefix("discord:").unwrap_or(role);
    is_snowflake(role).then(|| format!("<@&{role}>"))
}

/// A role menu's target, `<server>:<role>` while a server is open, the
/// role's id alone otherwise: the server (when it says one) and the role.
pub fn role_target(target: &str) -> (Option<&str>, &str) {
    match target.split_once(':') {
        Some((server, role)) if is_snowflake(server) && is_snowflake(role) => (Some(server), role),
        _ => (None, target),
    }
}

/// A message's link as Discord writes it,
/// `https://discord.com/channels/<server or @me>/<channel>/<message>`, from
/// a room id and a message id (`d:<id>` or bare). `None` for an own message's
/// `n:<nonce>`, which names no message on Discord.
pub fn message_link(room: &str, message: &str) -> Option<String> {
    let (server, channel) = room_parts(room)?;
    let message = message_id(message)?;
    Some(format!(
        "https://discord.com/channels/{server}/{channel}/{message}"
    ))
}

/// A channel's link, `https://discord.com/channels/<server or @me>/<channel>`.
pub fn channel_link(room: &str) -> Option<String> {
    let (server, channel) = room_parts(room)?;
    Some(format!("https://discord.com/channels/{server}/{channel}"))
}

/// One of Discord's timestamp styles: `t` 16:20, `T` 16:20:30, `d`
/// 20/04/2021, `D` 20 April 2021, `f` both (Discord's default), `F` with the
/// weekday, `R` "2 months ago".
pub const TIMESTAMP_STYLES: &[char] = &['t', 'T', 'd', 'D', 'f', 'F', 'R'];

/// Discord's timestamp markup, `<t:unix:style>`, which every client shows in
/// its reader's own time zone; `None` style is Discord's default, `f`.
pub fn timestamp(unix_seconds: i64, style: Option<char>) -> String {
    match style.filter(|style| TIMESTAMP_STYLES.contains(style)) {
        Some(style) => format!("<t:{unix_seconds}:{style}>"),
        None => format!("<t:{unix_seconds}>"),
    }
}

/// When a snowflake was made, in Unix milliseconds: a message's id says
/// when it was sent, a person's when the account was made.
pub fn snowflake_ms(id: &str) -> Option<u64> {
    const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;
    let id: u64 = message_id(id).unwrap_or(person_id(id)).parse().ok()?;
    Some((id >> 22) + DISCORD_EPOCH_MS)
}

/// An emoji as Yapfast names one: `key` is its one id, `name:id` for a
/// custom emoji and the character for a unicode one, which `react` and
/// every event use.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Emoji {
    pub key: String,
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub animated: bool,
    #[serde(default)]
    pub url: Option<String>,
}

impl Emoji {
    /// An emoji from any of the shapes Yapfast or Discord write one in:
    /// `name:id`, `a:name:id`, `<:name:id>`, `<a:name:id>`, or the
    /// character. `None` for `:name:`, which says no id, and for nothing.
    pub fn parse(text: &str) -> Option<Emoji> {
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
            && is_snowflake(id)
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'~')
        {
            return Some(Emoji::custom(name, id, animated));
        }
        if text.len() > 2 && text.starts_with(':') && text.ends_with(':') {
            return None;
        }
        Some(Emoji {
            key: text.to_owned(),
            name: text.to_owned(),
            ..Emoji::default()
        })
    }

    /// A custom emoji by its name and id.
    pub fn custom(name: &str, id: &str, animated: bool) -> Emoji {
        Emoji {
            key: format!("{name}:{id}"),
            id: Some(id.to_owned()),
            name: name.to_owned(),
            animated,
            url: Some(emoji_url(id, animated)),
        }
    }

    /// Its markup in a message: `<:name:id>`, `<a:name:id>`, or the
    /// character.
    pub fn markup(&self) -> String {
        match &self.id {
            Some(id) if self.animated => format!("<a:{}:{id}>", self.name),
            Some(id) => format!("<:{}:{id}>", self.name),
            None => self.key.clone(),
        }
    }
}

/// A custom emoji's picture on Discord's CDN: a GIF when it moves.
pub fn emoji_url(id: &str, animated: bool) -> String {
    let kind = if animated { "gif" } else { "png" };
    format!("https://cdn.discordapp.com/emojis/{id}.{kind}")
}

/// Every custom emoji Discord's markup in `text` names, in order:
/// `<:name:id>` and `<a:name:id>`.
pub fn emoji_in(text: &str) -> Vec<Emoji> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        rest = &rest[start..];
        let Some(end) = rest.find('>') else {
            break;
        };
        let tag = &rest[..=end];
        if (tag.starts_with("<:") || tag.starts_with("<a:"))
            && let Some(emoji) = Emoji::parse(tag).filter(|emoji| emoji.id.is_some())
        {
            found.push(emoji);
            rest = &rest[end + 1..];
        } else {
            rest = &rest[1..];
        }
    }
    found
}

/// Reacts to a message with an emoji in any shape [`Emoji::parse`] takes,
/// or `:name:` for one the message or the account has. `add` `Some(true)`
/// only adds (a reaction already given stays), `Some(false)` only takes away,
/// `None` toggles as a click does. `messages.send`.
pub fn react(room: &str, message: &str, emoji: &str, add: Option<bool>) -> Result<()> {
    let mut payload = serde_json::json!({ "room": room, "message": message, "emoji": emoji });
    if let Some(add) = add {
        payload["add"] = add.into();
    }
    call::ok(method::MESSAGES_REACT, payload)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "1206166457415639041";

    #[test]
    fn a_mention_is_never_an_internal_id() {
        for shape in [ME, "discord:1206166457415639041", "<@!1206166457415639041>"] {
            assert_eq!(
                user_mention(shape).as_deref(),
                Some("<@1206166457415639041>")
            );
            assert_eq!(person_id(shape), ME);
        }
        assert_eq!(
            user_mention("@ada:matrix.org").as_deref(),
            Some("@ada:matrix.org")
        );
        assert_eq!(user_mention("Ada"), None);
        assert_eq!(channel_mention("discord:1:22").as_deref(), Some("<#22>"));
        assert_eq!(channel_mention("discord:@me:22").as_deref(), Some("<#22>"));
        assert_eq!(role_mention("1:33").as_deref(), Some("<@&33>"));
        assert_eq!(role_mention("33").as_deref(), Some("<@&33>"));
        assert_eq!(server_id("discord:44"), "44");
    }

    #[test]
    fn a_link_names_discords_own_message() {
        assert_eq!(
            message_link("discord:1:22", "d:55").as_deref(),
            Some("https://discord.com/channels/1/22/55")
        );
        assert_eq!(
            message_link("discord:@me:22", "55").as_deref(),
            Some("https://discord.com/channels/@me/22/55")
        );
        assert_eq!(
            message_link("discord:1:22", "n:55"),
            None,
            "a nonce names no message"
        );
        assert_eq!(
            channel_link("discord:1:22").as_deref(),
            Some("https://discord.com/channels/1/22")
        );
    }

    #[test]
    fn emoji_and_times_are_discords_markup() {
        let pog = Emoji::parse("<a:pog:77>").expect("markup");
        assert_eq!((pog.key.as_str(), pog.animated), ("pog:77", true));
        assert_eq!(pog.markup(), "<a:pog:77>");
        assert_eq!(
            pog.url.as_deref(),
            Some("https://cdn.discordapp.com/emojis/77.gif")
        );
        assert_eq!(
            Emoji::parse("pog:77")
                .map(|emoji| emoji.markup())
                .as_deref(),
            Some("<:pog:77>")
        );
        assert_eq!(Emoji::parse(":pog:"), None);
        // An emoji named `a` (`a:<id>`) is that name, not the animated prefix.
        let named = Emoji::parse("a:1500000000000000444").expect("an emoji named a");
        assert_eq!(
            (named.name.as_str(), named.animated, named.markup().as_str()),
            ("a", false, "<:a:1500000000000000444>")
        );
        let moving = Emoji::parse("<a:a:1500000000000000444>").expect("an animated a");
        assert_eq!((moving.name.as_str(), moving.animated), ("a", true));
        assert_eq!(
            Emoji::parse("😀").map(|emoji| emoji.key).as_deref(),
            Some("😀")
        );
        let found = emoji_in("hi <:a1:1> <@2> <a:b2:3>");
        assert_eq!(
            found.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(),
            ["a1:1", "b2:3"]
        );
        assert_eq!(timestamp(1_700_000_000, Some('R')), "<t:1700000000:R>");
        assert_eq!(timestamp(1_700_000_000, None), "<t:1700000000>");
        assert_eq!(timestamp(1_700_000_000, Some('x')), "<t:1700000000>");
        assert_eq!(snowflake_ms("175928847299117063"), Some(1_462_015_105_796));
    }
}

/// How the account goes idle while the plugin runs (`presence.idle_options`,
/// `presence.write`): `after_minutes` after the person's last input Discord
/// shows them idle (Discord's client: 10; `Some(0)` never; up to 1440; `None`
/// keeps Yapfast's), and `stay` keeps them shown idle once they're back until
/// [`wake`]. `(None, false)` takes the options back. Discord hears the
/// absence again under the new options at once.
pub fn idle_options(after_minutes: Option<u32>, stay: bool) -> Result<()> {
    call::ok(
        method::PRESENCE_IDLE_OPTIONS,
        serde_json::json!({ "after_minutes": after_minutes, "stay": stay }),
    )?;
    Ok(())
}

/// The account stops showing idle as [`idle_options`]' `stay` kept it, and
/// shows as the window sees the person (`presence.wake`, `presence.write`).
pub fn wake() -> Result<()> {
    call::ok(method::PRESENCE_WAKE, serde_json::json!({}))?;
    Ok(())
}
