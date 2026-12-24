//! Commands about the account rather than a channel: finding people,
//! profiles, role members, member search, friends, the status, calls
//! ringing, message requests, a channel's pins and search, recent mentions,
//! group DMs, notification settings and invites.

use super::{
    channels::SEARCH_PAUSE,
    channels::SharedPreviews,
    commands::NOT_DISCORD,
    render::{chat_badges, chat_profile, found_in, hits_in, mentioned, with_previews},
    *,
};
use crate::chat::{
    self, EventPreview, GiftPreview, InvitePreview, JoinedServer, MemberChange, Muting,
    NotificationChange, NotifyLevel, OAuthGuild, OAuthPreview, RelationshipChange, SearchSort,
    Searched,
};

/// Carries out a command about the account, or gives back any other.
pub(super) fn command(
    command: Command,
    discord: Result<&Discord, &str>,
    searches: &Arc<std::sync::atomic::AtomicU64>,
    previews: &SharedPreviews,
    events: &UnboundedSender<Event>,
) -> Option<Command> {
    // Matrix looks for people too.
    if let Command::FindPeople { query } = &command {
        if let Ok(discord) = discord {
            let people = discord
                .find_people(query)
                .into_iter()
                .map(|person| Contact {
                    detail: if person.friend {
                        "Discord friend".into()
                    } else {
                        "On Discord".into()
                    },
                    id: person.id,
                    name: person.name,
                    avatar: Some(person.avatar),
                    discord: true,
                })
                .collect();
            let _ = events.send(Event::People {
                query: query.clone(),
                discord: true,
                people,
            });
        }
        return None;
    }
    if let Command::StartDm { id, discord: true } = command {
        let discord = match discord {
            Ok(discord) => discord,
            Err(why) => {
                let _ = events.send(Event::DmStarted(Err(why.into())));
                return None;
            }
        };
        let (discord, events) = (discord.clone(), events.clone());
        tokio::spawn(async move {
            let result = discord
                .open_dm(&id)
                .await
                .map(|channel| discord::room_id(yapfast_discord::ready::PRIVATE, &channel))
                .map_err(|error| format!("Could not start the DM: {error}"));
            let _ = events.send(Event::DmStarted(result));
        });
        return None;
    }
    if let Command::Discord(DiscordCommand::RoleMembers { room, role }) = command {
        if let (Ok(discord), Some((guild, _))) = (discord, discord::parse_room(&room)) {
            let snapshot = discord.snapshots().borrow().clone();
            let server = snapshot.servers.iter().find(|server| server.id == guild);
            let mut members: Vec<ChatMember> = discord
                .members_with_role(guild, &role)
                .into_iter()
                .map(|user| ChatMember {
                    bot: false,
                    name: discord.name(guild, &user).unwrap_or_else(|| user.clone()),
                    username: discord.username(&user),
                    avatar: Some(discord.avatar(Some(guild), &user)),
                    decoration: None,
                    nameplate: None,
                    style: None,
                    color: server.and_then(|server| discord.color(server, &user)),
                    role: Role::Member,
                    group: None,
                    presence: None,
                    activity: None,
                    activities: Default::default(),
                    roles: discord.roles(guild, &user),
                    timed_out_until: None,
                    tag: None,
                    boosting_since: None,
                    id: user,
                    group_icon: None,
                    role_icon: None,
                    color_end: None,
                })
                .collect();
            members.sort_by_key(|member| member.name.to_lowercase());
            let _ = events.send(Event::RoleMembers {
                name: server
                    .and_then(|server| server.role_names.get(&role))
                    .cloned()
                    .unwrap_or_else(|| "role".into()),
                color: server
                    .and_then(|server| server.role_colors.get(&role))
                    .map(|(_, color)| *color),
                room,
                role,
                members,
            });
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::SearchMembers { room, query }) = command {
        if let (Ok(discord), Some((guild, _))) = (discord, discord::parse_room(&room))
            && guild != yapfast_discord::ready::PRIVATE
        {
            let (discord, events, guild) = (discord.clone(), events.clone(), guild.to_owned());
            let searches = searches.clone();
            let search = searches.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            tokio::spawn(async move {
                // Typing on asks for a longer name, which covers this one.
                tokio::time::sleep(SEARCH_PAUSE).await;
                if searches.load(std::sync::atomic::Ordering::Relaxed) != search {
                    return;
                }
                let found = match discord.search_members(&guild, &query).await {
                    Ok(found) => found,
                    Err(error) => {
                        tracing::debug!(failure = ?yapfast_discord::api::request_failure(&error), "could not search Discord members");
                        return;
                    }
                };
                let snapshot = discord.snapshots().borrow().clone();
                let server = snapshot.servers.iter().find(|server| server.id == guild);
                let members = found
                    .into_iter()
                    .map(|user| ChatMember {
                        bot: false,
                        name: discord.name(&guild, &user).unwrap_or_else(|| user.clone()),
                        username: discord.username(&user),
                        avatar: Some(discord.avatar(Some(&guild), &user)),
                        decoration: None,
                        nameplate: None,
                        style: None,
                        color: server.and_then(|server| discord.color(server, &user)),
                        role: Role::Member,
                        group: None,
                        presence: None,
                        activity: None,
                        activities: Default::default(),
                        roles: discord.roles(&guild, &user),
                        timed_out_until: None,
                        tag: None,
                        boosting_since: None,
                        id: user,
                        group_icon: None,
                        role_icon: None,
                        color_end: None,
                    })
                    .collect();
                let _ = events.send(Event::MemberMatches {
                    room,
                    query,
                    members,
                });
            });
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::MemberRows { room, first, last }) = command {
        if let (Ok(discord), Some((guild, channel))) = (discord, discord::parse_room(&room)) {
            discord.member_rows(guild, channel, first, last);
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::ActivityFeed) = command {
        match discord {
            Ok(discord) => {
                tokio::spawn(activity_feed(discord.clone(), events.clone()));
            }
            Err(_) => {
                let _ = events.send(Event::ActivityFeed(Arc::default()));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::ActivityPeople { room, users }) = command {
        if let (Ok(discord), Some((guild, channel))) = (discord, discord::parse_room(&room)) {
            let (discord, events) = (discord.clone(), events.clone());
            let (guild, channel) = (guild.to_owned(), channel.to_owned());
            tokio::spawn(async move {
                let people = discord.activity_people(&guild, &channel, &users).await;
                let _ = events.send(Event::ActivityPeople {
                    room,
                    people: people.into(),
                });
            });
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::Profile {
        room,
        user,
        effect,
        frame,
        badges: wants_badge_levels,
    }) = command
    {
        match (discord, discord::parse_room(&room)) {
            (Ok(discord), Some((guild, _))) => {
                let (discord, events, guild) = (discord.clone(), events.clone(), guild.to_owned());
                tokio::spawn(async move {
                    // A frame the shop described already comes with the card.
                    let framed = |profile: yapfast_discord::profile::Profile| {
                        let layers = profile
                            .frame
                            .as_deref()
                            .filter(|_| frame)
                            .and_then(|sku| discord.kept_frame(sku))
                            .flatten();
                        let mut shown = chat_profile(&discord, &guild, profile);
                        if let Some(layers) = layers {
                            shown.frame = layers.iter().map(Into::into).collect();
                        }
                        shown
                    };
                    let kept = |profile| {
                        let _ = events.send(Event::KeptProfile {
                            user: user.clone(),
                            profile: framed(profile),
                        });
                    };
                    let profile = match discord.profile(&guild, &user, kept).await {
                        Ok(profile) => profile,
                        Err(error) => {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not fetch a Discord profile");
                            let _ = events.send(Event::Profile {
                                user,
                                result: Err(error.to_string()),
                            });
                            return;
                        }
                    };
                    // The effect over the card is the shop's to describe, and
                    // comes after the card does.
                    let effect = profile.effect.clone().filter(|_| effect);
                    // A frame not yet described comes after the card, as the
                    // effect does.
                    let frame_sku = profile
                        .frame
                        .clone()
                        .filter(|sku| frame && discord.kept_frame(sku).is_none());
                    let mut badges = profile.badges.clone();
                    let _ = events.send(Event::Profile {
                        user: user.clone(),
                        result: Ok(framed(profile)),
                    });
                    // The effect and the badges' levels come after the card is
                    // on screen, and together, as neither waits for the other.
                    let effect_events = events.clone();
                    let effect_discord = discord.clone();
                    let effect_task = async move {
                        let Some(sku) = effect else { return };
                        match effect_discord.profile_effect(&sku).await {
                            Ok(Some(effect)) => {
                                let _ = effect_events
                                    .send(Event::ProfileEffect(Arc::new((&*effect).into())));
                            }
                            Ok(None) => {}
                            Err(error) => {
                                tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not fetch a Discord profile effect");
                            }
                        }
                    };
                    let badges_task = async {
                        if !wants_badge_levels {
                            return;
                        }
                        if discord.badge_levels(&guild, &user, &mut badges).await {
                            let _ = events.send(Event::BadgeLevels {
                                user: user.clone(),
                                badges: chat_badges(std::mem::take(&mut badges)),
                            });
                        }
                    };
                    // The note this account keeps on them fills the full profile's.
                    let note_task = async {
                        if let Ok(note) = discord.note(&user).await {
                            let _ = events.send(Event::Note {
                                user: user.clone(),
                                result: Ok(note),
                            });
                        }
                    };
                    let frame_task = async {
                        let Some(sku) = frame_sku else { return };
                        match discord.profile_frame(&sku).await {
                            Ok(Some(layers)) => {
                                let _ = events.send(Event::ProfileFrame {
                                    user: user.clone(),
                                    frame: layers.iter().map(Into::into).collect(),
                                });
                            }
                            Ok(None) => {}
                            Err(error) => {
                                tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not fetch a Discord profile frame");
                            }
                        }
                    };
                    // Their presence there, which the member list knows only
                    // for the rows it has loaded, as Discord's client asks.
                    let presence_task = async {
                        if let Some(found) = discord.member_presence(&guild, &user).await {
                            let _ = events.send(Event::ProfilePresence {
                                user: user.clone(),
                                presence: discord::presence(found.presence),
                                activity: found.activity,
                                activities: found.activities,
                            });
                        }
                    };
                    tokio::join!(
                        effect_task,
                        badges_task,
                        note_task,
                        frame_task,
                        presence_task
                    );
                });
            }
            (discord, _) => {
                let _ = events.send(Event::Profile {
                    user,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::Friend { user, add }) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                // The lists change when Discord confirms it.
                tokio::spawn(async move {
                    let result = if add {
                        discord.befriend(&user).await
                    } else {
                        discord.remove_friend_request(&user).await
                    };
                    if let Err(error) = result {
                        tracing::warn!(
                            failure = ?yapfast_discord::api::request_failure(&error),
                            "could not change a friend request"
                        );
                        let _ = events.send(Event::Error(format!(
                            "Could not {} the friend request: {error}",
                            if add { "send or accept" } else { "remove" }
                        )));
                    }
                });
            }
            Err(why) => {
                let _ = events.send(Event::Error(why.into()));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::AddFriend { username }) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .add_friend_by_username(&username)
                        .await
                        .map(|()| username)
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not send a friend request by username"
                            );
                            error.to_string()
                        });
                    let _ = events.send(Event::FriendAdded(result));
                });
            }
            Err(why) => {
                let _ = events.send(Event::FriendAdded(Err(why.into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::PlacesUsed) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .places_used()
                        .await
                        .map(places_used)
                        .map_err(|error| error.to_string());
                    let _ = events.send(Event::PlacesUsed(result));
                });
            }
            Err(why) => {
                let _ = events.send(Event::PlacesUsed(Err(why.into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::SetCustomStatus(custom)) = command {
        match discord {
            Ok(discord) => {
                let events = events.clone();
                let custom = custom.map(|custom| yapfast_discord::settings::CustomStatus {
                    text: custom.text,
                    emoji_name: custom.emoji,
                    emoji_id: custom.emoji_id,
                    expires_at_ms: custom.expires_at_ms,
                });
                // Made now, so changes keep the order they were asked in.
                let change = discord.set_custom_status(custom);
                tokio::spawn(async move {
                    let result = change.await.map_err(|error| {
                        tracing::warn!(
                            failure = ?yapfast_discord::api::request_failure(&error),
                            "could not set the custom status"
                        );
                        error.to_string()
                    });
                    let _ = events.send(Event::CustomStatusSet(result));
                });
            }
            Err(why) => {
                let _ = events.send(Event::CustomStatusSet(Err(why.into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::Inactive {
        since,
        show_idle,
        idle_after_ms,
    }) = command
    {
        if let Ok(discord) = discord {
            discord.set_inactive(since, show_idle, idle_after_ms);
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::SoundboardVolume(volume)) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .set_soundboard_volume(volume)
                        .await
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not change the soundboard volume"
                            );
                            error.to_string()
                        });
                    let _ = events.send(Event::SoundboardVolumeSet(result));
                });
            }
            Err(why) => {
                let _ = events.send(Event::SoundboardVolumeSet(Err(why.into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::SoundCatalog) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = match crate::soundboard::Catalog::load(&discord).await {
                        Ok(catalog) => Ok(catalog.groups(&discord.snapshots().borrow()).into()),
                        Err(error) => {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not list the soundboard's sounds"
                            );
                            Err(error.to_string())
                        }
                    };
                    let _ = events.send(Event::SoundCatalog(result));
                });
            }
            Err(why) => {
                let _ = events.send(Event::SoundCatalog(Err(why.into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::SetJoinSound { server, sound }) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let sound = sound
                        .as_ref()
                        .map(|(id, guild)| (id.as_str(), guild.as_deref()));
                    let result = discord
                        .set_join_sound(server.as_deref(), sound)
                        .await
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not change the join sound"
                            );
                            error.to_string()
                        });
                    let _ = events.send(Event::JoinSoundSet(result));
                });
            }
            Err(why) => {
                let _ = events.send(Event::JoinSoundSet(Err(why.into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::ActivityHistory(user)) = command {
        if let Ok(discord) = discord {
            discord.set_activity_history(user);
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::ShowGame(shown)) = command {
        match discord {
            Ok(discord) => {
                let events = events.clone();
                let change = discord.set_show_game(shown);
                tokio::spawn(async move {
                    let result = change.await.map_err(|error| {
                        tracing::warn!(
                            failure = ?yapfast_discord::api::request_failure(&error),
                            "could not change sharing the game played"
                        );
                        error.to_string()
                    });
                    let _ = events.send(Event::ShowGameSet(result));
                });
            }
            Err(why) => {
                let _ = events.send(Event::ShowGameSet(Err(why.into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::FileServer {
        server,
        source_folder,
        target,
        folder,
        before,
    }) = command
    {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .file_server(&server, source_folder, &target, folder, before)
                        .await
                        .map_err(|error| error.to_string());
                    let _ = events.send(Event::ServerFiled(result));
                });
            }
            Err(why) => {
                let _ = events.send(Event::ServerFiled(Err(why.into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::EditFolder {
        folder,
        name,
        color,
        delete,
    }) = command
    {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .edit_folder(&folder, name.as_deref(), color, delete)
                        .await
                        .map_err(|error| error.to_string());
                    let _ = events.send(Event::FolderSaved(result));
                });
            }
            Err(why) => {
                let _ = events.send(Event::FolderSaved(Err(why.into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::FavoriteChannel { room, favorite }) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = match discord::parse_room(&room) {
                        Some((_, channel)) => discord
                            .favorite_channel(channel, favorite)
                            .await
                            .map_err(|error| error.to_string()),
                        None => Err("Invalid Discord channel".into()),
                    };
                    let _ = events.send(Event::ChannelFavorited(result));
                });
            }
            Err(why) => {
                let _ = events.send(Event::ChannelFavorited(Err(why.into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::SetStatus(status)) = command {
        match discord {
            Ok(discord) => {
                let events = events.clone();
                let change = discord.set_status(status.as_wire());
                tokio::spawn(async move {
                    let result = change.await.map_err(|error| {
                        tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not set the status");
                        error.to_string()
                    });
                    let _ = events.send(Event::StatusSet(result));
                });
            }
            Err(why) => {
                let _ = events.send(Event::StatusSet(Err(why.into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::CallRegions) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .voice_regions(None)
                        .await
                        .map_err(|error| error.to_string());
                    let _ = events.send(Event::CallRegions(result.map(voice_regions)));
                });
            }
            Err(why) => {
                let _ = events.send(Event::CallRegions(Err(why.into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::SetCallRegion { room, region }) = command {
        if let (Ok(discord), Some((guild, channel))) = (discord, discord::parse_room(&room))
            && guild == yapfast_discord::ready::PRIVATE
        {
            let (discord, events, channel) = (discord.clone(), events.clone(), channel.to_owned());
            tokio::spawn(async move {
                if let Err(error) = discord.set_call_region(&channel, &region).await {
                    let _ = events.send(Event::RoomError {
                        room,
                        message: format!("Could not change the call region: {error}"),
                    });
                }
            });
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::DeclineCall { room }) = command {
        if let (Ok(discord), Some((_, channel))) = (discord, discord::parse_room(&room)) {
            let (discord, events, channel) = (discord.clone(), events.clone(), channel.to_owned());
            // The call stops ringing when Discord confirms it.
            tokio::spawn(async move {
                if let Err(error) = discord.decline(&channel).await {
                    let _ = events.send(Event::RoomError {
                        room,
                        message: format!("Could not decline the call: {error}"),
                    });
                }
            });
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::AnswerRequest { room, accept }) = command {
        match (discord, discord::parse_room(&room)) {
            (Ok(discord), Some((_, channel))) => {
                let (discord, events, channel) =
                    (discord.clone(), events.clone(), channel.to_owned());
                // The DM list changes when Discord confirms it.
                tokio::spawn(async move {
                    if let Err(error) = discord.answer_request(&channel, accept).await {
                        let _ = events.send(Event::RoomError {
                            room,
                            message: format!(
                                "Could not {} the message request: {error}",
                                if accept { "accept" } else { "ignore" }
                            ),
                        });
                    }
                });
            }
            (discord, _) => {
                let _ = events.send(Event::RoomError {
                    room,
                    message: discord.err().unwrap_or(NOT_DISCORD).into(),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::Pins { room }) = command {
        let place = discord::parse_room(&room)
            .map(|(guild, channel)| (guild.to_owned(), channel.to_owned()));
        match (discord, place) {
            (Ok(discord), Some((guild, channel))) => {
                let (discord, events) = (discord.clone(), events.clone());
                let previews = previews.clone();
                tokio::spawn(async move {
                    let pins = match discord.pins(&guild, &channel).await {
                        Ok(pins) => pins,
                        Err(error) => {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not list pins");
                            let result = Err(error.to_string());
                            let _ = events.send(Event::Pins { room, result });
                            return;
                        }
                    };
                    // The list shows at once, its pictures as they come.
                    let mut found = found_in(&discord, &room, &pins);
                    let _ = events.send(Event::Pins {
                        room: room.clone(),
                        result: Ok(found.clone()),
                    });
                    with_previews(&discord, &previews, &pins, &mut found).await;
                    let _ = events.send(Event::Pins {
                        room,
                        result: Ok(found),
                    });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::Pins {
                    room,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::RecentMentions(query)) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    // Only a Discord server's id names a server to ask of.
                    let guild = query.server.as_deref().and_then(discord::parse_server);
                    let asked = discord.recent_mentions(query.everyone, query.roles, guild);
                    let result = match asked.await {
                        Ok(messages) => Ok(mentioned(&discord, &messages)),
                        Err(error) => {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not list recent mentions"
                            );
                            Err(error.to_string())
                        }
                    };
                    let _ = events.send(Event::RecentMentions { query, result });
                });
            }
            Err(why) => {
                let _ = events.send(Event::RecentMentions {
                    query,
                    result: Err(why.into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::Threads {
        room,
        query,
        tags,
        match_all,
        offset,
    }) = command
    {
        let place = discord::parse_room(&room)
            .map(|(guild, channel)| (guild.to_owned(), channel.to_owned()));
        match (discord, place) {
            (Ok(discord), Some((guild, channel))) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let mut starters = vec![];
                    let result = match discord
                        .threads(&guild, &channel, query.as_deref(), &tags, match_all, offset)
                        .await
                    {
                        Ok(page) => {
                            let snapshot = discord.snapshots().borrow().clone();
                            let names = snapshot.names.read();
                            let threads = snapshot
                                .servers
                                .iter()
                                .find(|server| server.id == guild)
                                .map(|server| {
                                    starters = post_starters(server, &names, &page.starters);
                                    page.threads
                                        .iter()
                                        .filter_map(|thread| {
                                            // A page's threads have no marks.
                                            discord::listed_thread(
                                                server,
                                                &names,
                                                thread,
                                                Default::default(),
                                            )
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            Ok((threads, page.more))
                        }
                        Err(error) => {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not list threads");
                            Err(format!("Couldn't load the threads: {error}"))
                        }
                    };
                    let _ = events.send(Event::Threads {
                        room,
                        query,
                        tags,
                        match_all,
                        offset,
                        result,
                        starters,
                    });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::Threads {
                    room,
                    query,
                    tags,
                    match_all,
                    offset,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
                    starters: vec![],
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::StartThread {
        room,
        message,
        name,
        private,
        location,
    }) = command
    {
        let place = discord::parse_room(&room)
            .map(|(guild, channel)| (guild.to_owned(), channel.to_owned()));
        let message = message
            .as_deref()
            .and_then(|item| item.strip_prefix("d:"))
            .map(str::to_owned);
        match (discord, place) {
            (Ok(discord), Some((guild, channel))) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .start_thread(
                            &guild,
                            &channel,
                            message.as_deref(),
                            &name,
                            private,
                            location,
                        )
                        .await
                        .map(|thread| discord::room_id(&guild, &thread))
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not start a thread"
                            );
                            format!("Couldn't start the thread: {error}")
                        });
                    let _ = events.send(Event::ThreadStarted { room, result });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::ThreadStarted {
                    room,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::PostInForum {
        room,
        title,
        tags,
        body,
        files,
    }) = command
    {
        let place =
            discord::parse_room(&room).map(|(guild, forum)| (guild.to_owned(), forum.to_owned()));
        match (discord, place) {
            (Ok(discord), Some((guild, forum))) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let files = files
                        .into_iter()
                        .map(|file| {
                            (
                                super::open_channel::upload_name(&file.name, file.spoiler),
                                file.path,
                            )
                        })
                        .collect();
                    let result = discord
                        .post_in_forum(&guild, &forum, &title, &tags, &body, files)
                        .await
                        .map(|post| discord::room_id(&guild, &post))
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not post in a forum"
                            );
                            format!("Couldn't create the post: {error}")
                        });
                    let _ = events.send(Event::ForumPosted { room, result });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::ForumPosted {
                    room,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::ViewForum { room }) = &command {
        if let (Ok(discord), Some((guild, forum))) = (discord, discord::parse_room(room)) {
            // Its posts come with the server's threads; it has no member list.
            discord.view(guild, None);
            // Its topic is the guidelines the form for a post shows.
            let topic = super::render::forum_topic(discord, guild, forum);
            let _ = events.send(Event::Topic {
                room: room.clone(),
                topic,
            });
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::Posts { room, posts }) = command {
        let place =
            discord::parse_room(&room).map(|(guild, forum)| (guild.to_owned(), forum.to_owned()));
        match (discord, place) {
            (Ok(discord), Some((guild, forum))) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let ids: Vec<&str> = posts
                        .iter()
                        .filter_map(|post| Some(discord::parse_room(post)?.1))
                        .collect();
                    let result = match discord.posts(&guild, &forum, &ids).await {
                        Ok(found) => {
                            let snapshot = discord.snapshots().borrow().clone();
                            let names = snapshot.names.read();
                            Ok(snapshot
                                .servers
                                .iter()
                                .find(|server| server.id == guild)
                                .map(|server| post_starters(server, &names, &found))
                                .unwrap_or_default())
                        }
                        Err(error) => {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not load posts");
                            Err(format!("Couldn't load the posts: {error}"))
                        }
                    };
                    let _ = events.send(Event::Posts { room, result });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::Posts {
                    room,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::CloseThreads) = command {
        if let Ok(discord) = discord {
            discord.forget_listed_threads();
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::Search {
        place,
        query,
        sort,
        offset,
    }) = command
    {
        // A DM is searched on its own, and a server as a whole.
        let scope = discord::parse_room(&place)
            .map(|(guild, channel)| (guild.to_owned(), Some(channel.to_owned())))
            .or_else(|| discord::parse_server(&place).map(|guild| (guild.to_owned(), None)));
        let found = {
            let query = query.clone();
            move |result| Event::Found {
                place: place.clone(),
                query: query.clone(),
                sort,
                offset,
                result,
            }
        };
        match (discord, scope) {
            (Ok(discord), Some((guild, channel))) => {
                let (discord, events) = (discord.clone(), events.clone());
                let previews = previews.clone();
                tokio::spawn(async move {
                    let indexing = || {
                        let _ = events.send(found(Ok(Searched::Indexing { again: true })));
                    };
                    let sort = match sort {
                        SearchSort::Newest => yapfast_discord::search::Sort::Newest,
                        SearchSort::Oldest => yapfast_discord::search::Sort::Oldest,
                        SearchSort::Relevant => yapfast_discord::search::Sort::Relevant,
                    };
                    let searched = discord
                        .search(&guild, channel.as_deref(), &query, sort, offset, &indexing)
                        .await;
                    let result = match searched {
                        Ok(yapfast_discord::service::Searched::Found(page)) => {
                            let mut hits = hits_in(&discord, &guild, &page.messages, &page.threads);
                            let mut found: Vec<_> = hits
                                .iter_mut()
                                .map(|hit| std::mem::take(&mut hit.message))
                                .collect();
                            with_previews(&discord, &previews, &page.messages, &mut found).await;
                            for (hit, message) in hits.iter_mut().zip(found) {
                                hit.message = message;
                            }
                            Ok(Searched::Page {
                                total: page.total,
                                hits,
                                words: page.words,
                                indexing_older: page.indexing_older,
                            })
                        }
                        Ok(yapfast_discord::service::Searched::Indexing) => {
                            Ok(Searched::Indexing { again: false })
                        }
                        Err(error) => {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not search");
                            Err(error.to_string())
                        }
                    };
                    let _ = events.send(found(result));
                });
            }
            (discord, _) => {
                let _ = events.send(found(Err(discord.err().unwrap_or(NOT_DISCORD).into())));
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::AddToGroup { room, users }) = command {
        let discord = match discord {
            Ok(discord) => discord.clone(),
            Err(why) => {
                let _ = events.send(Event::GroupChanged(Err(why.into())));
                return None;
            }
        };
        let events = events.clone();
        tokio::spawn(async move {
            let channel = room
                .as_deref()
                .and_then(discord::parse_room)
                .map(|(_, channel)| channel.to_owned());
            let result = match (&room, channel) {
                (Some(room), Some(channel)) => discord
                    .add_to_group(&channel, &users)
                    .await
                    .map(|()| room.clone()),
                (Some(_), None) => Err(anyhow::anyhow!(NOT_DISCORD)),
                (None, _) => discord
                    .create_group(&users)
                    .await
                    .map(|channel| discord::room_id(yapfast_discord::ready::PRIVATE, &channel)),
            };
            let result = result.map_err(|error| {
                tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not add to a group DM");
                if room.is_some() {
                    format!("Could not add them: {error}")
                } else {
                    format!("Could not make the group: {error}")
                }
            });
            let _ = events.send(Event::GroupChanged(result));
        });
        return None;
    }
    if let Command::Discord(DiscordCommand::ReadGroupIcon(path)) = command {
        let events = events.clone();
        tokio::spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                super::own_profile::read_shaped(&path, (512, 512), (128, 128), "a group icon")
            })
            .await
            .map_err(|_| "Could not read the group icon.".to_owned())
            .and_then(|res| res);
            let _ = events.send(Event::GroupIconRead(result));
        });
        return None;
    }
    if let Command::Discord(DiscordCommand::EditGroupDm { room, name, icon }) = command {
        let discord = match discord {
            Ok(discord) => discord.clone(),
            Err(why) => {
                let _ = events.send(Event::GroupEdited(Err(why.into())));
                return None;
            }
        };
        let events = events.clone();
        tokio::spawn(async move {
            let channel = discord::parse_room(&room).map(|(_, channel)| channel.to_owned());
            let result = match channel {
                Some(channel) => {
                    let encoded = icon.map(|picked| {
                        super::own_profile::picture(&picked)
                            .as_str()
                            .map(str::to_owned)
                    });
                    discord
                        .edit_group_dm(
                            &channel,
                            name.as_deref(),
                            encoded.as_ref().map(|opt| opt.as_deref()),
                        )
                        .await
                        .map_err(|error| {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not edit group DM");
                            format!("Could not update the group: {error}")
                        })
                }
                None => Err(NOT_DISCORD.to_owned()),
            };
            let _ = events.send(Event::GroupEdited(result));
        });
        return None;
    }
    if let Command::Discord(DiscordCommand::DiscoverServers {
        category,
        query,
        offset,
    }) = command
    {
        let discord = match discord {
            Ok(discord) => discord.clone(),
            Err(why) => {
                let _ = events.send(Event::DiscoverLoaded {
                    category,
                    query,
                    offset,
                    result: Err(why.into()),
                });
                return None;
            }
        };
        let events = events.clone();
        tokio::spawn(async move {
            let result = discord
                .discover_servers(category, &query, 24, offset)
                .await
                .map(|page| crate::chat::DiscoveryPage {
                    total: page.total,
                    guilds: page
                        .guilds
                        .into_iter()
                        .map(|guild| crate::chat::DiscoverableServer {
                            id: guild.id,
                            name: guild.name,
                            description: guild.description,
                            icon: guild.icon,
                            splash: guild.splash,
                            members: guild.members,
                            online: guild.online,
                            vanity_url: guild.vanity_url,
                            verified: guild.verified,
                            partnered: guild.partnered,
                        })
                        .collect(),
                })
                .map_err(|error| {
                    tracing::warn!(
                        failure = ?yapfast_discord::api::request_failure(&error),
                        "could not load server discovery"
                    );
                    format!("Could not load discoverable servers: {error}")
                });
            let _ = events.send(Event::DiscoverLoaded {
                category,
                query,
                offset,
                result,
            });
        });
        return None;
    }
    if let Command::Discord(DiscordCommand::ReadServerCreateIcon(path)) = command {
        let events = events.clone();
        tokio::spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                super::own_profile::read_shaped(&path, (512, 512), (128, 128), "a server icon")
            })
            .await
            .map_err(|_| "Could not read the server icon.".to_owned())
            .and_then(|res| res);
            let _ = events.send(Event::ServerCreateIconRead(result));
        });
        return None;
    }
    if let Command::Discord(DiscordCommand::CreateServer { name, icon }) = command {
        let discord = match discord {
            Ok(discord) => discord.clone(),
            Err(why) => {
                let _ = events.send(Event::ServerCreated(Err(why.into())));
                return None;
            }
        };
        let events = events.clone();
        tokio::spawn(async move {
            let encoded = icon.and_then(|picked| {
                super::own_profile::picture(&Some(picked))
                    .as_str()
                    .map(str::to_owned)
            });
            let result = discord
                .create_server(&name, encoded.as_deref())
                .await
                .map_err(|error| {
                    tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not create server");
                    format!("Could not create the server: {error}")
                });
            let _ = events.send(Event::ServerCreated(result));
        });
        return None;
    }
    if let Command::Discord(DiscordCommand::StartVoiceRecording { room, device }) = command {
        if let Err(error) = crate::voice_recorder::start(room, device, events.clone()) {
            tracing::warn!(
                failure = ?yapfast_discord::api::request_failure(&error),
                "could not start voice recording"
            );
            let _ = events.send(Event::VoiceRecordingEnded(Err(format!(
                "Could not start recording: {error}"
            ))));
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::CancelVoiceRecording) = command {
        tokio::task::spawn_blocking(crate::voice_recorder::cancel);
        return None;
    }
    if let Command::Discord(DiscordCommand::SendVoiceRecording {
        room,
        reply_to,
        reply_ping,
    }) = command
    {
        let discord = match discord {
            Ok(discord) => discord.clone(),
            Err(why) => {
                tokio::task::spawn_blocking(crate::voice_recorder::cancel);
                let _ = events.send(Event::VoiceRecordingEnded(Err(why.into())));
                return None;
            }
        };
        let events = events.clone();
        tokio::spawn(async move {
            let parsed = discord::parse_room(&room)
                .map(|(guild, channel)| (guild.to_owned(), channel.to_owned()));
            let room_for_finish = room.clone();
            let recorded = tokio::task::spawn_blocking(move || {
                crate::voice_recorder::finish(&room_for_finish)
            })
            .await
            .map_err(|_| "Voice recording failed.".to_owned())
            .and_then(|res| res.map_err(|error| format!("Could not finish recording: {error}")));
            let result = match (parsed, recorded) {
                (Some((guild, channel)), Ok(recorded)) => {
                    let nonce = yapfast_discord::message::nonce();
                    let reply_id = reply_to.as_deref().and_then(|item| item.strip_prefix("d:"));
                    let options = yapfast_discord::api::Sending {
                        nonce: &nonce,
                        reply: reply_id,
                        ping_reply: reply_ping,
                        silent: false,
                    };
                    discord
                        .send_voice_message(
                            &guild,
                            &channel,
                            recorded.ogg,
                            recorded.duration_secs,
                            &recorded.waveform,
                            options,
                        )
                        .await
                        .map(|_| ())
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not send voice message"
                            );
                            format!("Could not send voice message: {error}")
                        })
                }
                (None, _) => Err(NOT_DISCORD.to_owned()),
                (_, Err(error)) => Err(error),
            };
            let _ = events.send(Event::VoiceRecordingEnded(result));
        });
        return None;
    }
    if let Command::Discord(DiscordCommand::RemoveFromGroup { room, user }) = command {
        let discord = match discord {
            Ok(discord) => discord.clone(),
            Err(why) => {
                let _ = events.send(Event::PersonSaved(Err(why.into())));
                return None;
            }
        };
        let events = events.clone();
        tokio::spawn(async move {
            let result = match discord::parse_room(&room) {
                Some((_, channel)) => {
                    discord
                        .remove_from_group(channel, &user)
                        .await
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not remove member from group DM"
                            );
                            format!("Could not remove them from the group: {error}")
                        })
                }
                None => Err(NOT_DISCORD.to_owned()),
            };
            let _ = events.send(Event::PersonSaved(result));
        });
        return None;
    }
    if let Command::Discord(DiscordCommand::TransferGroupOwnership { room, user }) = command {
        let discord = match discord {
            Ok(discord) => discord.clone(),
            Err(why) => {
                let _ = events.send(Event::PersonSaved(Err(why.into())));
                return None;
            }
        };
        let events = events.clone();
        tokio::spawn(async move {
            let result = match discord::parse_room(&room) {
                Some((_, channel)) => discord
                    .transfer_group_ownership(channel, &user)
                    .await
                    .map_err(|error| {
                        tracing::warn!(
                            failure = ?yapfast_discord::api::request_failure(&error),
                            "could not transfer group DM ownership"
                        );
                        format!("Could not transfer group ownership: {error}")
                    }),
                None => Err(NOT_DISCORD.to_owned()),
            };
            let _ = events.send(Event::PersonSaved(result));
        });
        return None;
    }
    if let Command::Discord(DiscordCommand::CreateInvite {
        room,
        max_age,
        max_uses,
    }) = command
    {
        let channel = discord::parse_room(&room).map(|(_, channel)| channel.to_owned());
        match (discord, channel) {
            (Ok(discord), Some(channel)) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .create_invite(&channel, max_age, max_uses)
                        .await
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not make an invite"
                            );
                            format!("Could not make an invite: {error}")
                        });
                    let _ = events.send(Event::InviteMade { room, result });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::InviteMade {
                    room,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::SendInvite { user, room }) = command {
        let channel = discord::parse_room(&room).map(|(_, channel)| channel.to_owned());
        match (discord, channel) {
            (Ok(discord), Some(channel)) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord.send_invite(&user, &channel).await.map_err(|error| {
                        tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not send an invite");
                        format!("Couldn't send the invite: {error}")
                    });
                    let _ = events.send(Event::InviteSent { user, room, result });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::InviteSent {
                    user,
                    room,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::SendInviteLink { user, server, code }) = command {
        let discord = match discord {
            Ok(discord) => discord.clone(),
            Err(why) => {
                let _ = events.send(Event::InviteSent {
                    user,
                    room: server,
                    result: Err(why.into()),
                });
                return None;
            }
        };
        let events = events.clone();
        tokio::spawn(async move {
            let result = discord
                .send_invite_link(&user, &code)
                .await
                .map_err(|error| {
                    tracing::warn!(error = format!("{error:#}"), "could not send an invite");
                    format!("Couldn't send the invite: {error}")
                });
            let _ = events.send(Event::InviteSent {
                user,
                room: server,
                result,
            });
        });
        return None;
    }
    if let Command::Discord(DiscordCommand::ResolveInvite { code, typed }) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .invite(&code, typed.as_deref())
                        .await
                        .map(|preview| invite_preview(&preview))
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not look up an invite"
                            );
                            error.to_string()
                        });
                    let _ = events.send(Event::InviteResolved { code, result });
                });
            }
            Err(error) => {
                let _ = events.send(Event::InviteResolved {
                    code,
                    result: Err(error.into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::JoinServer { preview, from_link }) = command {
        let code = preview.code.clone();
        let invite = discord::parse_room(&preview.room).map(|(guild, channel)| {
            yapfast_discord::invite::Preview {
                code: preview.code.clone(),
                guild: guild.to_owned(),
                name: preview.name.clone(),
                icon: preview.icon.clone(),
                channel: channel.to_owned(),
                channel_name: preview.channel.clone(),
                channel_type: preview.channel_type,
                members: preview.members,
                online: preview.online,
            }
        });
        match (discord, invite) {
            (Ok(discord), Some(invite)) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    use yapfast_discord::invite::JoinFrom;
                    let from = if from_link {
                        JoinFrom::Link
                    } else {
                        JoinFrom::Dialog
                    };
                    let captchas = events.clone();
                    let result = discord
                        .join_invite(&invite, from, |page| {
                            let _ = captchas.send(Event::JoinCaptcha {
                                code: invite.code.clone(),
                                page: page.to_owned(),
                            });
                        })
                        .await
                        .map(|joined| JoinedServer {
                            server: discord::server_id(&joined.guild),
                            room: discord::room_id(&joined.guild, &joined.channel),
                            form: joined.verification_form,
                        })
                        .map_err(|error| {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not join a server");
                            format!("Couldn't join the server: {error}")
                        });
                    let _ = events.send(Event::ServerJoined { code, result });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::ServerJoined {
                    code,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::LoadOnboarding {
        server,
        prompts,
        verification,
    }) = command
    {
        let guild = discord::parse_server(&server).map(str::to_owned);
        match (discord, guild) {
            (Ok(discord), Some(guild)) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result: Result<chat::OnboardingData, String> = async {
                        let mut data = chat::OnboardingData::default();
                        if prompts {
                            let loaded = discord
                                .guild_onboarding(&guild)
                                .await
                                .map_err(|error| format!("Couldn't load onboarding: {error}"))?;
                            data.responses = loaded.responses;
                            data.prompts = loaded
                                .prompts
                                .into_iter()
                                .map(|prompt| chat::OnboardingPrompt {
                                    id: prompt.id,
                                    title: prompt.title,
                                    single_select: prompt.single_select,
                                    required: prompt.required,
                                    in_onboarding: prompt.in_onboarding,
                                    options: prompt
                                        .options
                                        .into_iter()
                                        .map(|option| chat::OnboardingOption {
                                            id: option.id,
                                            title: option.title,
                                            description: option.description,
                                            emoji: option.emoji.as_ref().map(discord::shown_emoji),
                                        })
                                        .collect(),
                                })
                                .collect();
                        }
                        if verification {
                            let form = discord
                                .member_verification(&guild)
                                .await
                                .map_err(|error| format!("Couldn't load server rules: {error}"))?;
                            data.verification = Some(to_chat_verification(form));
                        }
                        Ok(data)
                    }
                    .await;
                    let _ = events.send(Event::OnboardingLoaded { server, result });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::OnboardingLoaded {
                    server,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::SubmitOnboarding {
        server,
        onboarding,
        verification,
    }) = command
    {
        let guild = discord::parse_server(&server).map(str::to_owned);
        match (discord, guild) {
            (Ok(discord), Some(guild)) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result: Result<(), String> = async {
                        if let Some(submission) = onboarding {
                            let prompts_seen = submission.prompts_seen.into_iter().collect();
                            let responses_seen = submission.responses_seen.into_iter().collect();
                            discord
                                .submit_onboarding(
                                    &guild,
                                    &submission.responses,
                                    &prompts_seen,
                                    &responses_seen,
                                    submission.update,
                                )
                                .await
                                .map_err(|error| {
                                    format!("Couldn't save onboarding answers: {error}")
                                })?;
                        }
                        if let Some(form) = verification {
                            let fields: Vec<_> = form
                                .fields
                                .into_iter()
                                .map(to_discord_verification_field)
                                .collect();
                            discord
                                .submit_member_verification(
                                    &guild,
                                    form.version.as_deref(),
                                    &fields,
                                )
                                .await
                                .map_err(|error| {
                                    format!("Couldn't submit server verification: {error}")
                                })?;
                        }
                        Ok(())
                    }
                    .await;
                    let _ = events.send(Event::OnboardingSubmitted { server, result });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::OnboardingSubmitted {
                    server,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::ResolveEvent { guild, event }) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .scheduled_event(&guild, &event)
                        .await
                        .map(|preview| event_preview(&preview))
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not look up a scheduled event"
                            );
                            error.to_string()
                        });
                    let _ = events.send(Event::EventResolved { event, result });
                });
            }
            Err(error) => {
                let _ = events.send(Event::EventResolved {
                    event,
                    result: Err(error.into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::SetEventInterest {
        preview,
        interested,
    }) = command
    {
        let event = preview.event.clone();
        let guild = preview.guild.clone();
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .set_event_interest(&guild, &event, interested)
                        .await
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not change event interest"
                            );
                            format!("Couldn't change your interest: {error}")
                        });
                    let _ = events.send(Event::EventInterestSet {
                        event,
                        interested,
                        result,
                    });
                });
            }
            Err(error) => {
                let _ = events.send(Event::EventInterestSet {
                    event,
                    interested,
                    result: Err(error.into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::LoadQuests { generation }) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .quests()
                        .await
                        .map(|(offered, claimed)| {
                            (
                                offered.into_iter().map(quest).collect(),
                                claimed.into_iter().map(quest).collect(),
                            )
                        })
                        .map_err(|error| {
                            tracing::warn!(error = format!("{error:#}"), "could not list quests");
                            format!("Couldn't load quests: {error}")
                        });
                    let _ = events.send(Event::QuestsLoaded { generation, result });
                });
            }
            Err(error) => {
                let _ = events.send(Event::QuestsLoaded {
                    generation,
                    result: Err(error.into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::AcceptQuest { generation, id }) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord.enroll_quest(&id).await.map_err(|error| {
                        tracing::warn!(error = format!("{error:#}"), "could not accept a quest");
                        format!("Couldn't accept the quest: {error}")
                    });
                    let _ = events.send(Event::QuestAccepted {
                        generation,
                        id,
                        result,
                    });
                });
            }
            Err(error) => {
                let _ = events.send(Event::QuestAccepted {
                    generation,
                    id,
                    result: Err(error.into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::ReportQuestVideo {
        generation,
        id,
        seconds,
        target,
    }) = command
    {
        // A report that doesn't arrive is no loss: the next carries more.
        let Ok(discord) = discord else {
            return None;
        };
        let (discord, events) = (discord.clone(), events.clone());
        tokio::spawn(async move {
            let result = discord
                .quest_video_progress(&id, seconds, target)
                .await
                .map(|(status, done)| (quest_status(status), done))
                .map_err(|error| {
                    tracing::warn!(
                        error = format!("{error:#}"),
                        "could not tell Discord how much of a quest's video was watched"
                    );
                    format!("Couldn't count the video: {error}")
                });
            let _ = events.send(Event::QuestProgress {
                generation,
                id,
                result,
            });
        });
        return None;
    }
    if let Command::Discord(DiscordCommand::ClaimQuest { generation, id }) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let captchas = events.clone();
                    let shown = id.clone();
                    let result = discord
                        .claim_quest(&id, |page| {
                            let _ = captchas.send(Event::QuestCaptcha {
                                generation,
                                id: shown.clone(),
                                page: page.to_owned(),
                            });
                        })
                        .await
                        .map_err(|error| {
                            tracing::warn!(
                                error = format!("{error:#}"),
                                "could not claim a quest's reward"
                            );
                            format!("Couldn't claim the reward: {error}")
                        });
                    let _ = events.send(Event::QuestClaimed {
                        generation,
                        id,
                        result,
                    });
                });
            }
            Err(error) => {
                let _ = events.send(Event::QuestClaimed {
                    generation,
                    id,
                    result: Err(error.into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::LoadShop { generation }) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .shop()
                        .await
                        .map(|(categories, orbs)| {
                            (categories.into_iter().map(category).collect(), orbs)
                        })
                        .map_err(|error| {
                            tracing::warn!(error = format!("{error:#}"), "could not list the shop");
                            format!("Couldn't load the Shop: {error}")
                        });
                    let _ = events.send(Event::ShopLoaded { generation, result });
                });
            }
            Err(error) => {
                let _ = events.send(Event::ShopLoaded {
                    generation,
                    result: Err(error.into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::BuyProduct { generation, sku }) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord.buy_with_orbs(&sku).await.map_err(|error| {
                        tracing::warn!(error = format!("{error:#}"), "could not buy a product");
                        format!("Couldn't buy it: {error}")
                    });
                    let _ = events.send(Event::ProductBought {
                        generation,
                        sku,
                        result,
                    });
                });
            }
            Err(error) => {
                let _ = events.send(Event::ProductBought {
                    generation,
                    sku,
                    result: Err(error.into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::ResolveGift { code }) = command {
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .gift(&code)
                        .await
                        .map(gift_preview)
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not look up a gift"
                            );
                            error.to_string()
                        });
                    let _ = events.send(Event::GiftResolved { code, result });
                });
            }
            Err(error) => {
                let _ = events.send(Event::GiftResolved {
                    code,
                    result: Err(error.into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::RedeemGift { code, room }) = command {
        let channel = room
            .as_deref()
            .and_then(discord::parse_room)
            .map(|(_, channel)| channel.to_owned());
        match discord {
            Ok(discord) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .redeem_gift(&code, channel.as_deref())
                        .await
                        .map_err(|error| {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not redeem a gift");
                            format!("Couldn't redeem the gift: {error}")
                        });
                    let _ = events.send(Event::GiftRedeemed { code, result });
                });
            }
            Err(error) => {
                let _ = events.send(Event::GiftRedeemed {
                    code,
                    result: Err(error.into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::ResolveOAuth { query }) = command {
        let request = yapfast_discord::oauth::Request::parse(&query);
        match (discord, request) {
            (Ok(discord), Some(request)) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .oauth_preview(&request)
                        .await
                        .map(|preview| oauth_preview(&query, &preview, &request))
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not look up an authorization"
                            );
                            error.to_string()
                        });
                    let _ = events.send(Event::OAuthResolved { query, result });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::OAuthResolved {
                    query,
                    result: Err(discord
                        .err()
                        .unwrap_or("That isn't an authorization link.")
                        .into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::AuthorizeOAuth { query, guild }) = command {
        let request = yapfast_discord::oauth::Request::parse(&query);
        match (discord, request) {
            (Ok(discord), Some(request)) => {
                let (discord, events) = (discord.clone(), events.clone());
                tokio::spawn(async move {
                    let result = discord
                        .authorize_oauth(&request, guild.as_deref())
                        .await
                        .map_err(|error| {
                            tracing::warn!(
                                failure = ?yapfast_discord::api::request_failure(&error),
                                "could not authorize an application"
                            );
                            format!("Couldn't authorize it: {error}")
                        });
                    let _ = events.send(Event::OAuthAuthorized { query, result });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::OAuthAuthorized {
                    query,
                    result: Err(discord
                        .err()
                        .unwrap_or("That isn't an authorization link.")
                        .into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(DiscordCommand::OpenThread { room, beside }) = command {
        let place =
            discord::parse_room(&room).map(|(guild, thread)| (guild.to_owned(), thread.to_owned()));
        match (discord, place) {
            (Ok(discord), Some((guild, thread))) => {
                let (discord, events) = (discord.clone(), events.clone());
                // Now, before the list of threads it was in may close.
                let listed = discord.listed_thread(&thread);
                tokio::spawn(async move {
                    let result = discord
                        .open_thread(&guild, &thread, listed, beside)
                        .await
                        .map_err(|error| {
                            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not open a thread");
                            format!("Couldn't open the thread: {error}")
                        });
                    let _ = events.send(Event::ThreadOpened { room, result });
                });
            }
            (discord, _) => {
                let _ = events.send(Event::ThreadOpened {
                    room,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
                });
            }
        }
        return None;
    }
    if let Command::Discord(
        command @ (DiscordCommand::LeaveServer { .. } | DiscordCommand::LeaveGroup { .. }),
    ) = command
    {
        leave(command, discord, events);
        return None;
    }
    if let Command::Discord(DiscordCommand::SetServerPrivacy { server, privacy }) = command {
        set_server_privacy(server, privacy, discord, events);
        return None;
    }
    if let Command::Discord(
        command @ (DiscordCommand::CreateChannel { .. }
        | DiscordCommand::ChannelSettings { .. }
        | DiscordCommand::EditThread { .. }
        | DiscordCommand::EditChannel { .. }
        | DiscordCommand::DeleteChannel { .. }),
    ) = command
    {
        manage_channel(command, discord, events);
        return None;
    }
    if let Command::Discord(
        command @ (DiscordCommand::Relationship { .. }
        | DiscordCommand::Note { .. }
        | DiscordCommand::SetNote { .. }
        | DiscordCommand::SetNickname { .. }
        | DiscordCommand::CloseDm { .. }
        | DiscordCommand::Mute { .. }
        | DiscordCommand::ThreadNotifications { .. }
        | DiscordCommand::Notifications { .. }
        | DiscordCommand::FolderNotifications { .. }
        | DiscordCommand::PinChannel { .. }
        | DiscordCommand::MoveChannels { .. }
        | DiscordCommand::FollowChannel { .. }
        | DiscordCommand::ShowAllChannels { .. }
        | DiscordCommand::JoinThread { .. }
        | DiscordCommand::Member { .. }),
    ) = command
    {
        change_person(command, discord, events);
        return None;
    }
    Some(command)
}

/// Whether a member's change comes from a dialog, which waits for how it
/// went; a role, the end of a timeout, or a change to their voice is
/// chosen from the menu.
fn from_dialog(change: &MemberChange) -> bool {
    !matches!(
        change,
        MemberChange::Role { .. }
            | MemberChange::Timeout { until_ms: None, .. }
            | MemberChange::ServerMute(_)
            | MemberChange::ServerDeafen(_)
            | MemberChange::Move(_)
    )
}

/// Carries out a choice from a Discord server's, category's or channel's
/// menu that makes, reads, changes or deletes a channel, and says how it went.
/// Leaves a Discord server or group DM, answering with [`Event::Left`].
fn leave(
    command: DiscordCommand,
    discord: Result<&Discord, &str>,
    events: &UnboundedSender<Event>,
) {
    let (place, target) = match command {
        DiscordCommand::LeaveServer { server } => {
            let guild = discord::parse_server(&server).map(str::to_owned);
            (server, guild.map(|guild| (guild, None)))
        }
        DiscordCommand::LeaveGroup { room, silent } => {
            let channel = discord::parse_room(&room)
                .filter(|(guild, _)| *guild == discord::DM_GUILD)
                .map(|(_, channel)| channel.to_owned());
            (room, channel.map(|channel| (channel, Some(silent))))
        }
        _ => return,
    };
    let (discord, (id, silent)) = match (discord, target) {
        (Ok(discord), Some(target)) => (discord.clone(), target),
        (discord, _) => {
            let _ = events.send(Event::Left {
                place,
                result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
            });
            return;
        }
    };
    let events = events.clone();
    tokio::spawn(async move {
        let (result, what) = match silent {
            None => (discord.leave_server(&id).await, "server"),
            Some(silent) => (discord.leave_group(&id, silent).await, "group"),
        };
        let result = result.map_err(|error| {
            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), what, "could not leave");
            format!("Couldn't leave the {what}: {error}")
        });
        let _ = events.send(Event::Left { place, result });
    });
}

/// Saves a Discord server's privacy settings, answering with
/// [`Event::ServerPrivacySaved`].
fn set_server_privacy(
    server: String,
    privacy: crate::chat::ServerPrivacy,
    discord: Result<&Discord, &str>,
    events: &UnboundedSender<Event>,
) {
    let guild = discord::parse_server(&server).map(str::to_owned);
    let (discord, guild) = match (discord, guild) {
        (Ok(discord), Some(guild)) => (discord.clone(), guild),
        (discord, _) => {
            let _ = events.send(Event::ServerPrivacySaved {
                server,
                result: Err(discord.err().unwrap_or(NOT_DISCORD).into()),
            });
            return;
        }
    };
    let events = events.clone();
    tokio::spawn(async move {
        let settings = yapfast_discord::settings::ServerPrivacy {
            direct_messages: privacy.direct_messages,
            message_requests: privacy.message_requests,
            activity_status: privacy.activity_status,
            activity_joining: privacy.activity_joining,
        };
        let result = discord
            .set_server_privacy(&guild, settings)
            .await
            .map_err(|error| {
                tracing::warn!(
                    failure = ?yapfast_discord::api::request_failure(&error),
                    guild,
                    "could not save server privacy settings"
                );
                format!("Couldn't save privacy settings: {error}")
            });
        let _ = events.send(Event::ServerPrivacySaved { server, result });
    });
}

fn voice_regions(
    regions: Vec<yapfast_discord::service::VoiceRegion>,
) -> Vec<crate::chat::VoiceRegion> {
    regions
        .into_iter()
        .map(|region| crate::chat::VoiceRegion {
            id: region.id,
            name: region.name,
        })
        .collect()
}

fn manage_channel(
    command: DiscordCommand,
    discord: Result<&Discord, &str>,
    events: &UnboundedSender<Event>,
) {
    use crate::chat::{ChannelKind, ChannelSettings};
    let discord = match discord {
        Ok(discord) => discord.clone(),
        Err(why) => {
            let _ = events.send(match command {
                DiscordCommand::ChannelSettings { room, .. } => Event::ChannelLoaded {
                    room,
                    result: Err(why.into()),
                },
                _ => Event::ChannelSaved(Err(why.into())),
            });
            return;
        }
    };
    let events = events.clone();
    let channel = |room: &str| discord::parse_room(room).map(|(_, channel)| channel.to_owned());
    let settings = |settings: &ChannelSettings| yapfast_discord::service::ChannelSettings {
        name: settings.name.clone(),
        topic: settings.topic.clone(),
        slowmode: settings.slowmode,
        nsfw: settings.nsfw,
        rtc_region: settings.rtc_region.clone(),
    };
    tokio::spawn(async move {
        let (result, what) = match command {
            DiscordCommand::ChannelSettings { room, voice } => {
                let result = match discord::parse_room(&room) {
                    Some((guild, id)) => async {
                        let regions = async {
                            if voice {
                                discord.voice_regions(Some(guild)).await
                            } else {
                                Ok(Vec::new())
                            }
                        };
                        let (known, regions) = tokio::join!(discord.channel_settings(id), regions);
                        let known = known?;
                        let voice_regions_unavailable = regions.is_err();
                        Ok::<_, anyhow::Error>(ChannelSettings {
                            name: known.name,
                            topic: known.topic,
                            slowmode: known.slowmode,
                            nsfw: known.nsfw,
                            rtc_region: known.rtc_region,
                            voice_regions: voice_regions(regions.unwrap_or_default()).into(),
                            voice_regions_unavailable,
                        })
                    }
                    .await
                    .map_err(|error| format!("Couldn't load the channel: {error}")),
                    None => Err(NOT_DISCORD.into()),
                };
                let _ = events.send(Event::ChannelLoaded { room, result });
                return;
            }
            DiscordCommand::CreateChannel {
                server,
                kind,
                parent,
                copy_of,
                settings: chosen,
            } => {
                let guild = discord::parse_server(&server)
                    .unwrap_or_default()
                    .to_owned();
                let code = match kind {
                    ChannelKind::Text => 0,
                    ChannelKind::Voice => 2,
                    ChannelKind::Category => 4,
                };
                let parent = parent.as_deref().and_then(channel);
                let copy_of = copy_of.as_deref().and_then(channel);
                let chosen = settings(&chosen);
                let made = discord
                    .stepping_up(|| {
                        discord.create_channel(
                            &guild,
                            code,
                            parent.as_deref(),
                            copy_of.as_deref(),
                            &chosen,
                        )
                    })
                    .await
                    .map(|id| Some(discord::room_id(&guild, &id)));
                (made, "make the channel")
            }
            DiscordCommand::EditThread { room, edit } => {
                use crate::chat::ThreadEdit;
                let body = match edit {
                    ThreadEdit::Name(name) => serde_json::json!({"name": name}),
                    ThreadEdit::Tags(tags) => serde_json::json!({"applied_tags": tags}),
                    ThreadEdit::Archived(archived) => serde_json::json!({"archived": archived}),
                };
                let result = match channel(&room) {
                    Some(id) => discord
                        .stepping_up(|| discord.edit_thread(&id, &body))
                        .await
                        .map(|()| None),
                    None => Err(anyhow::anyhow!(NOT_DISCORD)),
                };
                (result, "update the thread")
            }
            DiscordCommand::EditChannel {
                room,
                kind,
                settings: chosen,
                change_region,
            } => {
                let chosen = settings(&chosen);
                let result = match channel(&room) {
                    Some(id) => discord
                        .stepping_up(|| {
                            discord.edit_channel(
                                &id,
                                kind == ChannelKind::Text,
                                &chosen,
                                change_region,
                            )
                        })
                        .await
                        .map(|()| None),
                    None => Err(anyhow::anyhow!(NOT_DISCORD)),
                };
                (result, "save the channel")
            }
            DiscordCommand::DeleteChannel { room } => {
                let result = match channel(&room) {
                    Some(id) => discord
                        .stepping_up(|| discord.delete_channel(&id))
                        .await
                        .map(|()| None),
                    None => Err(anyhow::anyhow!(NOT_DISCORD)),
                };
                (result, "delete the channel")
            }
            _ => return,
        };
        let result = result.map_err(|error| {
            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not {what}");
            format!("Couldn't {what}: {error}")
        });
        let _ = events.send(Event::ChannelSaved(result));
    });
}

/// Whether `muting` mutes, and for how many seconds; none for good.
fn mute(muting: Muting) -> (bool, Option<u64>) {
    match muting {
        Muting::Off => (false, None),
        Muting::Minutes(minutes) => (true, Some(u64::from(minutes) * 60)),
        Muting::Always => (true, None),
    }
}

/// A change to notification settings as the Discord service takes it.
fn notification_change(change: NotificationChange) -> yapfast_discord::notifications::Change {
    use yapfast_discord::notifications::{Change, Level};
    match change {
        NotificationChange::Mute(muting) => {
            let (muted, seconds) = mute(muting);
            Change::Mute { muted, seconds }
        }
        NotificationChange::Level(level) => Change::Level(level.map(|level| match level {
            NotifyLevel::All => Level::All,
            NotifyLevel::Mentions => Level::Mentions,
            NotifyLevel::Nothing => Level::Nothing,
        })),
        NotificationChange::HideMuted(on) => Change::HideMutedChannels(on),
        NotificationChange::SuppressEveryone(on) => Change::SuppressEveryone(on),
        NotificationChange::SuppressRoles(on) => Change::SuppressRoles(on),
    }
}

/// Carries out a choice from a DM's menu: a change to a relationship, a note
/// or a nickname, or to the DM itself. Each says how it went.
fn change_person(
    command: DiscordCommand,
    discord: Result<&Discord, &str>,
    events: &UnboundedSender<Event>,
) {
    let discord = match discord {
        Ok(discord) => discord.clone(),
        Err(why) => {
            let _ = events.send(match command {
                DiscordCommand::Note { user } => Event::Note {
                    user,
                    result: Err(why.into()),
                },
                DiscordCommand::SetNote { .. } | DiscordCommand::SetNickname { .. } => {
                    Event::PersonSaved(Err(why.into()))
                }
                DiscordCommand::Member { change, .. } if from_dialog(&change) => {
                    Event::PersonSaved(Err(why.into()))
                }
                _ => Event::Error(why.into()),
            });
            return;
        }
    };
    let events = events.clone();
    let channel = |room: &str| {
        discord::parse_room(room)
            .map(|(_, channel)| channel.to_owned())
            .unwrap_or_default()
    };
    tokio::spawn(async move {
        let (result, what) = match command {
            DiscordCommand::Note { user } => {
                let result = discord.note(&user).await.map_err(|error| error.to_string());
                let _ = events.send(Event::Note { user, result });
                return;
            }
            DiscordCommand::SetNote { user, note } => {
                let result = discord.set_note(&user, &note).await;
                let _ = events.send(Event::PersonSaved(
                    result.map_err(|error| error.to_string()),
                ));
                return;
            }
            DiscordCommand::SetNickname { user, nickname } => {
                let result = discord.set_friend_nickname(&user, &nickname).await;
                let _ = events.send(Event::PersonSaved(
                    result.map_err(|error| error.to_string()),
                ));
                return;
            }
            DiscordCommand::Member {
                server,
                user,
                change,
            } => {
                let guild = discord::parse_server(&server).unwrap_or_default();
                let dialog = from_dialog(&change);
                let (result, what) = match change {
                    MemberChange::Nickname(nick) => (
                        discord
                            .stepping_up(|| discord.set_member_nick(guild, &user, &nick))
                            .await,
                        "change the nickname",
                    ),
                    MemberChange::Role { role, add } => (
                        discord
                            .stepping_up(|| discord.member_role(guild, &user, &role, add))
                            .await,
                        if add {
                            "give the role"
                        } else {
                            "take the role away"
                        },
                    ),
                    MemberChange::Timeout { until_ms, reason } => (
                        discord
                            .stepping_up(|| discord.time_out(guild, &user, until_ms, &reason))
                            .await,
                        if until_ms.is_some() {
                            "time them out"
                        } else {
                            "remove the timeout"
                        },
                    ),
                    MemberChange::Kick { reason } => (
                        discord
                            .stepping_up(|| discord.kick(guild, &user, &reason))
                            .await,
                        "kick them",
                    ),
                    MemberChange::Ban {
                        delete_seconds,
                        reason,
                    } => (
                        discord
                            .stepping_up(|| discord.ban(guild, &user, delete_seconds, &reason))
                            .await,
                        "ban them",
                    ),
                    MemberChange::ServerMute(mute) => (
                        discord
                            .stepping_up(|| discord.server_mute(guild, &user, mute))
                            .await,
                        if mute {
                            "server mute them"
                        } else {
                            "unmute them"
                        },
                    ),
                    MemberChange::ServerDeafen(deaf) => (
                        discord
                            .stepping_up(|| discord.server_deafen(guild, &user, deaf))
                            .await,
                        if deaf {
                            "server deafen them"
                        } else {
                            "undeafen them"
                        },
                    ),
                    MemberChange::Move(to) => {
                        let channel = to
                            .as_deref()
                            .and_then(discord::parse_room)
                            .map(|(_, channel)| channel);
                        (
                            discord
                                .stepping_up(|| discord.move_member(guild, &user, channel))
                                .await,
                            if to.is_some() {
                                "move them"
                            } else {
                                "disconnect them"
                            },
                        )
                    }
                };
                if !dialog {
                    (result, what)
                } else {
                    if let Err(error) = &result {
                        tracing::warn!(failure = ?yapfast_discord::api::request_failure(error), "could not {what}");
                    }
                    let result = result.map_err(|error| format!("Could not {what}: {error}"));
                    let _ = events.send(Event::PersonSaved(result));
                    return;
                }
            }
            DiscordCommand::Relationship {
                user,
                change,
                location,
            } => match change {
                RelationshipChange::Unfriend => {
                    (discord.unfriend(&user, location).await, "remove the friend")
                }
                RelationshipChange::Block => {
                    (discord.block(&user, true, location).await, "block them")
                }
                RelationshipChange::Unblock => {
                    (discord.block(&user, false, location).await, "unblock them")
                }
                RelationshipChange::Ignore => (discord.ignore(&user, true).await, "ignore them"),
                RelationshipChange::Unignore => {
                    (discord.ignore(&user, false).await, "stop ignoring them")
                }
            },
            DiscordCommand::CloseDm { room } => {
                (discord.close_dm(&channel(&room)).await, "close the DM")
            }
            DiscordCommand::Notifications { place, change } => {
                let (guild, channel) = match discord::parse_room(&place) {
                    Some((guild, channel)) => (guild, Some(channel)),
                    None => (discord::parse_server(&place).unwrap_or_default(), None),
                };
                let result = discord
                    .change_notifications(guild, channel, notification_change(change))
                    .await;
                (result, "change the notification settings")
            }
            DiscordCommand::ThreadNotifications { room, change } => {
                let result = match discord::parse_room(&room) {
                    Some((_, channel)) => {
                        discord
                            .change_thread_notifications(channel, notification_change(change))
                            .await
                    }
                    None => Err(anyhow::anyhow!(NOT_DISCORD)),
                };
                (result, "change the thread's notification settings")
            }
            DiscordCommand::FolderNotifications { servers, change } => {
                let guilds: Vec<&str> = servers
                    .iter()
                    .filter_map(|server| discord::parse_server(server))
                    .collect();
                let result = discord
                    .change_servers_notifications(&guilds, notification_change(change))
                    .await;
                (result, "change the folder's notification settings")
            }
            DiscordCommand::PinChannel { room, flags } => {
                let result = match discord::parse_room(&room) {
                    Some((guild, channel)) => discord.channel_flags(guild, channel, flags).await,
                    None => Err(anyhow::anyhow!(NOT_DISCORD)),
                };
                let pinned = flags & yapfast_discord::notifications::PINNED != 0;
                (
                    result,
                    if pinned {
                        "pin the channel"
                    } else {
                        "unpin the channel"
                    },
                )
            }
            DiscordCommand::MoveChannels {
                server,
                placements,
                lock,
            } => {
                let id = |room: &str| {
                    discord::parse_room(room).map_or_else(String::new, |(_, id)| id.to_owned())
                };
                let placements: Vec<_> = placements
                    .iter()
                    .map(|placement| yapfast_discord::ready::Placement {
                        id: id(&placement.room),
                        position: placement.position,
                        parent: placement
                            .parent
                            .as_ref()
                            .map(|parent| parent.as_deref().map(id)),
                    })
                    .collect();
                let lock = lock.as_deref().map(id);
                let result = match discord::parse_server(&server) {
                    Some(guild) => {
                        discord
                            .stepping_up(|| {
                                discord.move_channels(guild, placements.clone(), lock.as_deref())
                            })
                            .await
                    }
                    None => Err(anyhow::anyhow!(NOT_DISCORD)),
                };
                (result, "move the channel")
            }
            DiscordCommand::FollowChannel { room, flags } => {
                let result = match discord::parse_room(&room) {
                    Some((guild, channel)) => discord.channel_flags(guild, channel, flags).await,
                    None => Err(anyhow::anyhow!(NOT_DISCORD)),
                };
                let followed = yapfast_discord::notifications::Override {
                    flags,
                    ..Default::default()
                }
                .followed();
                (
                    result,
                    if followed {
                        "add it to the channel list"
                    } else {
                        "remove it from the channel list"
                    },
                )
            }
            DiscordCommand::ShowAllChannels {
                server,
                flags,
                follow,
            } => {
                let result = match discord::parse_server(&server) {
                    Some(guild) => discord.show_all_channels(guild, flags, &follow).await,
                    None => Err(anyhow::anyhow!(NOT_DISCORD)),
                };
                (result, "change which channels show")
            }
            DiscordCommand::JoinThread {
                room,
                join,
                location,
            } => (
                discord.join_thread(&channel(&room), join, location).await,
                if join {
                    "join the thread"
                } else {
                    "leave the thread"
                },
            ),
            DiscordCommand::Mute { room, muting } => {
                let (muted, seconds) = mute(muting);
                let result = discord.mute_private(&channel(&room), muted, seconds).await;
                (
                    result,
                    if muted {
                        "mute the DM"
                    } else {
                        "unmute the DM"
                    },
                )
            }
            _ => return,
        };
        if let Err(error) = result {
            tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "could not {what}");
            let _ = events.send(Event::Error(format!("Could not {what}: {error}")));
        }
    });
}

/// Forum posts' first messages from Discord, by room id, as their cards
/// show them.
fn post_starters(
    server: &yapfast_discord::ready::Server,
    names: &yapfast_discord::message::Names,
    starters: &yapfast_discord::service::Starters,
) -> crate::chat::PostStarters {
    starters
        .iter()
        .map(|(post, starter)| {
            (
                discord::room_id(&server.id, post),
                starter
                    .as_ref()
                    .map(|starter| discord::post_starter(server, names, starter)),
            )
        })
        .collect()
}

/// The places used as [`Event::PlacesUsed`] carries them.
pub(super) fn places_used(
    places: Vec<(String, yapfast_discord::frecency::Uses)>,
) -> Vec<(String, crate::chat::PlaceUses)> {
    places
        .into_iter()
        .map(|(id, uses)| {
            let uses = crate::chat::PlaceUses {
                total: uses.total,
                recent: uses.recent,
            };
            (id, uses)
        })
        .collect()
}

/// The favourite and used emoji, as the application keeps them.
pub(super) fn emojis(emojis: yapfast_discord::frecency::Emojis) -> crate::chat::DiscordEmojis {
    crate::chat::DiscordEmojis {
        favorites: emojis.favorites,
        used: emojis.used.map(places_used),
        reactions: emojis.reactions.map(places_used),
        sticker_favorites: emojis.sticker_favorites,
        stickers_used: emojis.stickers_used.map(places_used),
    }
}

/// What an invite shows, as the application keeps it.
fn invite_preview(preview: &yapfast_discord::invite::Preview) -> InvitePreview {
    InvitePreview {
        code: preview.code.clone(),
        server: discord::server_id(&preview.guild),
        name: preview.name.clone(),
        icon: preview.icon.clone(),
        room: discord::room_id(&preview.guild, &preview.channel),
        channel: preview.channel_name.clone(),
        channel_type: preview.channel_type,
        voice: preview.voice(),
        members: preview.members,
        online: preview.online,
    }
}

fn event_preview(preview: &yapfast_discord::scheduled_event::Preview) -> EventPreview {
    EventPreview {
        event: preview.id.clone(),
        guild: preview.guild.clone(),
        name: preview.name.clone(),
        description: preview.description.clone(),
        starts_at: unix_seconds(&preview.starts_at),
        ends_at: preview.ends_at.as_deref().map(unix_seconds),
        room: preview
            .channel
            .as_deref()
            .map(|channel| discord::room_id(&preview.guild, channel)),
        location: preview.location.clone(),
        creator: preview.creator.clone(),
        interested_count: preview.interested_count,
        active: preview.active,
        over: preview.over,
        interested: preview.interested,
    }
}

/// A Discord timestamp in Unix seconds; 0 for one Discord wrote oddly.
fn unix_seconds(timestamp: &str) -> u64 {
    chrono::DateTime::parse_from_rfc3339(timestamp)
        .map(|time| u64::try_from(time.timestamp()).unwrap_or_default())
        .unwrap_or_default()
}

fn quest_status(status: yapfast_discord::quests::Status) -> crate::storefront::QuestStatus {
    use crate::storefront::QuestStatus as Status;
    use yapfast_discord::quests as discord;
    match status {
        discord::Status::Available => Status::Available,
        discord::Status::Accepted => Status::Accepted,
        discord::Status::Completed => Status::Completed,
        discord::Status::Claimed => Status::Claimed,
    }
}

fn quest(quest: yapfast_discord::quests::Quest) -> crate::storefront::Quest {
    use crate::storefront::{QuestRewardKind as Reward, QuestTask as Task};
    use yapfast_discord::quests as discord;
    crate::storefront::Quest {
        id: quest.id,
        name: quest.name,
        game: quest.game,
        publisher: quest.publisher,
        hero: quest.hero,
        bar: quest.bar,
        tile: quest.tile,
        logo: quest.logo,
        colors: quest.colors,
        expires: quest.expires,
        reward: quest.reward.map(|reward| crate::storefront::QuestReward {
            kind: match reward.kind {
                discord::RewardKind::Other => Reward::Other,
                discord::RewardKind::Code => Reward::Code,
                discord::RewardKind::InGame => Reward::InGame,
                discord::RewardKind::Decoration => Reward::Decoration,
                discord::RewardKind::Orbs => Reward::Orbs,
                discord::RewardKind::Nitro => Reward::Nitro,
            },
            name: reward.name,
            orbs: reward.orbs,
            picture: reward.picture,
        }),
        task: match quest.task {
            discord::Task::Play => Task::Play,
            discord::Task::Stream => Task::Stream,
            discord::Task::Watch => Task::Watch,
            discord::Task::Activity => Task::Activity,
            discord::Task::Achievement => Task::Achievement,
        },
        target: quest.target,
        progress: quest.progress,
        status: quest_status(quest.status),
        link: quest.link,
        button: quest.button,
        video: quest.video.map(|video| crate::storefront::QuestVideo {
            url: video.url,
            thumbnail: video.thumbnail,
        }),
    }
}

fn category(category: yapfast_discord::shop::Category) -> crate::storefront::Category {
    use crate::storefront::ProductKind as Kind;
    use yapfast_discord::shop as discord;
    crate::storefront::Category {
        sku: category.sku,
        name: category.name,
        summary: category.summary,
        banner: category.banner,
        logo: category.logo,
        orbs_only: category.orbs_only,
        products: category
            .products
            .into_iter()
            .map(|product| crate::storefront::Product {
                sku: product.sku,
                name: product.name,
                summary: product.summary,
                kind: match product.kind {
                    discord::Kind::Other => Kind::Other,
                    discord::Kind::Decoration => Kind::Decoration,
                    discord::Kind::Effect => Kind::Effect,
                    discord::Kind::Nameplate => Kind::Nameplate,
                    discord::Kind::Frame => Kind::Frame,
                    discord::Kind::Bundle => Kind::Bundle,
                },
                picture: product.picture,
                price: product.price.as_ref().map(discord::Price::label),
                orbs: product.orbs,
            })
            .collect(),
    }
}

fn gift_preview(preview: yapfast_discord::gift::Preview) -> GiftPreview {
    GiftPreview {
        name: preview.name,
        plan: preview.plan,
        gifter: preview.gifter,
        redeemed: preview.redeemed,
        spent: preview.spent,
        in_discord: preview.in_discord,
    }
}

fn oauth_preview(
    query: &str,
    preview: &yapfast_discord::oauth::Preview,
    request: &yapfast_discord::oauth::Request,
) -> OAuthPreview {
    OAuthPreview {
        query: query.to_owned(),
        name: preview.name.clone(),
        about: preview.about.clone(),
        icon: preview.icon.clone(),
        bot: preview.bot.clone(),
        wants: request
            .scopes
            .iter()
            .filter_map(|scope| yapfast_discord::oauth::scope_wants(scope))
            .collect(),
        permissions: request.permissions,
        controls_client: request.controls_client(),
        authorized: preview.authorized,
        redirect: preview.redirect_uri.clone(),
        guild_install: request.guild_install(),
        guild_locked: request.guild_locked,
        wanted_guild: request.guild.clone(),
        guilds: preview
            .guilds
            .iter()
            .map(|guild| OAuthGuild {
                id: guild.id.clone(),
                name: guild.name.clone(),
                icon: guild.icon.clone(),
                can_add: guild.can_add,
            })
            .collect(),
    }
}

/// Fetches the Activity panel's feed, retrying as Discord's client does, and
/// says when to ask again if the feed doesn't leave that to Discord.
async fn activity_feed(discord: Discord, events: UnboundedSender<Event>) {
    let mut retries = [1, 2, 4, 8].into_iter();
    let feed = loop {
        match discord.activity_feed().await {
            Ok(feed) => break feed,
            Err(error) => {
                let Some(minutes) = retries.next() else {
                    tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "activity feed unavailable");
                    let _ = events.send(Event::ActivityFeed(Arc::default()));
                    return;
                };
                tracing::debug!(failure = ?yapfast_discord::api::request_failure(&error), retry_in_min = minutes, "retrying activity feed");
                tokio::time::sleep(Duration::from_secs(minutes * 60)).await;
            }
        }
    };
    drop(discord);
    let _ = events.send(Event::ActivityFeed(feed.entries));
    if feed.stale_after_ms.is_none() {
        let wait = feed.wait_ms.unwrap_or(FEED_WAIT_MS).max(FEED_LEAST_WAIT_MS);
        tokio::time::sleep(Duration::from_millis(wait)).await;
        let _ = events.send(Event::ActivityFeedDue);
    }
}

/// How long until asking again when Discord doesn't say, in milliseconds.
const FEED_WAIT_MS: u64 = 5 * 60 * 1000;
/// The least wait however Discord answers, in milliseconds.
const FEED_LEAST_WAIT_MS: u64 = 60 * 1000;

fn to_chat_verification(
    form: yapfast_discord::onboarding::VerificationForm,
) -> chat::VerificationForm {
    use yapfast_discord::onboarding::{VerificationKind as DKind, VerificationResponse as DResp};
    chat::VerificationForm {
        version: form.version,
        description: form.description,
        fields: form
            .fields
            .into_iter()
            .map(|field| chat::VerificationField {
                kind: match field.kind {
                    DKind::Terms => chat::VerificationKind::Terms,
                    DKind::TextInput => chat::VerificationKind::TextInput,
                    DKind::Paragraph => chat::VerificationKind::Paragraph,
                    DKind::MultipleChoice => chat::VerificationKind::MultipleChoice,
                    DKind::Other(other) => chat::VerificationKind::Other(other),
                },
                label: field.label,
                required: field.required,
                values: field.values,
                choices: field.choices,
                answer: field.response.map(|response| match response {
                    DResp::Terms(agreed) => chat::VerificationAnswer::Terms(agreed),
                    DResp::Text(text) => chat::VerificationAnswer::Text(text),
                    DResp::Choice(choice) => chat::VerificationAnswer::Choice(choice),
                }),
            })
            .collect(),
    }
}

fn to_discord_verification_field(
    field: chat::VerificationField,
) -> yapfast_discord::onboarding::VerificationField {
    use yapfast_discord::onboarding::{VerificationKind as DKind, VerificationResponse as DResp};
    yapfast_discord::onboarding::VerificationField {
        kind: match field.kind {
            chat::VerificationKind::Terms => DKind::Terms,
            chat::VerificationKind::TextInput => DKind::TextInput,
            chat::VerificationKind::Paragraph => DKind::Paragraph,
            chat::VerificationKind::MultipleChoice => DKind::MultipleChoice,
            chat::VerificationKind::Other(other) => DKind::Other(other),
        },
        label: field.label,
        required: field.required,
        values: field.values,
        choices: field.choices,
        response: field.answer.map(|answer| match answer {
            chat::VerificationAnswer::Terms(agreed) => DResp::Terms(agreed),
            chat::VerificationAnswer::Text(text) => DResp::Text(text),
            chat::VerificationAnswer::Choice(choice) => DResp::Choice(choice),
        }),
    }
}
