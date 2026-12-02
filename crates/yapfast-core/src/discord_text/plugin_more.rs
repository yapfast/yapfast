//! Round 14b's calls Discord answers for a plugin, each on the plugin's own
//! task as `plugin_asks.rs`'s are.

use super::plugin_asks::{failed, listed};
use crate::plugins::bridge::more_calls::MoreCall;
use yapfast_discord::service::Discord;
use yapfast_plugin_api::call::HostReturn;
use yapfast_plugin_api::event::EmbedView;

/// Carries out one call and gives its answer.
pub(super) async fn run(discord: &Discord, call: MoreCall) -> HostReturn {
    match call {
        MoreCall::SuppressEmbeds {
            room,
            message,
            suppress,
        } => {
            let Some((_, channel)) = crate::discord::parse_room(&room) else {
                return not_discord(&room);
            };
            let id = message.strip_prefix("d:").unwrap_or(&message);
            match discord.suppress_embeds(channel, id, suppress).await {
                Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                Err(error) => failed(&error),
            }
        }
        MoreCall::Pin {
            room,
            message,
            pinned,
        } => {
            let Some((_, channel)) = crate::discord::parse_room(&room) else {
                return not_discord(&room);
            };
            let id = message.strip_prefix("d:").unwrap_or(&message);
            match discord.pin(channel, id, pinned).await {
                Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                Err(error) => failed(&error),
            }
        }
        MoreCall::ReactionUsers {
            room,
            message,
            emoji,
            burst,
            after,
            limit,
        } => {
            let Some((guild, channel)) = crate::discord::parse_room(&room) else {
                return not_discord(&room);
            };
            let id = message.strip_prefix("d:").unwrap_or(&message);
            match discord
                .reaction_users(channel, id, &emoji, burst, after.as_deref(), limit)
                .await
            {
                Ok(users) => {
                    let guild = (guild != crate::discord::DM_GUILD).then_some(guild);
                    let people: Vec<serde_json::Value> = users
                        .iter()
                        .filter_map(|user| {
                            let id = user["id"].as_str()?;
                            let username = user["username"].as_str().unwrap_or_default();
                            let name = discord.name(
                                guild.unwrap_or(yapfast_discord::ready::PRIVATE),
                                id,
                            );
                            Some(serde_json::json!({
                                "id": id,
                                "username": username,
                                "name": name.or_else(|| user["global_name"].as_str().map(str::to_owned))
                                    .unwrap_or_else(|| username.to_owned()),
                                "avatar": discord.avatar(guild, id),
                            }))
                        })
                        .collect();
                    listed(people)
                }
                Err(error) => failed(&error),
            }
        }
        MoreCall::Unfurl { urls } => match discord.unfurl(&urls).await {
            Ok(embeds) => {
                let views: Vec<EmbedView> = embeds.iter().map(embed_view).collect();
                // Each link with the embeds Discord made for it, in the order
                // asked.
                let answer: Vec<serde_json::Value> = urls
                    .iter()
                    .map(|url| {
                        let made: Vec<&EmbedView> =
                            views.iter().filter(|view| view.url == *url).collect();
                        serde_json::json!({ "url": url, "embeds": made })
                    })
                    .collect();
                let unmatched: Vec<&EmbedView> = views
                    .iter()
                    .filter(|view| !urls.contains(&view.url))
                    .collect();
                listed(serde_json::json!({ "links": answer, "other": unmatched }))
            }
            Err(error) => failed(&error),
        },
        MoreCall::Befriend { person, username } => {
            let done = match (person, username) {
                (Some(person), _) => {
                    discord
                        .befriend(person.strip_prefix("discord:").unwrap_or(&person))
                        .await
                }
                (None, Some(username)) => discord.add_friend_by_username(username.trim()).await,
                (None, None) => Ok(()),
            };
            match done {
                Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                Err(error) => failed(&error),
            }
        }
        MoreCall::Unfriend { person } => {
            let person = person
                .strip_prefix("discord:")
                .unwrap_or(&person)
                .to_owned();
            let snapshot = discord.snapshots().borrow().clone();
            let request = snapshot
                .friend_requests
                .iter()
                .any(|request| request.user_id == person);
            let done = if request {
                discord.remove_friend_request(&person).await
            } else {
                discord.unfriend(&person, "ContextMenu").await
            };
            match done {
                Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                Err(error) => failed(&error),
            }
        }
        MoreCall::FriendInvites => match discord.friend_invites().await {
            Ok(invites) => HostReturn::Ok(invites),
            Err(error) => failed(&error),
        },
        MoreCall::FriendInviteCreate => match discord.create_friend_invite().await {
            Ok(invite) => HostReturn::Ok(invite),
            Err(error) => failed(&error),
        },
        MoreCall::FriendInvitesRevoke => match discord.revoke_friend_invites().await {
            Ok(_) => HostReturn::Ok(serde_json::Value::Bool(true)),
            Err(error) => failed(&error),
        },
        MoreCall::ChannelCreate { server, body } => {
            let guild = crate::discord::parse_server(&server).unwrap_or(&server);
            match discord.plugin_create_channel(guild, &body).await {
                Ok(made) => listed(serde_json::json!({
                    "room": crate::discord::room_id(guild, made["id"].as_str().unwrap_or_default()),
                })),
                Err(error) => failed(&error),
            }
        }
        MoreCall::ChannelDelete { room } => {
            let Some((_, channel)) = crate::discord::parse_room(&room) else {
                return not_discord(&room);
            };
            match discord.plugin_delete_channel(channel).await {
                Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                Err(error) => failed(&error),
            }
        }
        MoreCall::InviteCreate {
            room,
            max_age,
            max_uses,
            temporary,
        } => {
            let Some((_, channel)) = crate::discord::parse_room(&room) else {
                return not_discord(&room);
            };
            match discord
                .plugin_invite(channel, max_age, max_uses, temporary)
                .await
            {
                Ok(code) => listed(serde_json::json!({
                    "code": code,
                    "url": format!("https://discord.gg/{code}"),
                })),
                Err(error) => failed(&error),
            }
        }
        MoreCall::InviteGet { code } => match discord.plugin_resolve_invite(&code).await {
            Ok(invite) => listed(invite_view(&invite)),
            Err(error) => failed(&error),
        },
        MoreCall::InvitesDisabled { server, disabled } => {
            let guild = crate::discord::parse_server(&server).unwrap_or(&server);
            match discord.set_invites_disabled(guild, disabled).await {
                Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                Err(error) => failed(&error),
            }
        }
        MoreCall::Overwrites { room } => overwrites(discord, &room),
        MoreCall::HiddenRooms { server } => hidden_rooms(discord, &server),
        MoreCall::PeoplePlatforms(asked) => {
            // From the presences the gateway already sent: nothing is asked.
            let people: Vec<serde_json::Value> = asked
                .people
                .iter()
                .map(|person| {
                    let platforms: serde_json::Map<String, serde_json::Value> = discord
                        .platforms(person)
                        .unwrap_or_default()
                        .each()
                        .map(|(name, status)| (name.to_owned(), status.into()))
                        .collect();
                    serde_json::json!({ "id": person, "platforms": platforms })
                })
                .collect();
            listed(people)
        }
        // The application answers these itself, at once.
        MoreCall::AudioPlayBuiltin(_)
        | MoreCall::VoiceSoundboardPlay(_)
        | MoreCall::UiPinPane(_)
        | MoreCall::UiFoldPanes(_)
        | MoreCall::UiMarkBeside(_)
        | MoreCall::UiFocusBeside(_)
        | MoreCall::SpotifySetOverrides(_)
        | MoreCall::UiOpenFolder(_)
        | MoreCall::UiClearColumn(_)
        | MoreCall::UiSetColumn(_)
        | MoreCall::UiClearTabs(_)
        | MoreCall::UiSetTabs(_)
        | MoreCall::PresenceWake(_)
        | MoreCall::PresenceIdleOptions(_)
        | MoreCall::UiColors(_)
        | MoreCall::UiSetColors(_)
        | MoreCall::UiHideParts(_)
        | MoreCall::UiOpenPage(_)
        | MoreCall::VoiceIgnoreCall(_)
        | MoreCall::VoiceDecline(_)
        | MoreCall::PrivacyState(_)
        | MoreCall::PrivacyRequest(_)
        | MoreCall::UiLinkOptions(_)
        | MoreCall::ComposerReplyPing(_)
        | MoreCall::SetPersonVolume { .. }
        | MoreCall::PersonVolume { .. }
        | MoreCall::Camera { .. }
        | MoreCall::GoLive { .. }
        | MoreCall::StopLive => HostReturn::Error {
            message: "this call is the application's, answered at once".to_owned(),
        },
    }
}

/// A server channel's overwrites and what the account may do there, from
/// what Discord sent the account.
fn overwrites(discord: &Discord, room: &str) -> HostReturn {
    use yapfast_plugin_api::call::{OverwriteView, RoomAccess};
    let Some((guild, channel)) = crate::discord::parse_room(room) else {
        return not_discord(room);
    };
    let snapshot = discord.snapshots().borrow().clone();
    let Some(held) = snapshot.servers.iter().find(|held| held.id == guild) else {
        return HostReturn::Error {
            message: format!("{room} isn't a channel of a server the account is in"),
        };
    };
    let view = |overwrite: &yapfast_discord::ready::Overwrite| OverwriteView {
        id: overwrite.id.clone(),
        kind: if overwrite.member { "member" } else { "role" }.to_owned(),
        allow: overwrite.allow.to_string(),
        deny: overwrite.deny.to_string(),
    };
    let me = snapshot.user_id.as_deref().unwrap_or_default();
    if let Some(found) = held.server.channel(channel) {
        let permissions = held.channel_permissions(found, me, &held.marks.roles);
        return listed(RoomAccess {
            overwrites: found.overwrites.iter().map(view).collect(),
            permissions: permissions.to_string(),
            hidden: found.obfuscated
                || permissions & yapfast_discord::ready::permission::VIEW_CHANNEL == 0,
        });
    }
    match held.categories.get(channel) {
        Some(category) => listed(RoomAccess {
            overwrites: category.overwrites.iter().map(view).collect(),
            permissions: held.server_permissions(me, &held.marks.roles).to_string(),
            hidden: false,
        }),
        None => HostReturn::Error {
            message: format!("{room} isn't a channel Discord sent the account"),
        },
    }
}

/// The channels of a server the account can't see.
fn hidden_rooms(discord: &Discord, server: &str) -> HostReturn {
    let guild = crate::discord::parse_server(server).unwrap_or(server);
    let snapshot = discord.snapshots().borrow().clone();
    let Some(held) = snapshot.servers.iter().find(|held| held.id == guild) else {
        return HostReturn::Error {
            message: format!("the account isn't in a server `{server}`"),
        };
    };
    let me = snapshot.user_id.as_deref().unwrap_or_default();
    let hidden: Vec<serde_json::Value> = held
        .text_channels
        .iter()
        .map(|channel| (channel, false))
        .chain(held.voice_channels.iter().map(|channel| (channel, true)))
        .filter(|(channel, _)| {
            channel.obfuscated
                || held.channel_permissions(channel, me, &held.marks.roles)
                    & yapfast_discord::ready::permission::VIEW_CHANNEL
                    == 0
        })
        .map(|(channel, voice)| {
            serde_json::json!({
                "room": crate::discord::room_id(guild, &channel.id),
                "name": channel.name,
                "kind": channel.channel_type,
                "parent": channel.parent,
                "position": channel.position,
                "voice": voice,
            })
        })
        .collect();
    listed(hidden)
}

/// What an invite leads to, as its embed shows it.
fn invite_view(invite: &serde_json::Value) -> serde_json::Value {
    let text = |value: &serde_json::Value| value.as_str().map(str::to_owned);
    serde_json::json!({
        "code": text(&invite["code"]),
        "server": text(&invite["guild"]["id"]).map(|id| crate::discord::server_id(&id)),
        "server_name": text(&invite["guild"]["name"]),
        "features": invite["guild"]["features"],
        "channel": text(&invite["channel"]["id"]),
        "channel_name": text(&invite["channel"]["name"]),
        "inviter": text(&invite["inviter"]["id"]),
        "inviter_name": text(&invite["inviter"]["global_name"])
            .or_else(|| text(&invite["inviter"]["username"])),
        "expires_at": text(&invite["expires_at"]),
        "members": invite["approximate_member_count"],
        "online": invite["approximate_presence_count"],
    })
}

fn not_discord(room: &str) -> HostReturn {
    HostReturn::Error {
        message: format!("{room} isn't a Discord conversation"),
    }
}

/// An embed as Discord's JSON writes it, as a plugin reads one.
pub(crate) fn embed_view(embed: &serde_json::Value) -> EmbedView {
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    let url = |value: &serde_json::Value| value["url"].as_str().map(str::to_owned);
    EmbedView {
        kind: text(&embed["type"]),
        url: text(&embed["url"]),
        title: text(&embed["title"]),
        description: text(&embed["description"]),
        provider: text(&embed["provider"]["name"]),
        author: text(&embed["author"]["name"]),
        footer: text(&embed["footer"]["text"]),
        colour: embed["color"].as_u64().map(|colour| colour as u32),
        video: embed["video"].is_object(),
        image: url(&embed["image"]),
        thumbnail: url(&embed["thumbnail"]),
    }
}

/// The session's asks about the activities it publishes, waiting for the
/// application's answer, by id.
static WAITING: std::sync::LazyLock<
    std::sync::Mutex<
        std::collections::BTreeMap<u64, tokio::sync::oneshot::Sender<Option<serde_json::Value>>>,
    >,
> = std::sync::LazyLock::new(Default::default);
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// What the session asks before it publishes: the application, which runs
/// the plugins' `activity_pre_publish` chain.
struct PluginPresence {
    events: tokio::sync::mpsc::UnboundedSender<crate::chat::Event>,
}

impl yapfast_discord::presence_filter::PresenceFilter for PluginPresence {
    fn filter(
        &self,
        activities: serde_json::Value,
    ) -> futures_util::future::BoxFuture<'static, Option<serde_json::Value>> {
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (answer, answered) = tokio::sync::oneshot::channel();
        {
            let mut waiting = WAITING
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // An ask the session stopped waiting for goes with the next.
            while waiting.len() >= 16 {
                waiting.pop_first();
            }
            waiting.insert(id, answer);
        }
        let _ = self
            .events
            .send(crate::chat::Event::PluginPresence { id, activities });
        Box::pin(async move { answered.await.ok().flatten() })
    }
}

/// Installs the filter on the session as it connects.
pub(super) fn filter_presence(
    discord: &Discord,
    connected: bool,
    events: &tokio::sync::mpsc::UnboundedSender<crate::chat::Event>,
) {
    if !connected {
        return;
    }
    discord.set_presence_filter(Some(std::sync::Arc::new(PluginPresence {
        events: events.clone(),
    })));
}

/// The application's answer about the activities asked under `id`.
pub(super) fn presence_answered(id: u64, activities: Option<serde_json::Value>) {
    let waiting = WAITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&id);
    if let Some(waiting) = waiting {
        let _ = waiting.send(activities);
    }
}

/// What `servers.details` says of a server besides its roles and expressions.
pub(super) fn server_about(
    server: &yapfast_discord::ready::Server,
) -> yapfast_plugin_api::call::ServerAbout {
    use yapfast_discord::message::{iso_ms, snowflake_ms};
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    yapfast_plugin_api::call::ServerAbout {
        owner: server.owner_id.clone(),
        created_ms: snowflake_ms(&server.id),
        joined_ms: server.joined_at.as_deref().and_then(iso_ms),
        member_count: server.member_count,
        banner: server.banner.clone(),
        boosts: server.boosts,
        boost_tier: server.premium_tier,
        verified: server.verified,
        community: server.community,
        invites_disabled: server.invites_disabled,
        invites_paused_until: server.invites_paused_until,
        age_restricted: server.age_restricted,
        mfa: server.mfa_level > 0,
        text_channels: count(server.text_channels.len()),
        voice_channels: count(server.voice_channels.len()),
        categories: count(server.categories.len()),
        role_count: count(server.role_names.len().saturating_sub(1)),
        rules_channel: server.rules_channel.clone(),
        afk_channel: server.afk_channel.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_servers_details_say_who_owns_it_when_it_began_and_its_counts() {
        let server = yapfast_discord::ready::Server {
            id: "175928847299117063".into(),
            name: "Test".into(),
            owner_id: Some("42".into()),
            member_count: Some(1234),
            boosts: 7,
            premium_tier: 2,
            joined_at: Some("2024-01-02T03:04:05.000000+00:00".into()),
            text_channels: vec![Default::default(), Default::default()],
            ..Default::default()
        };
        let about = server_about(&server);
        assert_eq!(about.owner.as_deref(), Some("42"));
        assert_eq!(about.created_ms, 1_462_015_105_796);
        assert_eq!(about.member_count, Some(1234));
        assert_eq!((about.boosts, about.boost_tier), (7, 2));
        assert_eq!(about.text_channels, 2);
        assert!(about.joined_ms.is_some());
    }
}
