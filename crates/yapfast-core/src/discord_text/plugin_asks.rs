//! What a plugin asks of the Discord account that Discord or Spotify answers:
//! its own activity, the bio and pronouns, a search, the signed-in devices,
//! and the linked Spotify's player. Each runs on a task of its own and its
//! answer comes back as [`Event::PluginAnswered`] under the plugin's call, so
//! nothing waits on the network but the plugin that asked.

use super::{commands::NOT_DISCORD, render::hits_in, *};
use crate::chat::PluginAsk;
use yapfast_plugin_api::account::{ActivitySet, SearchHit, SearchPage, SessionView, SpotifyAction};
use yapfast_plugin_api::call::HostReturn;

/// Carries out a plugin's ask, or gives back any other command.
pub(super) fn command(
    command: Command,
    discord: Result<&Discord, &str>,
    events: &UnboundedSender<Event>,
) -> Option<Command> {
    if let Command::Discord(DiscordCommand::PluginPresence { id, activities }) = command {
        super::plugin_more::presence_answered(id, activities);
        return None;
    }
    let Command::Discord(DiscordCommand::PluginAsk {
        plugin,
        call,
        mut ask,
    }) = command
    else {
        return Some(command);
    };
    // Call zero is teardown. It must leave the next plugin's work alone.
    if call == 0 && matches!(*ask, PluginAsk::Activity(None)) {
        if let Ok(discord) = discord {
            discord.remove_plugin_activity(&plugin);
        }
        return None;
    }
    let change = match (&discord, &mut *ask) {
        (Ok(discord), PluginAsk::Activity(activity)) => Some(discord.set_plugin_activity(
            &plugin,
            activity.take().map(|activity| gateway_activity(*activity)),
        )),
        _ => None,
    };
    let answered = {
        let events = events.clone();
        move |answer: HostReturn| {
            let _ = events.send(Event::PluginAnswered {
                plugin,
                call,
                answer,
            });
        }
    };
    let discord = match discord {
        Ok(discord) => discord.clone(),
        Err(why) => {
            answered(HostReturn::Error {
                message: if why.is_empty() { NOT_DISCORD } else { why }.to_owned(),
            });
            return None;
        }
    };
    tokio::spawn(async move {
        let answer = match *ask {
            PluginAsk::Activity(_) => match change.expect("reserved before spawning").await {
                Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                Err(error) => failed(&error),
            },
            PluginAsk::Profile { bio, pronouns } => {
                match discord
                    .set_bio_and_pronouns(bio.as_deref(), pronouns.as_deref())
                    .await
                {
                    Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                    Err(error) => failed(&error),
                }
            }
            PluginAsk::Search(request) => search(&discord, request).await,
            PluginAsk::Sessions => match discord.auth_sessions().await {
                Ok(answer) => listed(sessions_of(&answer)),
                Err(error) => failed(&error),
            },
            PluginAsk::Affinities(request) => affinities(&discord, request).await,
            PluginAsk::Messages {
                room,
                message,
                before,
                after,
                limit,
            } => messages(&discord, &room, message, (before, after), limit).await,
            PluginAsk::ServerDetails { server } => {
                let guild = discord::parse_server(&server).unwrap_or(&server).to_owned();
                let snapshot = discord.snapshots().borrow().clone();
                match snapshot.servers.iter().find(|held| held.id == guild) {
                    Some(held) => listed(server_details(
                        held,
                        own_permissions(held, snapshot.user_id.as_deref()),
                    )),
                    None => HostReturn::Error {
                        message: format!("the account isn't in a server `{server}`"),
                    },
                }
            }
            PluginAsk::PersonProfile {
                person,
                server,
                activities,
            } => {
                let guild = server
                    .as_deref()
                    .map(|server| discord::parse_server(server).unwrap_or(server).to_owned())
                    .unwrap_or_else(|| yapfast_discord::ready::PRIVATE.to_owned());
                let person = person
                    .strip_prefix("discord:")
                    .unwrap_or(&person)
                    .to_owned();
                match discord.profile(&guild, &person, |_| {}).await {
                    Ok(profile) => {
                        let snapshot = discord.snapshots().borrow().clone();
                        let role_names = snapshot
                            .servers
                            .iter()
                            .find(|held| held.server.id == guild)
                            .map(|held| {
                                held.server
                                    .named_roles(&profile.roles)
                                    .into_iter()
                                    .map(|(name, _)| name)
                                    .collect()
                            })
                            .unwrap_or_default();
                        let friend_since_ms = snapshot
                            .friend_list
                            .iter()
                            .find(|friend| friend.user_id == person)
                            .and_then(|friend| friend.since);
                        listed(profile_view(
                            &profile,
                            role_names,
                            friend_since_ms,
                            &activities,
                        ))
                    }
                    Err(error) => failed(&error),
                }
            }
            PluginAsk::Servers => {
                let snapshot = discord.snapshots().borrow().clone();
                let now = crate::clock::now_ms();
                listed(
                    snapshot
                        .servers
                        .iter()
                        .map(|held| {
                            let notifications = &held.marks.notifications;
                            // What its rail icon would count unmuted: every
                            // channel this account may read, threads too.
                            let (unread, mentions) = held
                                .channels()
                                .filter(|channel| {
                                    channel.marks.access != yapfast_discord::ready::Access::Hidden
                                })
                                .fold((0u64, 0u64), |(unread, mentions), channel| {
                                    (
                                        unread + u64::from(channel.marks.unread),
                                        mentions + channel.marks.mentions,
                                    )
                                });
                            yapfast_plugin_api::call::ServerView {
                                unread,
                                mentions,
                                id: held.server.id.clone(),
                                name: held.server.name.clone(),
                                icon: held.server.icon.as_ref().map(|icon| {
                                    if icon.starts_with("https://") {
                                        icon.clone()
                                    } else {
                                        format!(
                                            "https://cdn.discordapp.com/icons/{}/{icon}.png",
                                            held.server.id
                                        )
                                    }
                                }),
                                muted: held.marks.muted,
                                permissions: own_permissions(held, snapshot.user_id.as_deref()),
                                muted_channels: notifications
                                    .overrides
                                    .keys()
                                    .filter(|channel| notifications.channel_muted(channel, now))
                                    .cloned()
                                    .collect(),
                            }
                        })
                        .collect::<Vec<_>>(),
                )
            }
            PluginAsk::Relations { blocked } => {
                let snapshot = discord.snapshots().borrow().clone();
                let people: Vec<yapfast_plugin_api::call::RelationView> = if blocked {
                    snapshot
                        .blocked_list
                        .iter()
                        .map(|person| yapfast_plugin_api::call::RelationView {
                            id: person.user_id.clone(),
                            name: person.name.clone(),
                            username: person.username.clone(),
                            avatar: person.avatar.clone(),
                            since: None,
                        })
                        .collect()
                } else {
                    snapshot
                        .friend_list
                        .iter()
                        .map(|person| yapfast_plugin_api::call::RelationView {
                            id: person.user_id.clone(),
                            name: person.name.clone(),
                            username: None,
                            avatar: person.avatar.clone(),
                            since: person.since,
                        })
                        .collect()
                };
                listed(people)
            }
            PluginAsk::FavouriteGifs => match discord.favorite_gifs().await {
                Ok(mut favourites) => {
                    favourites.sort_by_key(|favourite| favourite.order);
                    listed(
                        favourites
                            .into_iter()
                            .map(|favourite| {
                                serde_json::json!({
                                    "url": favourite.url,
                                    "src": favourite.src,
                                    "video": favourite.video,
                                    "width": favourite.width,
                                    "height": favourite.height,
                                })
                            })
                            .collect::<Vec<_>>(),
                    )
                }
                Err(error) => failed(&error),
            },
            PluginAsk::Media { url } => {
                let limit = yapfast_plugins::media::MAX_BYTES as usize;
                match discord.download_now(&url, limit + 1).await {
                    Ok(bytes) if bytes.len() > limit => HostReturn::Denied {
                        reason: format!(
                            "`{url}` is over {limit} bytes, and one answer carries at most that"
                        ),
                    },
                    Ok(bytes) => HostReturn::Ok(serde_json::json!({
                        "bytes": bytes.len(),
                        "bytes_base64": yapfast_plugin_api::call::base64::encode(&bytes),
                    })),
                    Err(error) => failed(&error),
                }
            }
            PluginAsk::Moderate(asked) => {
                let (guild, user, reason) = (&asked.server, &asked.person, &asked.reason);
                let done = match asked.action.as_str() {
                    "timeout" => {
                        let minutes = asked.minutes.unwrap_or(1);
                        let until = crate::clock::now_ms() + minutes * 60_000;
                        discord.time_out(guild, user, Some(until), reason).await
                    }
                    "end_timeout" => discord.time_out(guild, user, None, reason).await,
                    "kick" => discord.kick(guild, user, reason).await,
                    "ban" => {
                        discord
                            .ban(guild, user, asked.delete_seconds.unwrap_or(0), reason)
                            .await
                    }
                    "unban" => discord.unban(guild, user).await,
                    "add_role" => {
                        discord
                            .add_role_members(
                                guild,
                                asked.role.as_deref().unwrap_or_default(),
                                std::slice::from_ref(user),
                            )
                            .await
                    }
                    "remove_role" => {
                        discord
                            .remove_role_member(
                                guild,
                                asked.role.as_deref().unwrap_or_default(),
                                user,
                            )
                            .await
                    }
                    "mute" | "unmute" => {
                        discord
                            .server_mute(guild, user, asked.action == "mute")
                            .await
                    }
                    "deafen" | "undeafen" => {
                        discord
                            .server_deafen(guild, user, asked.action == "deafen")
                            .await
                    }
                    "move" => {
                        discord
                            .move_member(guild, user, asked.channel.as_deref())
                            .await
                    }
                    "disconnect" => discord.move_member(guild, user, None).await,
                    other => Err(anyhow::anyhow!("discord.moderate doesn't {other}")),
                };
                match done {
                    Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                    Err(error) => failed(&error),
                }
            }
            PluginAsk::Arrange(entries) => {
                let folders: Vec<yapfast_discord::settings::Folder> = entries
                    .into_iter()
                    .map(|entry| yapfast_discord::settings::Folder {
                        id: entry.folder,
                        name: entry.name,
                        color: entry.color,
                        servers: entry.servers,
                    })
                    .collect();
                match discord.arrange_servers(&folders).await {
                    Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                    Err(error) => failed(&error),
                }
            }
            PluginAsk::Invite { code } => match discord.invite(&code, None).await {
                Ok(preview) => {
                    let member = discord
                        .snapshots()
                        .borrow()
                        .servers
                        .iter()
                        .any(|held| held.id == preview.guild);
                    listed(yapfast_plugin_api::call::InviteView {
                        code: preview.code.clone(),
                        server: discord::server_id(&preview.guild),
                        name: preview.name.clone(),
                        icon: preview.icon.clone(),
                        room: discord::room_id(&preview.guild, &preview.channel),
                        channel: preview.channel_name.clone(),
                        voice: preview.voice(),
                        members: preview.members,
                        online: preview.online,
                        member,
                    })
                }
                Err(error) => failed(&error),
            },
            PluginAsk::Badges { person, server } => {
                // A server id as `rooms.list` names it, or a bare one.
                let guild = server
                    .as_deref()
                    .map(|server| discord::parse_server(server).unwrap_or(server).to_owned())
                    .unwrap_or_else(|| yapfast_discord::ready::PRIVATE.to_owned());
                let person = person
                    .strip_prefix("discord:")
                    .unwrap_or(&person)
                    .to_owned();
                match discord.profile(&guild, &person, |_| {}).await {
                    Ok(profile) => listed(
                        profile
                            .badges
                            .iter()
                            .map(|badge| yapfast_plugin_api::call::BadgeView {
                                id: badge.id.clone(),
                                description: badge.description.clone(),
                                icon: badge.icon.clone(),
                                link: badge.link.clone(),
                            })
                            .collect::<Vec<_>>(),
                    ),
                    Err(error) => failed(&error),
                }
            }
            PluginAsk::Voice {
                room,
                path,
                duration_ms,
                waveform,
            } => voice(&discord, &room, &path, duration_ms, &waveform).await,
            PluginAsk::More(call) => super::plugin_more::run(&discord, call).await,
            PluginAsk::Spotify(action) => match discord.spotify(spotify_command(action)).await {
                Ok(value) => HostReturn::Ok(value),
                Err(refusal) => HostReturn::Error {
                    message: refusal.to_string(),
                },
            },
        };
        answered(answer);
    });
    None
}

pub(super) fn failed(error: &anyhow::Error) -> HostReturn {
    tracing::debug!(
        failure = ?yapfast_discord::api::request_failure(error),
        "a plugin's ask of Discord failed"
    );
    HostReturn::Error {
        message: format!("{error:#}"),
    }
}

pub(super) fn listed<T: serde::Serialize>(value: T) -> HostReturn {
    match serde_json::to_value(value) {
        Ok(value) => HostReturn::Ok(value),
        Err(error) => HostReturn::Error {
            message: error.to_string(),
        },
    }
}

/// A plugin's activity as the Discord crate shows one.
pub(crate) fn gateway_activity(
    activity: ActivitySet,
) -> yapfast_discord::plugin_activity::PluginActivity {
    yapfast_discord::plugin_activity::PluginActivity {
        kind: activity.activity_type().unwrap_or(0),
        name: activity.name.trim().to_owned(),
        details: activity.details,
        state: activity.state,
        start_ms: activity.start_ms,
        end_ms: activity.end_ms,
        application_id: activity.application_id,
        large_image: activity.large_image,
        large_text: activity.large_text,
        small_image: activity.small_image,
        small_text: activity.small_text,
        buttons: activity
            .buttons
            .into_iter()
            .map(|button| (button.label.trim().to_owned(), button.url))
            .collect(),
        url: activity.url,
        party_id: activity.party.as_ref().and_then(|party| party.id.clone()),
        party_size: activity.party.and_then(|party| party.size),
    }
}

fn spotify_command(action: SpotifyAction) -> yapfast_discord::spotify::Command {
    use yapfast_discord::spotify::Command;
    match action {
        SpotifyAction::Now => Command::Now,
        SpotifyAction::Play => Command::Play,
        SpotifyAction::Pause => Command::Pause,
        SpotifyAction::Next => Command::Next,
        SpotifyAction::Previous => Command::Previous,
        SpotifyAction::Seek { position_ms } => Command::Seek(position_ms),
        SpotifyAction::Volume { percent } => Command::Volume(percent),
        SpotifyAction::Shuffle { on } => Command::Shuffle(on),
        SpotifyAction::Repeat { mode } => Command::Repeat(mode),
    }
}

/// The devices Discord lists, read-only, as a plugin is told them.
fn sessions_of(answer: &serde_json::Value) -> Vec<SessionView> {
    answer["user_sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|session| {
            let text = |value: &serde_json::Value| value.as_str().map(str::to_owned);
            Some(SessionView {
                id_hash: session["id_hash"].as_str()?.to_owned(),
                last_used: text(&session["approx_last_used_time"]),
                os: text(&session["client_info"]["os"]),
                platform: text(&session["client_info"]["platform"]),
                location: text(&session["client_info"]["location"]),
            })
        })
        .collect()
}

/// A message, or a page of them, of a Discord conversation the window doesn't
/// hold, as the plugin is told them: `messages.get` and `messages.history`
/// for any channel the account can read, asked of Discord as its client asks.
async fn messages(
    discord: &Discord,
    room: &str,
    message: Option<String>,
    (before, after): (Option<String>, Option<String>),
    limit: Option<usize>,
) -> HostReturn {
    use yapfast_discord::api::Span;
    let Some((guild, channel)) = discord::parse_room(room) else {
        return HostReturn::Error {
            message: format!("{room} isn't a Discord conversation"),
        };
    };
    // Both forms of a message's id are read: the timeline's `d:<id>` and the
    // bare Discord one.
    let bare = |id: &str| id.strip_prefix("d:").unwrap_or(id).to_owned();
    match message {
        Some(id) => {
            let id = bare(&id);
            match discord.history(guild, channel, Span::Around(&id)).await {
                Ok(page) => match page.messages.iter().find(|message| message.id == id) {
                    Some(found) => {
                        listed(crate::application::plugins::message_view(discord, room, found).0)
                    }
                    None => HostReturn::Ok(serde_json::Value::Null),
                },
                Err(error) => failed(&error),
            }
        }
        None => {
            let before = before.map(|id| bare(&id));
            let after = after.map(|id| bare(&id));
            let span = match (&before, &after) {
                (Some(id), _) => Span::Before(id),
                (None, Some(id)) => Span::After(id),
                (None, None) => Span::Latest,
            };
            match discord.history(guild, channel, span).await {
                Ok(page) => {
                    let limit = limit.unwrap_or(50).clamp(1, 100);
                    // Oldest first: a page before a message, or the newest,
                    // keeps its newest; a page after one keeps its oldest.
                    let skip = if after.is_some() && before.is_none() {
                        0
                    } else {
                        page.messages.len().saturating_sub(limit)
                    };
                    let views: Vec<_> = page
                        .messages
                        .iter()
                        .skip(skip)
                        .take(limit)
                        .map(|message| {
                            crate::application::plugins::message_view(discord, room, message).0
                        })
                        .collect();
                    listed(views)
                }
                Err(error) => failed(&error),
            }
        }
    }
}

/// A recording sent as a voice message, as Discord's clients send one: the
/// Ogg Opus uploaded, then a message with only it, flagged a voice message,
/// with its length and waveform.
async fn voice(
    discord: &Discord,
    room: &str,
    path: &std::path::Path,
    duration_ms: u64,
    waveform: &str,
) -> HostReturn {
    let Some((guild, channel)) = discord::parse_room(room) else {
        return HostReturn::Error {
            message: format!("{room} isn't a Discord conversation"),
        };
    };
    let bytes = match tokio::fs::read(path).await {
        Ok(bytes) => bytes,
        Err(error) => {
            return HostReturn::Error {
                message: format!("the recording can't be read: {error}"),
            };
        }
    };
    use base64::Engine as _;
    let waveform = match base64::engine::general_purpose::STANDARD.decode(waveform) {
        Ok(bytes) => bytes,
        Err(_) => {
            return HostReturn::Error {
                message: "Invalid recording waveform".into(),
            };
        }
    };
    let nonce = yapfast_discord::message::nonce();
    let options = yapfast_discord::api::Sending {
        nonce: &nonce,
        reply: None,
        ping_reply: false,
        silent: false,
    };
    match discord
        .send_voice_message(
            guild,
            channel,
            bytes,
            duration_ms as f32 / 1000.0,
            &waveform,
            options,
        )
        .await
    {
        Ok(_) => HostReturn::Ok(serde_json::Value::Bool(true)),
        Err(error) => failed(&error),
    }
}

/// Discord's affinity scores, read-only, as a plugin is told them: people by
/// their user id, highest first, and servers as `rooms.list` names them.
async fn affinities(
    discord: &Discord,
    request: yapfast_plugin_api::account::AffinitiesRequest,
) -> HostReturn {
    use yapfast_plugin_api::account::AffinityOf;
    let which = match (request.of, request.detailed) {
        (AffinityOf::Servers, _) => yapfast_discord::service::Affinities::Servers,
        (AffinityOf::Users, false) => yapfast_discord::service::Affinities::Users,
        (AffinityOf::Users, true) => yapfast_discord::service::Affinities::UsersDetailed,
    };
    match discord.affinities(which).await {
        Ok(answer) => listed(affinities_of(&answer)),
        Err(error) => failed(&error),
    }
}

/// The three answers Discord gives (docs.discord.food, resources/user,
/// User Affinity Object and its v2), read into one shape.
fn affinities_of(answer: &serde_json::Value) -> yapfast_plugin_api::account::Affinities {
    use yapfast_plugin_api::account::{Affinities, ServerAffinity, UserAffinity};
    let float = |value: &serde_json::Value| value.as_f64();
    let rank = |value: &serde_json::Value| value.as_u64().and_then(|n| u32::try_from(n).ok());
    let text = |value: &serde_json::Value| value.as_str().map(str::to_owned);
    let mut users: Vec<UserAffinity> = answer["user_affinities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            // v1 names the person `user_id`, v2 `other_user_id`.
            if let Some(person) = entry["user_id"].as_str() {
                return Some(UserAffinity {
                    person: person.to_owned(),
                    affinity: float(&entry["affinity"]).unwrap_or_default(),
                    ..UserAffinity::default()
                });
            }
            let person = entry["other_user_id"].as_str()?.to_owned();
            let communication = float(&entry["communication_probability"]);
            Some(UserAffinity {
                person,
                affinity: communication.unwrap_or_default(),
                is_friend: entry["is_friend"].as_bool(),
                user_segment: text(&entry["user_segment"]),
                other_user_segment: text(&entry["other_user_segment"]),
                dm_probability: float(&entry["dm_probability"]),
                dm_rank: rank(&entry["dm_rank"]),
                vc_probability: float(&entry["vc_probability"]),
                vc_rank: rank(&entry["vc_rank"]),
                server_message_probability: float(&entry["server_message_probability"]),
                server_message_rank: rank(&entry["server_message_rank"]),
                communication_probability: communication,
                communication_rank: rank(&entry["communication_rank"]),
            })
        })
        .collect();
    users.sort_by(|a, b| b.affinity.total_cmp(&a.affinity));
    let mut servers: Vec<ServerAffinity> = answer["guild_affinities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(ServerAffinity {
                server: crate::discord::server_id(entry["guild_id"].as_str()?),
                affinity: float(&entry["affinity"]).unwrap_or_default(),
            })
        })
        .collect();
    servers.sort_by(|a, b| b.affinity.total_cmp(&a.affinity));
    Affinities { users, servers }
}

/// One page of a search, as the search box asks Discord for it, newest first.
async fn search(
    discord: &Discord,
    request: yapfast_plugin_api::account::SearchRequest,
) -> HostReturn {
    // A server by the bare guild every surface sends, or as `discord:<guild>`.
    let scope = discord::parse_room(&request.place)
        .map(|(guild, channel)| (guild.to_owned(), Some(channel.to_owned())))
        .or_else(|| discord::parse_server(&request.place).map(|guild| (guild.to_owned(), None)))
        .or_else(|| {
            yapfast_plugin_api::shapes::snowflake(&request.place)
                .then(|| (request.place.clone(), None))
        });
    let Some((guild, channel)) = scope else {
        return HostReturn::Error {
            message: format!(
                "{} isn't a Discord conversation or server to search",
                request.place
            ),
        };
    };
    let searched = discord
        .search(
            &guild,
            channel.as_deref(),
            &request.query,
            yapfast_discord::search::Sort::Newest,
            request.offset,
            &|| {},
        )
        .await;
    match searched {
        Ok(yapfast_discord::service::Searched::Found(page)) => {
            let hits = hits_in(discord, &guild, &page.messages, &page.threads)
                .into_iter()
                .take(yapfast_plugin_api::account::SEARCH_PAGE)
                .map(|hit| SearchHit {
                    room: hit.room,
                    message: hit.message.id,
                    author: hit.message.sender,
                    body: hit.message.body,
                    at: hit.message.timestamp,
                })
                .collect();
            listed(SearchPage {
                total: page.total,
                hits,
                indexing: page.indexing_older,
            })
        }
        Ok(yapfast_discord::service::Searched::Indexing) => listed(SearchPage {
            indexing: true,
            ..SearchPage::default()
        }),
        Err(error) => failed(&error),
    }
}

/// What the account may do in a server, as `servers.list` and
/// `servers.details` give it: its roles' permissions as a decimal string, none
/// while nobody is signed in.
fn own_permissions(held: &yapfast_discord::marked::MarkedServer, me: Option<&str>) -> String {
    me.map_or(0, |me| held.server_permissions(me, &held.marks.roles))
        .to_string()
}

/// `servers.details`' answer for a server the account is in.
fn server_details(
    server: &yapfast_discord::ready::Server,
    permissions: String,
) -> yapfast_plugin_api::call::ServerDetailsView {
    use yapfast_plugin_api::call::{
        RoleView, ServerDetailsView, ServerEmojiView, ServerStickerView,
    };
    let mut roles: Vec<RoleView> = server
        .role_names
        .iter()
        .filter(|(id, _)| **id != server.id)
        .map(|(id, name)| RoleView {
            id: id.clone(),
            name: name.clone(),
            colour: server.role_colors.get(id).map(|(_, colour)| *colour),
            icon: server.role_icons.get(id).map(|icon| icon.to_string()),
            position: server.role_positions.get(id).copied().unwrap_or_default(),
            permissions: server
                .roles
                .get(id)
                .copied()
                .unwrap_or_default()
                .to_string(),
            mentionable: server.mentionable_roles.contains(id),
            managed: server.managed_roles.contains(id),
        })
        .collect();
    roles.sort_by(|a, b| b.position.cmp(&a.position).then_with(|| a.id.cmp(&b.id)));
    ServerDetailsView {
        permissions,
        roles,
        emojis: server
            .emojis
            .iter()
            .map(|emoji| ServerEmojiView {
                id: emoji.id.clone(),
                name: emoji.name.clone(),
                animated: emoji.animated,
                url: format!(
                    "https://cdn.discordapp.com/emojis/{}.{}",
                    emoji.id,
                    if emoji.animated { "gif" } else { "png" }
                ),
                available: emoji.available,
            })
            .collect(),
        stickers: server
            .stickers
            .iter()
            .map(|sticker| ServerStickerView {
                id: sticker.id.clone(),
                name: sticker.name.clone(),
                format: sticker.format,
                url: format!(
                    "https://media.discordapp.net/stickers/{}.{}",
                    sticker.id,
                    match sticker.format {
                        3 => "json",
                        4 => "gif",
                        _ => "png",
                    }
                ),
            })
            .collect(),
        about: super::plugin_more::server_about(server),
    }
}

/// `people.profile`'s answer from a fetched profile.
fn profile_view(
    profile: &yapfast_discord::profile::Profile,
    role_names: Vec<String>,
    friend_since_ms: Option<u64>,
    activities: &crate::chat::Activities,
) -> yapfast_plugin_api::call::ProfileView {
    use yapfast_plugin_api::call::{
        ActivityView, ConnectionView, MutualServerView, ProfileView, RelationView,
    };
    let text = |value: &Option<Box<str>>| value.as_deref().map(str::to_owned);
    ProfileView {
        id: profile.user_id.clone(),
        name: profile.name.clone(),
        username: profile.username.clone(),
        pronouns: profile.pronouns.clone().filter(|words| !words.is_empty()),
        bio: profile.bio.clone().filter(|words| !words.is_empty()),
        banner: profile.banner.clone(),
        accent: profile.accent,
        theme_colours: profile.theme,
        created_ms: profile.created,
        joined_ms: profile.joined,
        friend_since_ms,
        role_names,
        mutual_servers: profile
            .mutual_servers
            .iter()
            .map(|server| MutualServerView {
                id: server.id.clone(),
                nick: server.nick.clone(),
            })
            .collect(),
        mutual_friends: profile
            .mutual_friends
            .iter()
            .map(|friend| RelationView {
                id: friend.id.clone(),
                name: friend.name.clone(),
                username: None,
                avatar: friend.avatar.clone(),
                since: None,
            })
            .collect(),
        connections: profile
            .connections
            .iter()
            .map(|connection| ConnectionView {
                kind: connection.kind.clone(),
                name: connection.name.clone(),
                verified: connection.verified,
                url: connection.url.clone(),
            })
            .collect(),
        activities: activities
            .iter()
            .map(|activity| ActivityView {
                kind: format!("{:?}", activity.kind).to_ascii_lowercase(),
                name: activity.name.to_string(),
                details: text(&activity.details),
                state: text(&activity.state),
                start_ms: activity.start,
                end_ms: activity.end,
                url: text(&activity.url),
                link: text(&activity.link),
                large_image: text(&activity.large_image),
                application_id: text(&activity.application_id),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sessions_are_read_as_discord_lists_them() {
        let answer = json!({"user_sessions": [
            {"id_hash": "abc", "approx_last_used_time": "2026-11-20T10:00:00Z",
             "client_info": {"os": "Linux", "platform": "Yapfast", "location": "Berlin"}},
            {"client_info": {}}
        ]});
        let sessions = sessions_of(&answer);
        assert_eq!(sessions.len(), 1, "one without an id hash is left out");
        assert_eq!(sessions[0].os.as_deref(), Some("Linux"));
        assert_eq!(sessions[0].location.as_deref(), Some("Berlin"));
    }

    #[test]
    fn affinities_are_read_from_each_of_discords_answers() {
        // docs.discord.food, resources/user: v1's example shape.
        let v1 = affinities_of(&json!({"user_affinities": [
            {"user_id": "2", "affinity": 0.25},
            {"user_id": "3", "affinity": 0.75},
            {"affinity": 1.0}
        ]}));
        assert_eq!(v1.users.len(), 2, "one without an id is left out");
        assert_eq!(v1.users[0].person, "3", "highest first");
        assert!(v1.users[0].dm_rank.is_none());
        assert!(v1.servers.is_empty());

        // v2, from the same page's example.
        let v2 = affinities_of(&json!({"user_affinities": [{
            "other_user_id": "1001086404203389018", "user_segment": "HFU_MAU",
            "other_user_segment": "HFU_MAU", "is_friend": true,
            "dm_probability": 0.8697, "dm_rank": 1, "vc_probability": 0.0048,
            "vc_rank": 4, "server_message_probability": 0.8469,
            "server_message_rank": 6, "communication_probability": 0.5738,
            "communication_rank": 1
        }]}));
        let person = &v2.users[0];
        assert_eq!(person.person, "1001086404203389018");
        assert_eq!(person.affinity, 0.5738);
        assert_eq!(person.is_friend, Some(true));
        assert_eq!(person.vc_rank, Some(4));
        assert_eq!(person.user_segment.as_deref(), Some("HFU_MAU"));

        let servers = affinities_of(&json!({"guild_affinities": [
            {"guild_id": "9", "affinity": 0.5}
        ]}));
        assert_eq!(servers.servers[0].server, crate::discord::server_id("9"));
    }
}
