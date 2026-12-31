//! Emoji and Stickers in a Discord server's settings: listing them,
//! uploading, renaming and deleting them as Discord's client does, and
//! reading a picture chosen for a new one. See "Emoji" and "Stickers" in
//! docs/discord/server-settings.md.

use std::path::Path;

use base64::Engine;
use image::{ImageFormat, imageops::FilterType};
use yapfast_discord::{
    api,
    server_settings::{BannedUser, GuildEmoji, GuildSoundboardSound, GuildSticker},
};

use super::{
    commands::NOT_DISCORD,
    own_profile::{picture, read_shaped},
    *,
};
use crate::chat::{
    EmojiAction, PickedPicture, PickedSound, Picture, Pixels, RoleMember, ServerEmoji,
    ServerPreview, ServerSound, ServerSticker, SoundAction, SoundForm, StickerAction, StickerForm,
    TagServer, TagServerAnswer, file_size,
};

/// An emoji as Discord's client sends one: square, at most 128 pixels, and
/// under 256 KB; its preview at the size the upload dialog shows it.
const EMOJI: (u32, u32) = (128, 128);
const EMOJI_PREVIEW: (u32, u32) = (64, 64);
const EMOJI_LIMIT: usize = 256 * 1024;
/// A sticker: within 320 pixels and under 512 KB, with a preview at the
/// size Discord's upload dialog shows it.
const STICKER: u32 = 320;
const STICKER_PREVIEW: u32 = 160;
const STICKER_LIMIT: usize = 512 * 1024;
/// The largest file Yapfast reads for a sticker before it shrinks it.
const STICKER_FILE: u64 = 10 * 1024 * 1024;
/// Discord accepts soundboard audio up to 512 KiB (MP3 or OGG).
const SOUND_LIMIT: usize = 512 * 1024;

/// Discord's codes for a server out of emoji slots, static or animated, and
/// for a picture too big.
const TOO_MANY_EMOJI: [u64; 2] = [30008, 30018];
const TOO_BIG: u64 = 50045;

/// Acts on Emoji or Stickers, or gives back any other command.
pub(super) fn command(
    command: Command,
    discord: Result<&Discord, &str>,
    events: &UnboundedSender<Event>,
) -> Option<Command> {
    let (server, work) = match command {
        Command::Discord(DiscordCommand::Emoji { server, action }) => (server, Ok(action)),
        Command::Discord(DiscordCommand::Stickers { server, action }) => (server, Err(*action)),
        Command::Discord(DiscordCommand::SoundboardAdmin { server, action }) => {
            let action = *action;
            let form = !matches!(action, SoundAction::Delete(_));
            let (Ok(discord), Some(guild)) = (discord, discord::parse_server(&server)) else {
                let _ = events.send(Event::SoundboardChanged {
                    server,
                    form,
                    result: Err(discord.err().unwrap_or(NOT_DISCORD).to_owned()),
                    sounds: None,
                });
                return None;
            };
            let (discord, guild, events) = (discord.clone(), guild.to_owned(), events.clone());
            tokio::spawn(async move {
                let result = soundboard_admin(&discord, &guild, action).await;
                let sounds = sounds(&discord, &guild).await.ok();
                let _ = events.send(Event::SoundboardChanged {
                    server,
                    form,
                    result,
                    sounds,
                });
            });
            return None;
        }
        Command::Discord(DiscordCommand::ServerSoundFile { path }) => {
            let events = events.clone();
            tokio::task::spawn_blocking(move || {
                let result = read_sound(&path);
                let _ = events.send(Event::ServerSoundFile { path, result });
            });
            return None;
        }
        // A server's preview, for the card that an emoji of it opens.
        Command::Discord(DiscordCommand::ServerPreview { server }) => {
            let (Ok(discord), Some(guild)) = (discord, discord::parse_server(&server)) else {
                let result = Err(discord.err().unwrap_or(NOT_DISCORD).to_owned());
                let _ = events.send(Event::ServerPreview { server, result });
                return None;
            };
            let (discord, guild, events) = (discord.clone(), guild.to_owned(), events.clone());
            tokio::spawn(async move {
                let result = server_preview(&discord, &guild).await;
                let _ = events.send(Event::ServerPreview { server, result });
            });
            return None;
        }
        // The picture of a live stream, for the streamer's row.
        Command::Discord(DiscordCommand::StreamPreview { room, user }) => {
            let place = discord::parse_room(&room).map(|(guild, channel)| {
                let key = yapfast_discord::stream::key(guild, channel, &user);
                (guild.to_owned(), key)
            });
            let (Ok(discord), Some((guild, key))) = (discord, place) else {
                let _ = events.send(Event::StreamPreview {
                    room,
                    user,
                    picture: None,
                });
                return None;
            };
            let (discord, events) = (discord.clone(), events.clone());
            tokio::spawn(async move {
                let picture_task = async {
                    let picture = stream_preview(&discord, &key).await.map(Arc::new);
                    let _ = events.send(Event::StreamPreview {
                        room: room.clone(),
                        user: user.clone(),
                        picture,
                    });
                };
                let game_task = async {
                    if let Some(found) = discord.member_presence(&guild, &user).await {
                        let playing = found
                            .activities
                            .iter()
                            .find(|activity| activity.kind == crate::chat::ActivityKind::Playing);
                        let _ = events.send(Event::StreamGame {
                            room: room.clone(),
                            user: user.clone(),
                            game: playing.map(|activity| activity.name.to_string()),
                        });
                    }
                };
                tokio::join!(picture_task, game_task);
            });
            return None;
        }
        // The server a tag is from, for the tag's card.
        Command::Discord(DiscordCommand::TagServer { server }) => {
            let (Ok(discord), Some(guild)) = (discord, discord::parse_server(&server)) else {
                let result = Err(discord.err().unwrap_or(NOT_DISCORD).to_owned());
                let _ = events.send(Event::TagServer { server, result });
                return None;
            };
            let (discord, guild, events) = (discord.clone(), guild.to_owned(), events.clone());
            tokio::spawn(async move {
                let result = tag_server(&discord, &guild).await;
                let _ = events.send(Event::TagServer { server, result });
            });
            return None;
        }
        other => return Some(other),
    };
    let (Ok(discord), Some(guild)) = (discord, discord::parse_server(&server)) else {
        let why = Err(discord.err().unwrap_or(NOT_DISCORD).to_owned());
        let _ = events.send(match work {
            Ok(action) => Event::EmojisChanged {
                server,
                upload: matches!(action, EmojiAction::Upload { .. }),
                result: why,
                emojis: None,
            },
            Err(action) => Event::StickersChanged {
                server,
                form: !matches!(action, StickerAction::Delete(_)),
                result: why,
                stickers: None,
            },
        });
        return None;
    };
    let (discord, guild, events) = (discord.clone(), guild.to_owned(), events.clone());
    tokio::spawn(async move {
        let event = match work {
            Ok(action) => {
                let upload = matches!(action, EmojiAction::Upload { .. });
                let result = emoji(&discord, &guild, action).await;
                Event::EmojisChanged {
                    server,
                    upload,
                    result,
                    emojis: emojis(&discord, &guild).await.ok(),
                }
            }
            Err(action) => {
                let form = !matches!(action, StickerAction::Delete(_));
                let result = sticker(&discord, &guild, action).await;
                Event::StickersChanged {
                    server,
                    form,
                    result,
                    stickers: stickers(&discord, &guild).await.ok(),
                }
            }
        };
        let _ = events.send(event);
    });
    None
}

/// How many of a server's members are around, and whether Discover lists it,
/// for the card of one of its emoji.
async fn server_preview(discord: &Discord, guild: &str) -> Result<ServerPreview, String> {
    let preview = discord
        .guild_preview(guild)
        .await
        .map_err(|error| error.to_string())?;
    Ok(ServerPreview {
        online: preview.online,
        discoverable: preview.discoverable,
    })
}

/// The picture of a live stream, at twice the size its card shows it for
/// scaled displays; none when Discord has none.
async fn stream_preview(discord: &Discord, key: &str) -> Option<Picture> {
    const LIMIT: usize = 4 * 1024 * 1024;
    match discord.stream_preview_picture(key, LIMIT).await {
        Ok(data) => {
            tokio::task::spawn_blocking(move || crate::chat::decode_picture(&data, 512, 288))
                .await
                .ok()
                .flatten()
        }
        Err(error) => {
            tracing::debug!(error = format!("{error:#}"), "no preview of the stream");
            None
        }
    }
}

/// What a server tag's card shows of the server it's from.
async fn tag_server(discord: &Discord, guild: &str) -> TagServerAnswer {
    let profile = discord
        .tag_server(guild)
        .await
        .map_err(|error| error.to_string())?;
    Ok(profile.map(|profile| TagServer {
        name: profile.name,
        icon: profile.icon,
        description: profile.description,
        members: profile.members,
        online: profile.online,
        created_ms: yapfast_discord::message::snowflake_ms(guild),
        banner: profile.banner,
        color: profile.color,
        traits: profile.traits,
    }))
}

async fn emoji(discord: &Discord, guild: &str, action: EmojiAction) -> Result<(), String> {
    let result = match action {
        EmojiAction::Reload => return Ok(()),
        EmojiAction::Upload { name, picture: new } => {
            let image = picture(&Some(new));
            let image = image.as_str().unwrap_or_default();
            discord
                .stepping_up(|| discord.create_emoji(guild, &name, image))
                .await
                .map(drop)
        }
        EmojiAction::Rename { id, name } => {
            discord
                .stepping_up(|| discord.rename_emoji(guild, &id, &name))
                .await
        }
        EmojiAction::Delete(id) => {
            discord
                .stepping_up(|| discord.delete_emoji(guild, &id))
                .await
        }
    };
    result.map_err(|error| {
        tracing::info!(failure = ?yapfast_discord::api::request_failure(&error), "Discord refused an emoji");
        match api::code(&error) {
            Some(code) if TOO_MANY_EMOJI.contains(&code) => {
                "This server does not have any open emoji slots!".to_owned()
            }
            Some(TOO_BIG) => too_big_emoji(),
            _ => format!("Oh no! Something went wrong. {error}"),
        }
    })
}

async fn sticker(discord: &Discord, guild: &str, action: StickerAction) -> Result<(), String> {
    let result = match action {
        StickerAction::Upload { form, file } => {
            let filename = match file.mime {
                "image/gif" => "sticker.gif",
                _ => "sticker.png",
            };
            let fields = [
                ("name", form.name.as_str()),
                ("tags", form.tags.as_str()),
                ("description", form.description.as_str()),
            ];
            discord
                .stepping_up(|| {
                    discord.create_sticker(guild, fields, (filename, file.mime, &file.data))
                })
                .await
        }
        StickerAction::Edit { id, form } => {
            discord
                .stepping_up(|| {
                    discord.edit_sticker(guild, &id, &form.name, &form.tags, &form.description)
                })
                .await
        }
        StickerAction::Delete(id) => {
            discord
                .stepping_up(|| discord.delete_sticker(guild, &id))
                .await
        }
    };
    // Discord's client shows Discord's words.
    result.map_err(|error| {
        tracing::info!(failure = ?yapfast_discord::api::request_failure(&error), "Discord refused a sticker");
        error.to_string()
    })
}

/// A server's emoji, as Emoji lists them.
pub(super) async fn emojis(discord: &Discord, guild: &str) -> anyhow::Result<Vec<ServerEmoji>> {
    let emojis = discord.guild_emojis(guild).await?;
    Ok(emojis.into_iter().map(server_emoji).collect())
}

pub(super) async fn stickers(discord: &Discord, guild: &str) -> anyhow::Result<Vec<ServerSticker>> {
    let stickers = discord.guild_stickers(guild).await?;
    Ok(stickers.into_iter().map(server_sticker).collect())
}

pub(super) async fn sounds(discord: &Discord, guild: &str) -> anyhow::Result<Vec<ServerSound>> {
    let sounds = discord.guild_soundboard_sounds(guild).await?;
    Ok(sounds.into_iter().map(server_sound).collect())
}

async fn soundboard_admin(
    discord: &Discord,
    guild: &str,
    action: SoundAction,
) -> Result<(), String> {
    let result = match action {
        SoundAction::Upload { form, file } => {
            let volume = f32::from(form.volume_pct.min(100)) / 100.0;
            discord
                .stepping_up(|| {
                    discord.create_soundboard_sound(
                        guild,
                        &form.name,
                        &file.data_uri,
                        volume,
                        form.emoji_name.as_deref(),
                    )
                })
                .await
        }
        SoundAction::Edit { id, form, emoji_id } => {
            let volume = f32::from(form.volume_pct.min(100)) / 100.0;
            discord
                .stepping_up(|| {
                    discord.edit_soundboard_sound(
                        guild,
                        &id,
                        &form.name,
                        volume,
                        emoji_id.as_deref(),
                        form.emoji_name.as_deref(),
                    )
                })
                .await
        }
        SoundAction::Delete(id) => {
            discord
                .stepping_up(|| discord.delete_soundboard_sound(guild, &id))
                .await
        }
    };
    result.map_err(|error| {
        tracing::info!(
            failure = ?yapfast_discord::api::request_failure(&error),
            "Discord refused a soundboard change"
        );
        error.to_string()
    })
}

fn server_sound(sound: GuildSoundboardSound) -> ServerSound {
    let emoji_picture = sound
        .emoji_id
        .as_deref()
        .map(|id| yapfast_discord::ready::custom_emoji(id, false, crate::chat::EMOJI_PICTURE_SIZE));
    ServerSound {
        emoji_picture,
        id: sound.id,
        form: SoundForm {
            name: sound.name,
            volume_pct: (sound.volume.clamp(0.0, 1.0) * 100.0).round() as u8,
            emoji_name: sound.emoji_name,
        },
        emoji_id: sound.emoji_id,
        available: sound.available,
        user_id: sound.user_id,
        user: sound.user.map(uploader),
    }
}

/// Validates and base64-encodes an MP3 or OGG audio file (<= 512 KiB) for upload.
fn read_sound(path: &Path) -> Result<PickedSound, String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let unreadable = || format!("Yapfast could not read {name}.");
    let size = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .ok_or_else(unreadable)?
        .len();
    if size == 0 {
        return Err("Sound file is empty.".to_owned());
    }
    if size > SOUND_LIMIT as u64 {
        return Err(format!(
            "Sound file is too big. Sounds must be under {}.",
            file_size(SOUND_LIMIT as u64)
        ));
    }
    let data = std::fs::read(path).map_err(|_| unreadable())?;
    let mime = sound_mime(&data, path)
        .ok_or_else(|| "Unsupported audio format. Choose an MP3 or OGG file.".to_owned())?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&data);
    Ok(PickedSound {
        data_uri: format!("data:{mime};base64,{encoded}"),
        size: data.len(),
    })
}

fn sound_mime(data: &[u8], path: &Path) -> Option<&'static str> {
    if data.starts_with(b"OggS") {
        return Some("audio/ogg");
    }
    if data.starts_with(b"ID3") || (data.len() >= 2 && data[0] == 0xff && (data[1] & 0xe0) == 0xe0)
    {
        return Some("audio/mpeg");
    }
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("ogg") => Some("audio/ogg"),
        Some("mp3") => Some("audio/mpeg"),
        _ => None,
    }
}

fn server_emoji(emoji: GuildEmoji) -> ServerEmoji {
    let picture =
        yapfast_discord::ready::custom_emoji(&emoji.id, false, crate::chat::EMOJI_PICTURE_SIZE);
    ServerEmoji {
        picture,
        id: emoji.id,
        name: emoji.name,
        animated: emoji.animated,
        available: emoji.available,
        user: emoji.user.map(uploader),
    }
}

pub(super) fn server_sticker(sticker: GuildSticker) -> ServerSticker {
    // Lottie stickers draw only in messages.
    let picture = (u64::from(sticker.format) != yapfast_discord::ready::STICKER_LOTTIE)
        .then(|| yapfast_discord::ready::sticker(&sticker.id, sticker.format.into()));
    ServerSticker {
        picture,
        id: sticker.id,
        form: StickerForm {
            name: sticker.name,
            tags: sticker.tags,
            description: sticker.description,
        },
        format: sticker.format,
        available: sticker.available,
        user_id: sticker.user_id,
        user: sticker.user.map(uploader),
    }
}

/// Who uploaded an emoji or sticker: their name, and their username under
/// it when it differs.
fn uploader(user: BannedUser) -> RoleMember {
    let (name, username) = match user.global_name {
        Some(name) if name != user.username => (name, Some(user.username)),
        _ => (user.username, None),
    };
    RoleMember {
        id: user.id,
        name,
        username,
        avatar: user.avatar,
    }
}

fn too_big_emoji() -> String {
    format!(
        "That emoji was too big! Emoji must be under {} KB.",
        EMOJI_LIMIT / 1024
    )
}

/// The picture at `path` as a new emoji: its middle, square, at most 128
/// pixels; a GIF goes as it is, so it stays animated.
pub(crate) fn read_emoji(path: &Path) -> Result<PickedPicture, String> {
    let picked = read_shaped(path, EMOJI, EMOJI_PREVIEW, "an emoji")?;
    if picked.data.len() > EMOJI_LIMIT {
        return Err(too_big_emoji());
    }
    Ok(picked)
}

/// The file at `path` as a new sticker, as Discord's client prepares one:
/// a GIF or an animated PNG goes as it is; a JPEG, or a PNG over 512 KB,
/// becomes a PNG within 320 pixels, keeping its shape. Over 512 KB after
/// that, it's refused.
pub(crate) fn read_sticker(path: &Path) -> Result<PickedPicture, String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let unreadable = || format!("Yapfast could not read {name}.");
    let size = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .ok_or_else(unreadable)?
        .len();
    let too_big = || {
        format!(
            "That sticker was too big! Stickers must be under {}.",
            file_size(STICKER_LIMIT as u64)
        )
    };
    if size > STICKER_FILE {
        return Err(too_big());
    }
    let data = std::fs::read(path).map_err(|_| unreadable())?;
    let unsupported = || "Unsupported file format".to_owned();
    let format = image::guess_format(&data)
        .ok()
        .filter(|format| {
            matches!(
                format,
                ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif
            )
        })
        .ok_or_else(unsupported)?;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|_| {
        tracing::debug!(?format, bytes = data.len(), "could not decode a sticker");
        "Invalid sticker file".to_owned()
    })?;
    let small = decoded
        .thumbnail(STICKER_PREVIEW, STICKER_PREVIEW)
        .into_rgba8();
    let preview = Arc::new(Picture {
        width: small.width(),
        height: small.height(),
        rgba: Pixels::new(small.width(), small.height(), small.into_raw()),
        animation: None,
    });
    let animated = format == ImageFormat::Gif || animated_png(&data);
    let mime = if format == ImageFormat::Gif {
        "image/gif"
    } else {
        "image/png"
    };
    if animated || (format == ImageFormat::Png && data.len() <= STICKER_LIMIT) {
        if data.len() > STICKER_LIMIT {
            return Err(too_big());
        }
        return Ok(PickedPicture {
            mime,
            data: data.into(),
            preview,
        });
    }
    drop(data);
    let fitted = decoded.resize(STICKER, STICKER, FilterType::Lanczos3);
    drop(decoded);
    let mut file = std::io::Cursor::new(Vec::new());
    fitted
        .write_to(&mut file, ImageFormat::Png)
        .map_err(|_| "Invalid sticker file".to_owned())?;
    let data = file.into_inner();
    if data.len() > STICKER_LIMIT {
        return Err(too_big());
    }
    Ok(PickedPicture {
        mime: "image/png",
        data: data.into(),
        preview,
    })
}

/// Whether a PNG is animated: an `acTL` chunk before its first `IDAT`, as
/// Discord's client checks.
fn animated_png(data: &[u8]) -> bool {
    let mut at = 8;
    while let Some(header) = data.get(at..at + 8) {
        let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        match &header[4..8] {
            b"acTL" => return true,
            b"IDAT" => return false,
            _ => at += 12 + length,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_animated_png_has_actl_before_idat() {
        let chunk = |kind: &[u8], body: &[u8]| {
            let mut chunk = (body.len() as u32).to_be_bytes().to_vec();
            chunk.extend_from_slice(kind);
            chunk.extend_from_slice(body);
            chunk.extend_from_slice(&[0; 4]);
            chunk
        };
        let png = |chunks: &[Vec<u8>]| {
            let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
            for chunk in chunks {
                png.extend_from_slice(chunk);
            }
            png
        };
        let header = chunk(b"IHDR", &[0; 13]);
        let actl = chunk(b"acTL", &[0; 8]);
        let idat = chunk(b"IDAT", &[1, 2, 3]);
        assert!(animated_png(&png(&[
            header.clone(),
            actl.clone(),
            idat.clone()
        ])));
        assert!(!animated_png(&png(&[header.clone(), idat, actl])));
        assert!(!animated_png(&png(&[header])));
    }
}
