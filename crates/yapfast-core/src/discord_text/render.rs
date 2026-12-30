//! Discord's messages, profiles, embeds and members as Yapfast's chat shows
//! them.

use super::{channels::SharedPreviews, *};
use yapfast_discord::message::MentionTarget;
use yapfast_discord::ready::Access;

/// A new Discord message as a notification: who wrote it, by their name in the server,
/// and what it says, or what it carries when it has no text.
pub(super) fn notification(
    discord: &Discord,
    guild: Option<&str>,
    message: &Message,
) -> Notification {
    let snapshot = discord.snapshots().borrow().clone();
    let server = guild.and_then(|guild| snapshot.servers.iter().find(|server| server.id == guild));
    let (author, avatar) = discord.message_author(guild, message);
    // A message of components says what its first text does.
    let text = match message.content.as_str() {
        "" => message
            .components
            .iter()
            .flat_map(yapfast_discord::components::Card::texts)
            .next()
            .unwrap_or_default(),
        content => content,
    };
    let mut body = crate::chat::notification_text(&crate::spoiler::hide(
        &discord.render(server.map(|server| &*server.server), text),
    ));
    if body.is_empty() {
        body = if message
            .attachments
            .iter()
            .any(|attachment| attachment.shown == Shown::Sticker)
        {
            "Sent a sticker".into()
        } else if message
            .attachments
            .iter()
            .any(|attachment| attachment.image)
        {
            "Sent a picture".into()
        } else if !message.attachments.is_empty() {
            "Sent a file".into()
        } else if let Some(poll) = &message.poll {
            // As Discord's client says it.
            format!("[poll] {}", poll.question)
        } else if let Some(title) = message.embeds.iter().find_map(|embed| embed.title.clone()) {
            title
        } else {
            "Sent a message".into()
        };
    }
    // Who the message it replies to is by, by their name where it was sent.
    let (reply_author_id, reply_author) = match &message.reply {
        Some(yapfast_discord::message::Reply::Message {
            author_id,
            author,
            webhook: Some(_),
            ..
        }) => (author_id.clone(), author.clone()),
        Some(yapfast_discord::message::Reply::Message {
            author_id, author, ..
        }) => (
            author_id.clone(),
            discord
                .name(guild.unwrap_or(yapfast_discord::ready::PRIVATE), author_id)
                .unwrap_or_else(|| author.clone()),
        ),
        _ => (String::new(), String::new()),
    };
    Notification {
        room: crate::discord::room_id(
            guild.unwrap_or(yapfast_discord::ready::PRIVATE),
            &message.channel_id,
        ),
        author,
        author_id: message.author_id.clone(),
        message: format!("d:{}", message.id),
        body,
        avatar: Some(avatar),
        mention: message.mentions_me(
            snapshot.user_id.as_deref().unwrap_or_default(),
            server.map(|server| &*server.marks),
        ),
        silent: message.flags & SUPPRESS_NOTIFICATIONS != 0,
        reply_author_id,
        reply_author,
    }
}

/// The message flag of one sent @silent.
const SUPPRESS_NOTIFICATIONS: u64 = 1 << 12;

/// A message as a pinned message or a search result shows it: who wrote
/// it, by their name, avatar and role colour in `server`, or for a DM with
/// none, their own; when; and what it says, and the files it carries.
/// [`with_previews`] brings its pictures.
pub(super) fn found(
    discord: &Discord,
    server: Option<&yapfast_discord::ready::Server>,
    message: &Message,
) -> ChatMessage {
    let guild = server.map(|server| server.id.as_str());
    let (author, avatar) = discord.message_author(guild, message);
    let ordinary = message.system.is_none();
    let timestamp = message.timestamp();
    let (body, mentions) = rendered(discord, server, &message.content);
    let notice = chat_notice(discord, guild, server, message);
    let body = match notice
        .as_ref()
        .map(|notice| notice.text.as_str())
        .or(message.system.as_deref())
    {
        Some(system) => system_body(&author, system),
        None => body,
    };
    ChatMessage {
        id: format!("d:{}", message.id),
        item: format!("d:{}", message.id),
        application_id: message.application_id.clone(),
        flags: message.flags,
        sender: discord::sender_id(&message.author_id),
        spoilers: true,
        avatar: Some(avatar),
        decoration: discord.decoration(guild, &message.author_id),
        style: discord
            .style(guild, &message.author_id)
            .map(|style| Arc::new(style.into())),
        color: server.and_then(|server| discord.color(server, &message.author_id)),
        color_end: server.and_then(|server| discord.gradient(server, &message.author_id)),
        bot: message.bot,
        webhook: message.webhook.is_some(),
        body,
        author,
        formatted: ordinary,
        time: crate::clock::time(timestamp),
        timestamp,
        edited: message.edited,
        attachments: message
            .attachments
            .iter()
            .filter(|attachment| attachment.shown == Shown::Message)
            .map(|attachment| Attachment {
                name: attachment.name.clone(),
                size: attachment.size,
                image: attachment.image,
                dimensions: attachment.dimensions,
                preview: None,
                preview_failed: false,
                placement: Placement::Message,
                from_embed: attachment.from_embed,
                spoiler: attachment.spoiler,
                video: attachment.video_url.is_some(),
                audio: attachment.audio,
                gif: super::gifs::favorite_gif(attachment),
                url: Some(
                    attachment
                        .link_url
                        .clone()
                        .unwrap_or_else(|| attachment.url.clone()),
                ),
                description: attachment.description.clone(),
            })
            .collect(),
        mentions,
        emoji: custom_emoji(message),
        left_out: message.left_out.clone().unwrap_or_default(),
        // Shown, not voted in: its author can't end it from here either.
        poll: message.poll.as_ref().map(|poll| chat_poll(poll, false)),
        voice: chat_voice(message),
        notice,
        used: used_command(discord, guild, server, message).map(Box::new),
        ..Default::default()
    }
}

/// The line above an app's answer: who used which command, in `guild`'s
/// names and `server`'s colours, unless it quotes a message instead, as
/// one to a message's command or a button does.
pub(super) fn used_command(
    discord: &Discord,
    guild: Option<&str>,
    server: Option<&yapfast_discord::ready::Server>,
    message: &Message,
) -> Option<crate::chat::UsedCommand> {
    if message.reply.is_some() {
        return None;
    }
    let interaction = message.interaction.as_ref()?;
    let name = interaction.name.as_deref()?;
    let user = interaction.user_id.as_str();
    let named = |user: &str, fallback: &str| {
        discord
            .name(guild.unwrap_or(yapfast_discord::ready::PRIVATE), user)
            .unwrap_or_else(|| fallback.to_owned())
    };
    // The deprecated object, without a type, answers a slash command.
    let slash = interaction
        .command_type
        .is_none_or(|kind| kind == yapfast_discord::message::CHAT_INPUT);
    Some(crate::chat::UsedCommand {
        user: named(user, &interaction.user),
        sender: discord::sender_id(user),
        avatar: (!user.is_empty()).then(|| discord.avatar(guild, user)),
        color: server.and_then(|server| discord.color(server, user)),
        name: if slash {
            format!("/{name}")
        } else {
            name.to_owned()
        },
        // The picker finds a command by its own name, without its
        // subcommands'.
        slash: slash.then(|| name.split(' ').next().unwrap_or(name).to_owned()),
        target: interaction
            .target_user
            .as_ref()
            .map(|(target, fallback)| named(target, fallback)),
    })
}

/// A Discord voice message's recording, as its card shows it.
pub(super) fn chat_voice(message: &Message) -> Option<crate::chat::VoiceMessage> {
    message
        .voice
        .as_ref()
        .map(|voice| crate::chat::VoiceMessage {
            duration_ms: voice.duration_ms,
            waveform: voice.waveform.clone(),
        })
}

/// A Discord message's notice, as the timeline marks it. `guild` is the
/// message's server, none in a DM; `server` is that server as far as it's
/// known, which tells a forum post's renaming from a thread's.
pub(super) fn chat_notice(
    discord: &Discord,
    guild: Option<&str>,
    server: Option<&yapfast_discord::ready::Server>,
    message: &Message,
) -> Option<crate::chat::Notice> {
    use crate::chat::NoticeKind;
    use yapfast_discord::message::Notice;
    let group = guild.is_none();
    let resolve = |target: &Option<(String, String)>| {
        target.as_ref().map(|(id, fallback)| {
            let name = discord
                .name(guild.unwrap_or(yapfast_discord::ready::PRIVATE), id)
                .unwrap_or_else(|| fallback.clone());
            (id.clone(), name)
        })
    };
    let (kind, text) = match message.notice.as_ref()? {
        Notice::Pinned(id) => (
            NoticeKind::Pinned(id.as_ref().map(|id| format!("d:{id}"))),
            message.system.clone()?,
        ),
        Notice::Joined => (NoticeKind::Joined, message.system.clone()?),
        Notice::ThreadStarted => (NoticeKind::ThreadStarted, message.system.clone()?),
        Notice::Call => (NoticeKind::Call, message.system.clone()?),
        Notice::PollResult => (NoticeKind::PollResult, message.system.clone()?),
        Notice::RecipientAdd(target) => {
            let target = resolve(target);
            let place = if group { "group" } else { "thread" };
            let text = match target.as_ref() {
                Some((_, name)) => format!("added {name} to the {place}."),
                None => format!("added someone to the {place}."),
            };
            (NoticeKind::RecipientAdd { target, group }, text)
        }
        Notice::RecipientRemove(target) => {
            let target = resolve(target);
            let place = if group { "group" } else { "thread" };
            let text = match target.as_ref() {
                Some((_, name)) => format!("removed {name} from the {place}."),
                None => format!("left the {place}."),
            };
            (NoticeKind::RecipientRemove { target, group }, text)
        }
        // As Discord's client words it: only a group's has a full stop.
        Notice::ChannelNameChange(name) => {
            let post = !group
                && server
                    .and_then(|server| server.parent(server.channel(&message.channel_id)?))
                    .is_some_and(|parent| parent.forum.is_some());
            let text = match (group, post) {
                (true, _) if name.is_empty() => "removed the custom group name.".to_owned(),
                (true, _) => format!("changed the group name: {name}."),
                (false, true) => format!("changed the post title: {name}"),
                (false, false) => format!("changed the channel name: {name}"),
            };
            (
                NoticeKind::ChannelNameChange {
                    name: name.clone(),
                    group,
                    post,
                },
                text,
            )
        }
        Notice::ChannelIconChange => (
            NoticeKind::ChannelIconChange,
            "changed the group icon.".to_owned(),
        ),
    };
    Some(crate::chat::Notice { kind, text })
}

/// What a notice, such as a pin or a call, says: its author's name, then
/// what they did. A closed poll's says "Ann's poll".
pub(super) fn system_body(author: &str, system: &str) -> String {
    if system.starts_with('\'') {
        format!("{author}{system}")
    } else {
        format!("{author} {system}")
    }
}

/// A Discord poll as a message shows it; `own` is this account's, which
/// may end it.
pub(super) fn chat_poll(poll: &yapfast_discord::message::Poll, own: bool) -> Poll {
    Poll {
        question: poll.question.clone(),
        answers: poll
            .answers
            .iter()
            .map(|answer| PollAnswer {
                id: answer.id,
                text: answer.text.clone(),
                emoji: answer.emoji.as_ref().map(|(key, _)| key.clone()),
                votes: answer.votes,
                mine: answer.me,
            })
            .collect(),
        expiry: poll.expiry.map(|expiry| expiry / 1000),
        finalized: poll.finalized,
        multiselect: poll.multiselect,
        can_end: own && !poll.finalized,
    }
}

/// Gives `found`, as [`found`] made them from `messages`, the previews of
/// their first [`crate::chat::FOUND_PICTURES`] pictures each, as the timeline shows
/// them: from the previews the recent channels share, or downloaded a few
/// at a time. One that can't be had is marked so.
pub(super) async fn with_previews(
    discord: &Discord,
    previews: &SharedPreviews,
    messages: &[Message],
    found: &mut [ChatMessage],
) {
    use futures_util::StreamExt;
    let mut wanted = Vec::new();
    for (at, (message, found)) in messages.iter().zip(&*found).enumerate() {
        let shown = message
            .attachments
            .iter()
            .filter(|attachment| attachment.shown == Shown::Message);
        wanted.extend(
            shown
                .zip(&found.attachments)
                .enumerate()
                .filter(|(_, (_, attachment))| attachment.image || attachment.video)
                .filter_map(|(index, (attachment, _))| {
                    Some((at, index, attachment.preview_url.clone()?))
                })
                .take(crate::chat::FOUND_PICTURES),
        );
    }
    let cached = |url: &str| {
        previews
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(url)
    };
    let came: Vec<_> = futures_util::stream::iter(wanted)
        .map(|(at, index, url)| async move {
            if let Some(picture) = cached(&url) {
                return (at, index, Some(picture));
            }
            let picture = preview(discord, &url).await;
            if let Some(picture) = &picture {
                previews
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .insert(url, picture.clone());
            }
            (at, index, picture)
        })
        .buffer_unordered(4)
        .collect()
        .await;
    for (at, index, picture) in came {
        let attachment = &mut found[at].attachments[index];
        attachment.preview_failed = picture.is_none();
        attachment.preview = picture;
    }
}

/// A picture downloaded and decoded at the timeline's preview size.
pub(super) async fn preview(discord: &Discord, url: &str) -> Option<Arc<Picture>> {
    // A sticker is decoded at the size a message shows it, as Discord draws
    // it, whatever the timeline's preview size is.
    let size = if yapfast_discord::ready::is_sticker(url) {
        let side = yapfast_discord::stickers::MESSAGE_SIZE;
        (side, side)
    } else {
        (crate::chat::PREVIEW_WIDTH, crate::chat::PREVIEW_HEIGHT)
    };
    if let Some(picture) = cached_still(url, size).await {
        return Some(picture);
    }
    let data = discord
        .download(url, MAX_PREVIEW_DOWNLOAD_BYTES)
        .await
        .ok()?;
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || decode(&url, &data, size))
        .await
        .ok()
        .flatten()
        .map(Arc::new)
}

/// Private previews have a seekable encrypted cache. The decoder only
/// needs one decrypted chunk at a time. On a miss or an animation, the
/// regular download path handles the file, including its frame index.
pub(super) async fn cached_still(url: &str, (width, height): (u32, u32)) -> Option<Arc<Picture>> {
    if yapfast_discord::ready::is_sticker(url) {
        return None;
    }
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || {
        let reader = yapfast_discord::cache::open_picture(&url, MAX_PREVIEW_DOWNLOAD_BYTES)?;
        crate::chat::read_still(std::io::BufReader::new(reader), width, height).map(Arc::new)
    })
    .await
    .ok()?
}

/// A picture downloaded from `url`, decoded to fit `width` by `height`: as
/// Lottie when `url` is a Lottie sticker's, which nothing else is.
pub(super) fn decode(url: &str, data: &[u8], (width, height): (u32, u32)) -> Option<Picture> {
    let picture = if yapfast_discord::ready::lottie_sticker(url) {
        crate::chat::decode_lottie(data, width, height)
    } else {
        crate::chat::decode_picture(data, width, height)
    };
    picture.map(|picture| crate::discord::read_kept(url, picture))
}

/// Messages found in a room, as [`found`] shows them, with the room's server.
pub(super) fn found_in(discord: &Discord, room: &str, messages: &[Message]) -> Vec<ChatMessage> {
    let snapshot = discord.snapshots().borrow().clone();
    let server = discord::parse_room(room)
        .and_then(|(guild, _)| snapshot.servers.iter().find(|server| server.id == guild))
        .map(|server| &*server.server);
    messages
        .iter()
        .map(|message| found(discord, server, message))
        .collect()
}

/// This account's recent mentions, as [`found`] shows them, each with its
/// room: in the server its message says, or with
/// [`yapfast_discord::ready::PRIVATE`] a DM. A message without a server is
/// looked up in each server's channels; threads list under their own id.
/// What calls on this account is worked out as the timeline works it out,
/// so a reply that pings it counts as well as a mention by name: the
/// reply's `<@id>` lives in its metadata rather than its text, which the
/// Mentions tab would otherwise miss.
pub(super) fn mentioned(discord: &Discord, messages: &[Message]) -> Vec<(String, ChatMessage)> {
    let snapshot = discord.snapshots().borrow().clone();
    let me = snapshot.user_id.as_deref().unwrap_or_default();
    messages
        .iter()
        .map(|message| {
            let guild = message
                .guild_id
                .as_deref()
                .or_else(|| {
                    snapshot
                        .servers
                        .iter()
                        .find(|server| server.server.channel(&message.channel_id).is_some())
                        .map(|server| server.id.as_str())
                })
                .unwrap_or(yapfast_discord::ready::PRIVATE);
            let marked = snapshot.servers.iter().find(|server| server.id == guild);
            let server = marked.map(|marked| &*marked.server);
            let mut shown = found(discord, server, message);
            let marks = marked.map(|marked| &*marked.marks);
            shown.mention_kind = message.ping_kind(me, marks).map(Into::into);
            shown.mentions_me = shown.mention_kind.is_some();
            shown.replies_to_me = message.replies_to(me);
            (discord::room_id(guild, &message.channel_id), shown)
        })
        .collect()
}

/// Messages a search found in a server, or with [`yapfast_discord::ready::PRIVATE`]
/// in DMs, as [`found`] shows them, each with its room.
pub(super) fn hits_in(
    discord: &Discord,
    guild: &str,
    messages: &[Message],
    threads: &[(String, String, Option<String>)],
) -> Vec<SearchHit> {
    let snapshot = discord.snapshots().borrow().clone();
    let server = snapshot
        .servers
        .iter()
        .find(|server| server.id == guild)
        .map(|server| &*server.server);
    messages
        .iter()
        .map(|message| SearchHit {
            room: discord::room_id(guild, &message.channel_id),
            message: found(discord, server, message),
            thread: threads
                .iter()
                .find(|(id, ..)| *id == message.channel_id)
                .map(|(_, name, parent)| {
                    let parent = parent
                        .as_deref()
                        .map(|parent| discord::room_id(guild, parent));
                    (name.clone(), parent)
                }),
        })
        .collect()
}

/// The custom emoji in a message's text, embeds, components and reactions.
pub(super) fn custom_emoji(message: &Message) -> Vec<CustomEmoji> {
    let mut found = emoji_in(&message.content);
    let texts = message
        .components
        .iter()
        .flat_map(|card| card.texts().chain(card.rows.iter().flat_map(button_emoji)));
    let embeds = message.embeds.iter().flat_map(|embed| {
        embed.description.iter().map(String::as_str).chain(
            embed
                .fields
                .iter()
                .flat_map(|field| [field.name.as_str(), field.value.as_str()]),
        )
    });
    for text in texts.chain(embeds) {
        for emoji in emoji_in(text) {
            if !found.iter().any(|known| known.id == emoji.id) {
                found.push(emoji);
            }
        }
    }
    let reactions = message.reactions.iter().filter_map(|reaction| {
        let (_, id) = reaction.emoji.split_once(':')?;
        Some((&reaction.key, id, reaction.animated))
    });
    let answers = message
        .poll
        .iter()
        .flat_map(|poll| &poll.answers)
        .filter_map(|answer| {
            let (key, id) = answer.emoji.as_ref()?;
            Some((key, id.as_deref()?, false))
        });
    // A reaction's emoji moves as its reaction says, so a plugin's emoji menu
    // and the chip's picture know it.
    for (key, id, animated) in reactions.chain(answers) {
        if !found.iter().any(|known| known.id == id) {
            found.push(CustomEmoji {
                text: key.clone(),
                id: id.to_owned(),
                animated,
                usable: true,
                picture: yapfast_discord::ready::custom_emoji(
                    id,
                    animated,
                    crate::chat::EMOJI_PICTURE_SIZE,
                ),
            });
        }
    }
    found
}

/// A reply quote's first line as plain text, with the Discord custom emoji
/// that appear in it (each once, with its static or animated picture URL).
pub(super) fn reply_snippet(
    discord: &Discord,
    server: Option<&yapfast_discord::ready::Server>,
    content: &str,
) -> (String, Vec<CustomEmoji>) {
    reply_snippet_with(|text| discord.render(server, text), content)
}

fn reply_snippet_with(
    render: impl FnOnce(&str) -> String,
    content: &str,
) -> (String, Vec<CustomEmoji>) {
    let hidden = crate::spoiler::hide(content);
    crate::chat::reply_snippet(&render(&hidden), emoji_in(&hidden))
}

/// The custom emoji in Discord's markup.
fn emoji_in(content: &str) -> Vec<CustomEmoji> {
    yapfast_discord::message::custom_emoji(content)
        .into_iter()
        .map(|emoji| CustomEmoji {
            text: format!(":{}:", emoji.name),
            // Its address says whether it moves, which is how its frames come:
            // Discord serves an animated emoji as a GIF and a still one as a PNG.
            picture: yapfast_discord::ready::custom_emoji(
                &emoji.id,
                emoji.animated,
                crate::chat::EMOJI_PICTURE_SIZE,
            ),
            id: emoji.id,
            animated: emoji.animated,
            usable: true,
        })
        .collect()
}

/// Sends the open server channel's topic, as [`Event::Topic`], when it
/// opens (`opened`), and after that when the topic changes, or the names
/// of people it mentions do.
pub(super) fn send_topic(
    channel: &mut OpenChannel,
    discord: &Discord,
    events: &UnboundedSender<Event>,
    opened: bool,
) {
    if channel.guild == yapfast_discord::ready::PRIVATE {
        return;
    }
    let snapshot = discord.snapshots().borrow().clone();
    let server = snapshot
        .servers
        .iter()
        .find(|server| server.id == channel.guild)
        .map(|server| &*server.server);
    let raw = server
        .and_then(|server| {
            server
                .text_channels
                .iter()
                .find(|known| known.id == channel.channel)
        })
        .and_then(|known| known.topic.clone());
    let names = raw
        .as_deref()
        .filter(|raw| raw.contains("<@"))
        .map_or(0, |_| discord.names_version());
    let sent = (raw, names);
    if !opened && channel.topic_sent.as_ref() == Some(&sent) {
        return;
    }
    let topic = sent.0.as_deref().map(|raw| topic(discord, server, raw));
    channel.topic_sent = Some(sent);
    let _ = events.send(Event::Topic {
        room: channel.room.clone(),
        topic,
    });
}

/// A channel's topic, from Discord's markup, as Yapfast shows it.
fn topic(
    discord: &Discord,
    server: Option<&yapfast_discord::ready::Server>,
    raw: &str,
) -> Arc<Topic> {
    let (body, mentions) = rendered(discord, server, raw);
    Arc::new(Topic {
        body,
        mentions,
        emoji: emoji_in(raw),
    })
}

/// A forum's topic, its post guidelines, by server and channel id.
pub(super) fn forum_topic(discord: &Discord, guild: &str, forum: &str) -> Option<Arc<Topic>> {
    let snapshot = discord.snapshots().borrow().clone();
    let server = snapshot.servers.iter().find(|server| server.id == guild)?;
    let raw = server.channel(forum)?.topic.clone()?;
    Some(topic(discord, Some(server), &raw))
}

/// A message's body as Yapfast shows it, and who and what it mentions there.
pub(super) fn rendered(
    discord: &Discord,
    server: Option<&yapfast_discord::ready::Server>,
    content: &str,
) -> (String, Vec<Mentioned>) {
    let (body, mentions) = discord.render_mentions(server, content);
    let mentions = mentions
        .into_iter()
        .map(|mention| {
            // Only a role's mention has a colour of its own, as in Discord's
            // client. A member's, like @everyone's and @here's, takes the
            // colour of mentions, not that of the member's highest role.
            let (target, color) = match mention.target {
                MentionTarget::User(id) => (Target::User(id), None),
                MentionTarget::Role(id) => {
                    let color = server
                        .and_then(|server| server.role_colors.get(&id))
                        .map(|(_, color)| *color);
                    (Target::Role(id), color)
                }
                MentionTarget::Channel(id) => {
                    let guild = server.map_or("", |server| server.id.as_str());
                    (Target::Channel(discord::room_id(guild, &id)), None)
                }
                MentionTarget::Everyone => (Target::Everyone, None),
            };
            Mentioned {
                text: mention.text,
                target,
                color,
                at: mention.at,
            }
        })
        .collect();
    (body, mentions)
}

/// The roles a message in a server channel may mention, after @everyone and @here
/// for those allowed them, then the channels it may link with `#`.
pub(super) fn mention_groups(discord: &Discord, room: &str) -> Vec<MentionGroup> {
    let Some((guild, channel)) = discord::parse_room(room) else {
        return vec![];
    };
    let snapshot = discord.snapshots().borrow().clone();
    let Some(server) = snapshot.servers.iter().find(|server| server.id == guild) else {
        return vec![];
    };
    // A voice channel's chat may mention everyone too.
    let everyone = server
        .channel(channel)
        .is_some_and(|known| known.marks.mention_everyone);
    let mut groups = Vec::new();
    if everyone {
        for name in ["everyone", "here"] {
            groups.push(MentionGroup {
                name: name.into(),
                mention: format!("@{name}"),
                color: None,
                channel: false,
                voice: false,
            });
        }
    }
    groups.extend(
        server
            .mentionable(everyone)
            .into_iter()
            .map(|(id, name, color)| MentionGroup {
                name,
                mention: format!("<@&{id}>"),
                color,
                channel: false,
                voice: false,
            }),
    );
    // Its text and voice channels this account can see, in Discord's order.
    let text = server.text_channels().map(|known| (known, false));
    let voice = server.voice_channels().map(|known| (known, true));
    groups.extend(
        text.chain(voice)
            .filter(|(known, _)| known.marks.access != Access::Hidden)
            .map(|(known, voice)| MentionGroup {
                name: known.channel.name.clone(),
                mention: format!("<#{}>", known.channel.id),
                color: None,
                channel: true,
                voice,
            }),
    );
    groups
}

/// A Discord profile as Yapfast's profile card shows it, with the server's role
/// names, colours and names known now.
/// A profile's badges, as the card shows them.
pub(super) fn chat_badges(badges: Vec<yapfast_discord::profile::Badge>) -> Vec<ProfileBadge> {
    badges
        .into_iter()
        .map(|badge| ProfileBadge {
            description: badge.description,
            icon: badge.icon,
            link: badge.link,
            level: badge.level.map(|level| ProfileBadgeLevel {
                kind: level.kind,
                title: level.title,
                progress: level.progress,
                picture: level.picture,
            }),
        })
        .collect()
}

pub(super) fn chat_profile(
    discord: &Discord,
    guild: &str,
    profile: yapfast_discord::profile::Profile,
) -> Profile {
    let snapshot = discord.snapshots().borrow().clone();
    let server = snapshot
        .servers
        .iter()
        .find(|server| server.id == guild)
        .map(|server| &*server.server);
    let bio_emoji = profile.bio.as_deref().map(emoji_in).unwrap_or_default();
    Profile {
        name: profile.name,
        avatar: Some(profile.avatar),
        decoration: discord.decoration(Some(guild), &profile.user_id),
        style: discord
            .style(Some(guild), &profile.user_id)
            .map(|style| Arc::new(style.into())),
        effect: profile.effect,
        // `chat_profile`'s caller adds the frame's layers, which the shop
        // describes.
        frame: Default::default(),
        theme: profile.theme,
        private: profile.private,
        banner: profile.banner,
        accent: profile.accent,
        pronouns: profile.pronouns.unwrap_or_default(),
        bio: profile
            .bio
            .map(|bio| discord.render(server, &bio))
            .unwrap_or_default(),
        roles: server
            .map(|server| server.named_roles_with_ids(&profile.roles))
            .unwrap_or_default()
            .into_iter()
            .map(|(id, name, color)| ProfileRole { id, name, color })
            .collect(),
        created: Some(crate::clock::profile_day(profile.created / 1000)),
        joined: profile
            .joined
            .map(|ms| crate::clock::profile_day(ms / 1000)),
        // The server whose date `joined` is, drawn beside it.
        server_name: server
            .filter(|_| profile.joined.is_some())
            .map(|server| server.name.clone())
            .unwrap_or_default(),
        server_icon: server
            .filter(|_| profile.joined.is_some())
            .and_then(|server| server.icon.clone()),
        servers: profile
            .mutual_servers
            .into_iter()
            .filter_map(|mutual| {
                let server = snapshot
                    .servers
                    .iter()
                    .find(|server| server.id == mutual.id)?;
                Some(ProfileServer {
                    id: discord::server_id(&server.id),
                    name: server.name.clone(),
                    icon: server.icon.clone(),
                    banner: server.banner.clone(),
                    members: server.member_count,
                    channels: server.text_channels.len() + server.voice_channels.len(),
                    nick: mutual.nick,
                })
            })
            .collect(),
        friends: profile
            .mutual_friends
            .into_iter()
            .map(|friend| ProfileFriend {
                id: friend.id,
                name: friend.name,
                avatar: Some(friend.avatar),
            })
            .collect(),
        tag: discord::server_tag(profile.tag),
        badges: chat_badges(profile.badges),
        bio_emoji,
        // The note comes with its own request; see `fill_profile`.
        note: String::new(),
        connections: profile
            .connections
            .into_iter()
            .map(|connection| ProfileConnection {
                kind: connection.kind,
                name: connection.name,
                verified: connection.verified,
                url: connection.url,
                since: connection.since.map(|ms| crate::clock::day(ms / 1000)),
            })
            .collect(),
        widgets: profile
            .widgets
            .into_iter()
            .map(|widget| crate::chat::ProfileWidget {
                title: widget.title,
                application: widget.application,
                lists_games: widget.lists_games,
                games: widget
                    .games
                    .into_iter()
                    .map(|game| crate::chat::ProfileGame {
                        id: game.id,
                        name: game.name,
                        icon: game.icon,
                        comment: game.comment,
                        tags: game.tags,
                    })
                    .collect(),
            })
            .collect(),
        wishlist_place: profile.wishlist.map(|place| crate::chat::WishlistPlace {
            id: place.id,
            private: place.private,
        }),
        // Each tab of the full profile asks for its own when it opens.
        wishlist: Default::default(),
        board_asked: false,
        board_named: false,
        recent: Vec::new(),
        recent_asked: false,
        recent_came: false,
        handle: profile.username,
        id: profile.user_id,
        // What the member list knows; the profile doesn't say.
        presence: None,
        activity: None,
        activities: Default::default(),
    }
}

/// The emoji of a row's buttons and menu options, in Discord's markup.
fn button_emoji(row: &yapfast_discord::components::Row) -> Vec<&str> {
    use yapfast_discord::components::{Beside, Row};
    if let Row::Select { options, .. } = row {
        return options
            .iter()
            .filter_map(|option| option.emoji.as_deref())
            .collect();
    }
    let buttons = match row {
        Row::Buttons(buttons) => buttons.iter().collect(),
        Row::Text {
            beside: Some(Beside::Button(button)),
            ..
        } => vec![button],
        _ => Vec::new(),
    };
    buttons
        .into_iter()
        .filter_map(|button| button.emoji.as_deref())
        .collect()
}

/// A message's components as Yapfast shows them, their mentions written as
/// names.
pub(super) fn chat_card(
    discord: &Discord,
    server: Option<&yapfast_discord::ready::Server>,
    card: &yapfast_discord::components::Card,
) -> Card {
    use yapfast_discord::components::{Beside as DiscordBeside, Row, Style};
    let button = |button: &yapfast_discord::components::Button| CardButton {
        label: match &button.emoji {
            Some(emoji) => format!("{} {}", discord.render(server, emoji), button.label)
                .trim_end()
                .to_owned(),
            None => button.label.clone(),
        },
        style: match button.style {
            Style::Primary => ButtonStyle::Primary,
            Style::Secondary => ButtonStyle::Secondary,
            Style::Success => ButtonStyle::Success,
            Style::Danger => ButtonStyle::Danger,
            Style::Link => ButtonStyle::Link,
            Style::Premium => ButtonStyle::Premium,
        },
        url: button.url.clone(),
        custom_id: button.custom_id.clone(),
        sku_id: button.sku_id.clone(),
        disabled: button.disabled,
    };
    Card {
        framed: card.framed,
        color: card.color,
        from_embed: card.from_embed,
        spoiler: card.spoiler,
        rows: card
            .rows
            .iter()
            .map(|row| match row {
                Row::Text { text, beside } => CardRow::Text {
                    text: discord.render(server, text),
                    beside: beside.as_ref().map(|beside| match beside {
                        DiscordBeside::Thumbnail(slot) => Beside::Thumbnail(*slot),
                        DiscordBeside::Button(each) => Beside::Button(button(each)),
                    }),
                },
                Row::Media(slot) => CardRow::Media(*slot),
                Row::Separator { divider, large } => CardRow::Separator {
                    divider: *divider,
                    large: *large,
                },
                Row::Buttons(buttons) => CardRow::Buttons(buttons.iter().map(button).collect()),
                Row::Select {
                    text,
                    disabled,
                    kind,
                    custom_id,
                    options,
                    defaults,
                    channel_types,
                    min_values,
                    max_values,
                } => CardRow::Select {
                    text: discord.render(server, text),
                    disabled: *disabled,
                    kind: *kind,
                    custom_id: custom_id.clone(),
                    options: options
                        .iter()
                        .map(|option| crate::chat::CardOption {
                            label: option.label.clone(),
                            value: option.value.clone(),
                            description: option.description.clone(),
                            default: option.default,
                            emoji: option
                                .emoji
                                .as_ref()
                                .map(|emoji| discord.render(server, emoji)),
                        })
                        .collect(),
                    defaults: defaults.clone(),
                    channel_types: channel_types.clone(),
                    min_values: *min_values,
                    max_values: *max_values,
                },
                Row::Unknown => CardRow::Unknown,
            })
            .collect(),
    }
}

/// An embed as Yapfast shows it, its mentions written as names.
pub(super) fn chat_embed(
    names: &yapfast_discord::message::Names,
    server: Option<&yapfast_discord::ready::Server>,
    embed: &yapfast_discord::embed::Embed,
) -> Embed {
    let text = |text: &Option<String>| text.clone().unwrap_or_default();
    Embed {
        color: embed.color,
        provider: text(&embed.provider),
        author: text(&embed.author),
        title: text(&embed.title),
        url: text(&embed.url),
        description: embed
            .description
            .as_deref()
            .map(|description| names.render(server, description))
            .unwrap_or_default(),
        fields: embed
            .fields
            .iter()
            .map(|field| EmbedField {
                name: names.render(server, &field.name),
                value: names.render(server, &field.value),
                inline: field.inline,
            })
            .collect(),
        footer: text(&embed.footer),
        video: embed.video,
    }
}

pub(super) fn chat_member(member: ListedMember) -> ChatMember {
    ChatMember {
        bot: member.bot,
        id: member.user_id,
        name: member.name,
        username: member.username,
        role: Role::Member,
        avatar: Some(member.avatar),
        decoration: member.decoration,
        nameplate: member.nameplate.map(Into::into),
        style: member.style.map(|style| Arc::new(style.into())),
        group: Some(member.group),
        group_icon: member.group_icon,
        role_icon: member.role_icon,
        presence: Some(discord::presence(member.presence)),
        color: member.color,
        color_end: member.color_end,
        activity: member.activity,
        activities: member.activities,
        roles: member.roles,
        timed_out_until: member.timed_out_until,
        tag: discord::server_tag(member.tag),
        boosting_since: member.boosting_since,
    }
}

pub(super) fn publish(
    channel: &mut OpenChannel,
    discord: &Discord,
    done: &UnboundedSender<Done>,
    events: &UnboundedSender<Event>,
) {
    // The timeline stays as it is while the messages around one jumped to
    // are on their way.
    if channel.focusing {
        return;
    }
    let messages = channel.publish(discord, done);
    let _ = events.send(Event::Timeline {
        room: channel.room.clone(),
        messages,
    });
}

/// The Discord message id of a sent message's timeline item.
pub(super) fn sent_id(item: &str) -> Option<&str> {
    item.strip_prefix("d:")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Discord serves an animated emoji as a GIF and a still one as a PNG, so
    /// the address is what gives Yapfast an animation to draw at all.
    #[test]
    fn an_animated_emoji_is_asked_for_as_a_gif() {
        let moving = emoji_in("hi <a:party:7>");
        assert!(moving[0].animated);
        assert!(
            moving[0].picture.contains("/emojis/7.gif"),
            "{}",
            moving[0].picture
        );
        let still = emoji_in("hi <:talk:8>");
        assert!(!still[0].animated);
        assert!(
            still[0].picture.contains("/emojis/8.png"),
            "{}",
            still[0].picture
        );
    }

    #[test]
    fn embeds_custom_emoji_are_collected_for_their_text() {
        use yapfast_discord::embed::{Embed, Field};
        let message = Message {
            content: "hi <:talk:8>".into(),
            embeds: vec![Embed {
                description: Some("98 <:kakera:42>".into()),
                fields: vec![Field {
                    name: "<a:coin:43>".into(),
                    value: "<:gem:44> and <:kakera:42>".into(),
                    inline: true,
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let embed = chat_embed(&Default::default(), None, &message.embeds[0]);
        assert_eq!(embed.description, "98 :kakera:");
        assert_eq!(embed.fields[0].name, ":coin:");
        assert_eq!(embed.fields[0].value, ":gem: and :kakera:");
        let emoji = custom_emoji(&message);
        let ids: Vec<&str> = emoji.iter().map(|emoji| emoji.id.as_str()).collect();
        assert_eq!(ids, ["8", "42", "43", "44"]);
        assert!(
            emoji[1].picture.contains("/emojis/42.png"),
            "{}",
            emoji[1].picture
        );
        assert!(emoji[2].animated);
        assert!(
            emoji[2].picture.contains("/emojis/43.gif"),
            "{}",
            emoji[2].picture
        );
    }

    #[test]
    fn reply_snippets_keep_static_and_animated_custom_emoji_for_the_first_line() {
        let names = yapfast_discord::message::Names::default();
        let (body, emoji) = reply_snippet_with(
            |text| names.render(None, text),
            "**hi** <:AMkiss:123> <a:party:7> `<:code:5>` ||<:secret:9>||\n<:line2:8>",
        );
        // One in code shows its name, as the message's text does.
        assert_eq!(body, "hi :AMkiss: :party: :code: (spoiler)");
        assert_eq!(emoji.len(), 2);
        assert_eq!(emoji[0].text, ":AMkiss:");
        assert_eq!(emoji[0].id, "123");
        assert!(!emoji[0].animated);
        assert!(emoji[0].picture.contains("/emojis/123.png"));
        assert_eq!(emoji[1].text, ":party:");
        assert_eq!(emoji[1].id, "7");
        assert!(emoji[1].animated);
        assert!(emoji[1].picture.contains("/emojis/7.gif"));
    }
}
