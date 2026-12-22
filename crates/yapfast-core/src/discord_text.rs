//! A Discord text channel in Yapfast's conversation view. Yapfast keeps the open
//! channel's loaded messages in memory, and those of channels open lately,
//! so going back to one shows it at once; history loads from Discord and
//! live changes arrive through the gateway. See docs/discord/README.md.
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::{
    sync::{
        broadcast::{self, error::RecvError},
        mpsc::{UnboundedReceiver, UnboundedSender},
        watch,
    },
    task::JoinSet,
};
use yapfast_discord::{
    member_list::ListedMember,
    message::{Message, Page, Reply as DiscordReply, Shown},
    service::{Discord, Live, Snapshot, Status},
};

use crate::{
    chat::{
        Attachment, Beside, ButtonStyle, Card, CardButton, CardRow, ChatMember, ChatMessage,
        Command, Contact, CustomEmoji, Delivery, Direction, DiscordCommand, Embed, EmbedField,
        Event, History, ListenAlongEnd, ListenAlongStatus, MAX_PREVIEW_DOWNLOAD_BYTES,
        MentionGroup, Notification, OutgoingFile, Picture, Placement, Poll, PollAnswer, Profile,
        ProfileBadge, ProfileBadgeLevel, ProfileConnection, ProfileFriend, ProfileRole,
        ProfileServer, Reaction, Reply, Role, SearchHit, SpotifyPlayer, ThreadLink, Topic, Video,
        VideoCommand, VoicePlayback,
    },
    discord::{self, KEPT_CHANNELS, KEPT_MESSAGES},
    mention::{Mentioned, Target},
    network::Network,
};

mod account;
mod app_commands;
mod audit_log;
mod channels;
mod commands;
mod connected_apps;
/// A server's Emoji and Stickers, and the pictures a person brings for them.
/// `pub(crate)` for `discord.add_emoji` and `discord.add_sticker`: a plugin's
/// picture takes the reader a person's does.
pub(crate) mod expressions;
mod gifs;
mod interactions;
mod open_channel;
mod overwrites;
mod own_profile;
mod ownership;
mod people;
#[cfg(feature = "plugins")]
mod plugin_asks;
#[cfg(feature = "plugins")]
mod plugin_more;
mod render;
mod roles;
mod server_settings;
mod stickers;

pub use channels::Channels;
pub use commands::{command, finished, live};
pub use open_channel::{Load, OpenChannel};

/// Discord's message length limit without Nitro, in characters.
pub const MAX_CHARS: usize = 2000;

/// The longest message the linked account may send, in characters, by its
/// Nitro; see [`yapfast_discord::api::message_limit`].
fn max_chars(discord: &Discord) -> usize {
    let premium = discord
        .snapshots()
        .borrow()
        .account
        .as_ref()
        .map_or(0, |account| account.premium_type);
    yapfast_discord::api::message_limit(premium)
}

/// Why a message can't go: it's empty or over `limit` characters.
fn too_long(limit: usize) -> &'static str {
    if limit > MAX_CHARS {
        "Discord messages must contain text and be at most 4,000 characters."
    } else {
        "Discord messages must contain text and be at most 2,000 characters."
    }
}
/// How long someone shows as typing after Discord says they started.
const TYPING: Duration = Duration::from_secs(10);
/// How often Discord hears that this account is still typing.
const TYPING_AGAIN: Duration = Duration::from_secs(8);
/// How long an open channel waits for its member list before saying none came.
const MEMBERS_WAIT: Duration = Duration::from_secs(8);
/// How often changed channels' newest messages go to disk; see
/// [`yapfast_discord::cache`].
const SAVE_EVERY: Duration = Duration::from_secs(20);
/// The download limit for saving an attachment to disk.
const MAX_SAVE_BYTES: u64 = 100 * 1024 * 1024;
/// The largest video that plays, past Discord's 500 MB limit for Nitro.
const MAX_VIDEO_BYTES: u64 = 1024 * 1024 * 1024;
/// The largest voice message that plays: Discord's are Opus at a few
/// kilobytes a second, so this holds an hour of one.
const MAX_VOICE_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// Work for the open channel that finished in the background.
pub enum Done {
    History {
        room: String,
        load: Load,
        /// [`OpenChannel::generation`] when it was asked for.
        generation: u64,
        result: Result<Page, String>,
    },
    /// The original a reply answers: none once it's gone.
    Original {
        room: String,
        id: String,
        result: Result<Option<DiscordReply>, String>,
    },
    UploadProgress {
        room: String,
        nonce: String,
        percent: u8,
    },
    Sent {
        room: String,
        nonce: String,
        result: Result<Message, String>,
    },
    Edited {
        room: String,
        item: String,
        result: Result<Message, String>,
    },
    Deleted {
        room: String,
        id: String,
        result: Result<(), String>,
    },
    Pinned {
        room: String,
        id: String,
        pinned: bool,
        result: Result<(), String>,
    },
    EmbedsSuppressed {
        room: String,
        result: Result<Message, String>,
    },
    Picture {
        room: String,
        url: String,
        picture: Option<Arc<Picture>>,
    },
    Image {
        request: u64,
        room: String,
        item: String,
        index: usize,
        picture: Result<Arc<Picture>, &'static str>,
    },
    Saved {
        room: String,
        name: String,
        result: Result<(), &'static str>,
    },
    Copied {
        room: String,
        picture: Result<Vec<u8>, &'static str>,
    },
    /// An action failed; the reason is for the person.
    Failed { room: String, message: String },
    /// A channel opened a while ago; its member list should have come by now.
    MembersLate { room: String },
}

/// What woke the Discord side of the chat actor.
pub(crate) enum Wake {
    Snapshot(Option<Arc<Snapshot>>),
    Live(Option<Result<Live, RecvError>>),
    Finished(Done),
    TypingExpired,
    /// Time to put changed channels on disk.
    Save,
    Video(crate::playback::Wake),
    VoiceMessage(Option<crate::voice_message::Report>),
    /// The song the session shares changed, for a plugin's `spotify_state`.
    Music(Option<Option<Arc<serde_json::Value>>>),
    /// Where listening along stands changed; none once the session's gone.
    ListenAlong(Option<yapfast_discord::listen_along::Status>),
    /// Discord's Premium check refused another start; none once gone.
    NotPremium(Option<u64>),
    /// This account's own Spotify changed; none once gone.
    SpotifyOwn(Option<yapfast_discord::spotify::Own>),
    /// Discord's auto-pause paused Spotify again; none once gone.
    AutoPaused(Option<u64>),
}

/// The linked Discord account in the chat actor: its connection and the open
/// channel. The chat actor owns it beside Matrix and voice.
pub(crate) struct Chat {
    discord: Discord,
    // Each becomes None once the connection is gone.
    states: Option<watch::Receiver<Arc<Snapshot>>>,
    /// The song the session shares, which a plugin's `spotify_state` follows;
    /// none in a build without plugins, which has nobody to tell.
    music: Option<watch::Receiver<Option<Arc<serde_json::Value>>>>,
    /// Where listening along to someone's Spotify stands.
    listen_along: Option<watch::Receiver<yapfast_discord::listen_along::Status>>,
    /// Discord's Premium check's refusals, this account's own Spotify, and
    /// the auto-pauses, each as it changes.
    not_premium: Option<watch::Receiver<u64>>,
    spotify_own: Option<watch::Receiver<yapfast_discord::spotify::Own>>,
    auto_paused: Option<watch::Receiver<u64>>,
    live: Option<broadcast::Receiver<Live>>,
    online: bool,
    channels: Channels,
    done: UnboundedSender<Done>,
    finished: UnboundedReceiver<Done>,
    pictures: discord::Pictures,
    saving: tokio::time::Interval,
    /// The video playing in the open channel or the thread beside it.
    video: Option<crate::playback::Playback>,
    /// How loud the last video played, and whether muted: the next plays
    /// the same.
    video_sound: (f32, bool),
    /// The voice message playing, or paused, in the open channel or the
    /// thread beside it.
    voice_message: Option<crate::voice_message::Player>,
}

impl Drop for Chat {
    /// What changed since the last save goes to disk before Yapfast closes.
    fn drop(&mut self) {
        for channel in self
            .channels
            .open
            .iter_mut()
            .chain(&mut self.channels.recent)
        {
            if let Some((id, messages)) = channel.take_changes() {
                yapfast_discord::cache::save_messages(&id, messages);
            }
        }
    }
}

impl Chat {
    /// Connects when this device has a linked account; without one, there's
    /// nothing to start.
    pub(crate) fn start(
        connection: Option<crate::discord_link::Connection>,
    ) -> anyhow::Result<Option<Self>> {
        let discord = if let Some(connection) = connection {
            connection.take()?.start()
        } else {
            match yapfast_discord::token::load() {
                Ok(token) => Discord::start(token)?,
                Err(error) if error.is::<yapfast_discord::token::NotLinked>() => return Ok(None),
                Err(error) => return Err(error),
            }
        };
        let (done, finished) = tokio::sync::mpsc::unbounded_channel();
        Ok(Some(Self {
            states: Some(discord.snapshots()),
            music: cfg!(feature = "plugins").then(|| discord.shared_music()),
            listen_along: Some(discord.listen_along_status()),
            not_premium: Some(discord.listen_along_not_premium()),
            spotify_own: Some(discord.spotify_own()),
            auto_paused: Some(discord.spotify_auto_paused()),
            live: Some(discord.live()),
            discord,
            online: false,
            channels: Channels::default(),
            done,
            finished,
            pictures: discord::Pictures::new(),
            saving: {
                let mut saving =
                    tokio::time::interval_at(tokio::time::Instant::now() + SAVE_EVERY, SAVE_EVERY);
                saving.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                saving
            },
            video: None,
            video_sound: (1.0, false),
            voice_message: None,
        }))
    }

    pub(crate) fn service(&self) -> Discord {
        self.discord.clone()
    }

    pub(crate) fn command(&mut self, command: Command, events: &UnboundedSender<Event>) {
        // A plugin's command is carried out as any other, with the account's
        // requests made for the plugin: whatever it starts holds that copy.
        #[cfg(feature = "plugins")]
        if let Command::Discord(DiscordCommand::ForPlugin { plugin, command }) = command {
            let told = events.clone();
            let name = plugin.clone();
            let asker = yapfast_discord::limits::Asker {
                name: plugin.into(),
                tell: std::sync::Arc::new(move |note: yapfast_discord::limits::RateNote| {
                    let _ = told.send(Event::PluginRate {
                        plugin: name.clone(),
                        note: crate::plugins::rates::Note {
                            route: note.route,
                            held_ms: u64::try_from(note.held.as_millis()).unwrap_or(u64::MAX),
                            remaining: note.remaining,
                            limit: note.limit,
                            refused_ms: note
                                .refused
                                .map(|wait| u64::try_from(wait.as_millis()).unwrap_or(u64::MAX)),
                            global: note.global,
                        },
                    });
                }),
            };
            let asking = self.discord.asking_for(asker);
            let own = std::mem::replace(&mut self.discord, asking);
            self.command(*command, events);
            self.discord = own;
            return;
        }
        match command {
            Command::Discord(DiscordCommand::Pictures(urls)) => {
                self.pictures.fetch(&self.discord, urls, events);
                return;
            }
            Command::Discord(DiscordCommand::CancelPictures(urls)) => {
                self.pictures.cancel(&urls);
                return;
            }
            Command::Discord(DiscordCommand::ReleasePreviews) => {
                self.channels.release_previews();
                return;
            }
            Command::Discord(DiscordCommand::Reconnect) => {
                self.discord.reconnect();
                return;
            }
            Command::Discord(DiscordCommand::PrefetchPictures(urls)) => {
                self.pictures.prefetch(&self.discord, urls);
                return;
            }
            Command::PlayVideo {
                room,
                item,
                index,
                width,
                height,
                speakers,
            } => {
                self.play_video(room, item, index, (width, height), speakers, events);
                return;
            }
            Command::Video(VideoCommand::Stop) => {
                self.stop_video(events);
                return;
            }
            Command::Video(command) => {
                if let Some(playback) = &mut self.video {
                    playback.command(command);
                    self.video_sound = (playback.video.volume, playback.video.muted);
                    let _ = events.send(Event::Video(Some(playback.video.clone())));
                }
                return;
            }
            Command::PlayVoiceMessage {
                room,
                item,
                speakers,
                tuning,
            } => {
                self.play_voice_message(room, item, speakers, tuning, None, events);
                return;
            }
            Command::MoveVoiceMessage {
                room,
                item,
                at_ms,
                speakers,
                tuning,
            } => {
                self.play_voice_message(room, item, speakers, tuning, Some(at_ms), events);
                return;
            }
            Command::TuneVoiceMessage(tuning) => {
                if let Some(player) = &self.voice_message {
                    player.tune(tuning);
                }
                return;
            }
            Command::PauseVoiceMessage => {
                if let Some(player) = &mut self.voice_message {
                    player.set_playing(false);
                    let _ = events.send(Event::VoiceMessage(Some(player.playback.clone())));
                }
                return;
            }
            // A video or voice message plays only while its channel is
            // open, or its thread beside it.
            Command::Open(_) | Command::CloseRoom => {
                self.stop_video(events);
                self.stop_voice_message(events);
            }
            Command::Aside(ref beside) => {
                let shown = self.channels.aside.as_ref().map(|aside| &aside.room);
                let closes = |room: &String| shown == Some(room) && beside.as_ref() != Some(room);
                let video = self
                    .video
                    .as_ref()
                    .is_some_and(|playback| closes(&playback.video.room));
                let voice_message = self
                    .voice_message
                    .as_ref()
                    .is_some_and(|player| closes(&player.playback.room));
                if video {
                    self.stop_video(events);
                }
                if voice_message {
                    self.stop_voice_message(events);
                }
            }
            _ => {}
        }
        self::command(
            command,
            Ok(&self.discord),
            &mut self.channels,
            &self.done,
            events,
        );
    }

    fn stop_video(&mut self, events: &UnboundedSender<Event>) {
        if self.video.take().is_some() {
            let _ = events.send(Event::Video(None));
        }
    }

    fn stop_voice_message(&mut self, events: &UnboundedSender<Event>) {
        if self.voice_message.take().is_some() {
            let _ = events.send(Event::VoiceMessage(None));
        }
    }

    /// Plays a voice message on from where it paused, or from the start in
    /// place of any other once its recording downloads. With `moved_to`, it
    /// moves there instead, playing or paused as it was, or in place of any
    /// other waits there paused.
    fn play_voice_message(
        &mut self,
        room: String,
        item: String,
        speakers: Option<String>,
        tuning: crate::chat::VoiceTuning,
        moved_to: Option<u64>,
        events: &UnboundedSender<Event>,
    ) {
        if let Some(player) = self
            .voice_message
            .as_mut()
            .filter(|player| player.playback.room == room && player.playback.item == item)
        {
            player.tune(tuning);
            match moved_to {
                Some(at) => player.move_to(at),
                None => player.set_playing(true),
            }
            let _ = events.send(Event::VoiceMessage(Some(player.playback.clone())));
            return;
        }
        self.voice_message = None;
        let url = self
            .channels
            .shown_mut(&room)
            .and_then(|channel| channel.attachment(&item, 0))
            .map(|recording| recording.url.clone());
        let playback = VoicePlayback {
            room,
            item,
            ..Default::default()
        };
        let Some(url) = url else {
            let _ = events.send(Event::VoiceMessage(Some(VoicePlayback {
                error: Some("This voice message is no longer available.".into()),
                ..playback
            })));
            return;
        };
        let discord = self.discord.clone();
        let player =
            crate::voice_message::Player::start(playback, speakers, tuning, moved_to, async move {
                discord.download_now(&url, MAX_VOICE_MESSAGE_BYTES).await
            });
        let _ = events.send(Event::VoiceMessage(Some(player.playback.clone())));
        self.voice_message = Some(player);
    }

    /// Plays an attachment's video in place of its poster, or a sound
    /// file in its card, as it downloads, in place of any other.
    fn play_video(
        &mut self,
        room: String,
        item: String,
        index: usize,
        frame: (u32, u32),
        speakers: Option<String>,
        events: &UnboundedSender<Event>,
    ) {
        self.video = None;
        let mut video = Video {
            room,
            item,
            index,
            audio: false,
            frames: None,
            played_ms: None,
            duration_ms: None,
            size: None,
            loading: true,
            playing: true,
            ended: false,
            sound: false,
            muted: self.video_sound.1,
            volume: self.video_sound.0,
            error: None,
        };
        // A sound file plays from the file itself, as a video does.
        let found = self
            .channels
            .shown_mut(&video.room)
            .and_then(|channel| channel.attachment(&video.item, index))
            .and_then(|attachment| {
                let url = match &attachment.video_url {
                    Some(url) => url.clone(),
                    None if attachment.audio => attachment.url.to_string(),
                    None => return None,
                };
                Some((url, attachment.size, attachment.audio))
            });
        let Some((url, size, audio)) = found else {
            video.loading = false;
            video.error = Some("This video is no longer available.".into());
            let _ = events.send(Event::Video(Some(video)));
            return;
        };
        video.audio = audio;
        let directory = yapfast_discord::cache::videos()
            .unwrap_or_else(|| std::env::temp_dir().join("yapfast-videos"));
        let discord = self.discord.clone();
        let fetch = move |from, to| {
            let (discord, url) = (discord.clone(), url.clone());
            async move { discord.download_part(&url, from, to, MAX_VIDEO_BYTES).await }
        };
        match crate::playback::Playback::start(
            video.clone(),
            &directory,
            size,
            if audio { None } else { Some(frame) },
            speakers,
            fetch,
        ) {
            Ok(playback) => {
                let _ = events.send(Event::Video(Some(playback.video.clone())));
                self.video = Some(playback);
            }
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), "could not play a video");
                video.loading = false;
                video.error = Some(if audio {
                    "Yapfast couldn't play this file.".into()
                } else {
                    "Yapfast couldn't play this video.".into()
                });
                let _ = events.send(Event::Video(Some(video)));
            }
        }
    }

    /// Waits for Discord. Cancel safe: the chat actor handles what it returns.
    pub(crate) async fn wait(&mut self) -> Wake {
        let typing_deadline = self.channels.typing_deadline;
        tokio::select! {
            snapshot = changed(&mut self.states) => Wake::Snapshot(snapshot),
            event = next_live(&mut self.live) => Wake::Live(event),
            Some(finished) = self.finished.recv() => Wake::Finished(finished),
            _ = self.saving.tick() => Wake::Save,
            () = wait_for_typing_expiry(typing_deadline) => Wake::TypingExpired,
            wake = next_video(&mut self.video) => Wake::Video(wake),
            report = next_voice_message(&mut self.voice_message) => Wake::VoiceMessage(report),
            song = next_song(&mut self.music) => Wake::Music(song),
            status = next_listen_along(&mut self.listen_along) => Wake::ListenAlong(status),
            count = next_change(&mut self.not_premium) => Wake::NotPremium(count),
            own = next_change(&mut self.spotify_own) => Wake::SpotifyOwn(own),
            count = next_change(&mut self.auto_paused) => Wake::AutoPaused(count),
        }
    }

    pub(crate) fn handle(&mut self, wake: Wake, events: &UnboundedSender<Event>) {
        match wake {
            Wake::Snapshot(Some(snapshot)) => {
                let online = snapshot.status == Status::Online;
                // Live events stop with the connection: kept channels load
                // their latest page again when opened, and messages sent
                // while disconnected arrive with the open one's.
                if !online && self.online {
                    self.channels.missed();
                }
                if online
                    && !self.online
                    && let Some(channel) = &mut self.channels.open
                {
                    channel.refresh(&self.discord, &self.done);
                }
                // The account's lists are here for the first time since it
                // connected, so a plugin that reads them can look things up.
                #[cfg(feature = "plugins")]
                plugins_ready(&snapshot, online && !self.online, events);
                // The session asks the plugins about the activities it
                // publishes, from when it connects.
                #[cfg(feature = "plugins")]
                plugin_more::filter_presence(&self.discord, online && !self.online, events);
                self.online = online;
                // Refresh collapsed messages and thread links when their snapshot data changes.
                for channel in self
                    .channels
                    .open
                    .iter_mut()
                    .chain(&mut self.channels.aside)
                {
                    if channel.loaded
                        && (channel.message_visibility_changed(&snapshot)
                            || channel.links_changed(&snapshot))
                    {
                        render::publish(channel, &self.discord, &self.done, events);
                    }
                }
                let _ = events.send(Event::Discord(snapshot));
                if let Some(channel) = &mut self.channels.open {
                    render::send_topic(channel, &self.discord, events, false);
                }
            }
            Wake::Live(Some(event)) => {
                live(event, &self.discord, &mut self.channels, &self.done, events);
            }
            Wake::Finished(done) => {
                finished(
                    done,
                    Some(&self.discord),
                    &mut self.channels,
                    &self.done,
                    events,
                );
            }
            Wake::Save => self.channels.save(),
            Wake::TypingExpired => self.channels.expire_typing(Instant::now(), events),
            Wake::Video(wake) => {
                if let Some(playback) = &mut self.video {
                    playback.handle(wake);
                    let _ = events.send(Event::Video(Some(playback.video.clone())));
                }
            }
            Wake::VoiceMessage(report) => {
                if let Some(player) = &mut self.voice_message {
                    let gone = report.is_none();
                    let playing = player.handle(report);
                    let _ = events.send(Event::VoiceMessage(
                        (!gone).then(|| player.playback.clone()),
                    ));
                    if !playing {
                        self.voice_message = None;
                    }
                }
            }
            #[cfg(feature = "plugins")]
            Wake::Music(Some(song)) => {
                let now = yapfast_discord::spotify::now_of_activity(
                    song.as_deref(),
                    crate::clock::now_ms(),
                );
                let _ = events.send(Event::SpotifyShared(now));
            }
            #[cfg(not(feature = "plugins"))]
            Wake::Music(Some(_)) => {}
            Wake::Music(None) => {}
            Wake::ListenAlong(Some(status)) => {
                let _ = events.send(Event::ListenAlong(listen_along_status(status)));
            }
            Wake::ListenAlong(None) => {}
            Wake::NotPremium(Some(_)) => {
                let _ = events.send(Event::SpotifyNotPremium);
            }
            Wake::SpotifyOwn(Some(own)) => {
                let _ = events.send(Event::SpotifyPlayer(SpotifyPlayer {
                    linked: own.linked,
                    device: own.device.is_some(),
                    track: own.playing.map(|(track, _)| track),
                }));
            }
            Wake::AutoPaused(Some(_)) => {
                let _ = events.send(Event::SpotifyAutoPaused);
            }
            Wake::NotPremium(None) | Wake::SpotifyOwn(None) | Wake::AutoPaused(None) => {}
            Wake::Snapshot(None) | Wake::Live(None) => {}
        }
    }
}

async fn wait_for_typing_expiry(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
        None => std::future::pending().await,
    }
}

async fn next_listen_along(
    status: &mut Option<watch::Receiver<yapfast_discord::listen_along::Status>>,
) -> Option<yapfast_discord::listen_along::Status> {
    let Some(receiver) = status else {
        return std::future::pending().await;
    };
    if receiver.changed().await.is_err() {
        *status = None;
        return None;
    }
    Some(receiver.borrow_and_update().clone())
}

/// A watch's next value, or never without one; none once its sender went.
async fn next_change<T: Clone>(receiver: &mut Option<watch::Receiver<T>>) -> Option<T> {
    let Some(watching) = receiver else {
        return std::future::pending().await;
    };
    if watching.changed().await.is_err() {
        *receiver = None;
        return None;
    }
    Some(watching.borrow_and_update().clone())
}

/// The session's word on listening along, in the application's.
fn listen_along_status(status: yapfast_discord::listen_along::Status) -> ListenAlongStatus {
    use yapfast_discord::listen_along::{Status, Stopped};
    match status {
        Status::Off => ListenAlongStatus::Off,
        Status::Starting { host } => ListenAlongStatus::Starting { host },
        Status::Following(following) => ListenAlongStatus::Following {
            host: following.host,
            party: following.party,
            track: following.track,
        },
        Status::Stopped { host, why } => ListenAlongStatus::Stopped {
            host,
            why: match why {
                Stopped::Asked => ListenAlongEnd::Asked,
                Stopped::HostStopped => ListenAlongEnd::HostStopped,
                Stopped::Paused => ListenAlongEnd::Paused,
                Stopped::NoDevice => ListenAlongEnd::NoDevice,
                Stopped::NotPremium => ListenAlongEnd::NotPremium,
            },
        },
    }
}

/// What the playing video next does, or never without one.
async fn next_video(video: &mut Option<crate::playback::Playback>) -> crate::playback::Wake {
    match video {
        Some(playback) => playback.wait().await,
        None => std::future::pending().await,
    }
}

/// What the voice message playing next tells, or never without one.
async fn next_voice_message(
    player: &mut Option<crate::voice_message::Player>,
) -> Option<crate::voice_message::Report> {
    match player {
        Some(player) => player.wait().await,
        None => std::future::pending().await,
    }
}

/// The next song the session shares, or never after it is gone.
async fn next_song(
    music: &mut Option<watch::Receiver<Option<Arc<serde_json::Value>>>>,
) -> Option<Option<Arc<serde_json::Value>>> {
    let Some(receiver) = music else {
        return std::future::pending().await;
    };
    if receiver.changed().await.is_err() {
        *music = None;
        return None;
    }
    Some(receiver.borrow_and_update().clone())
}

/// The next snapshot, or never after the connection is gone.
async fn changed(states: &mut Option<watch::Receiver<Arc<Snapshot>>>) -> Option<Arc<Snapshot>> {
    let Some(receiver) = states else {
        return std::future::pending().await;
    };
    if receiver.changed().await.is_err() {
        *states = None;
        return None;
    }
    Some(receiver.borrow_and_update().clone())
}

/// The next message event, or never after the connection is gone.
async fn next_live(
    live: &mut Option<broadcast::Receiver<Live>>,
) -> Option<Result<Live, RecvError>> {
    let Some(receiver) = live else {
        return std::future::pending().await;
    };
    match receiver.recv().await {
        Err(RecvError::Closed) => {
            *live = None;
            None
        }
        event => Some(event),
    }
}

/// Why Discord commands fail when no account is linked.
pub(crate) const NOT_LINKED: &str = "Discord isn't linked on this device.";

/// Whether a plugin may want what Discord's gateway says.
///
/// Discord hands the chat actor every message and reaction the account may
/// read, whether or not a conversation shows it, so this is the only place a
/// plugin hears of a conversation that isn't on screen. The check costs one
/// relaxed load, and while it is off nothing else happens: no envelope is
/// built, nothing is serialized, and no event is sent.
#[cfg(feature = "plugins")]
static PLUGIN_WATCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The kinds of gateway event a plugin subscribed to, one bit per
/// [`EventKind`](yapfast_plugin_api::event::EventKind), in the layout
/// [`Subscriptions::bit`](crate::plugins::registry::Subscriptions::bit) gives
/// them: the same number the bridge reads before it writes an event, so a kind
/// it would drop is one the gateway never builds.
///
/// The flag above says a plugin is on; this says which of the gateway's events
/// one wants, so an event nobody subscribed to costs one relaxed load here
/// instead of a room lookup and a serialized payload.
#[cfg(feature = "plugins")]
static PLUGIN_WANTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Says whether the gateway's events are handed to the plugin system, and
/// which kinds a plugin subscribed to. The application sets both once the
/// store says a plugin is enabled, and clears them when the last one is turned
/// off.
#[cfg(feature = "plugins")]
pub fn watch_messages(watching: bool, wanted: u64) {
    PLUGIN_WANTS.store(wanted, std::sync::atomic::Ordering::Relaxed);
    PLUGIN_WATCH.store(watching, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a plugin wants this kind of gateway event: one relaxed load, and
/// nothing built while it says no.
#[cfg(feature = "plugins")]
fn wants(kind: yapfast_plugin_api::event::EventKind) -> bool {
    PLUGIN_WANTS.load(std::sync::atomic::Ordering::Relaxed)
        & crate::plugins::registry::Subscriptions::bit(kind)
        != 0
}

/// The account connected and Discord's own lists came with it, which is when a
/// plugin that asks for the account may read them.
#[cfg(feature = "plugins")]
pub fn plugins_ready(snapshot: &Snapshot, connected: bool, events: &UnboundedSender<Event>) {
    use crate::application::plugins::{News, envelope};
    if !connected || !PLUGIN_WATCH.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let account = snapshot.user_id.clone().unwrap_or_default();
    let payload = serde_json::json!({ "account": &account });
    let envelope = envelope(
        yapfast_plugin_api::event::EventKind::AccountReady,
        yapfast_plugin_api::event::Network::Discord,
        None,
        Some(account),
        true,
        payload,
    );
    let _ = events.send(Event::Plugin(News::Observed(envelope)));
}

/// Hands one of the gateway's events to the plugin system, if any plugin is
/// watching.
///
/// The room is the one Discord shows the channel in, from the conversations
/// held here or the account's own list for a channel nobody has open: a plugin
/// hears of every channel the account may read, not only those on screen.
#[cfg(feature = "plugins")]
pub fn plugins_observed(
    event: &Result<Live, RecvError>,
    discord: &Discord,
    channels: &Channels,
    events: &UnboundedSender<Event>,
) {
    use yapfast_plugin_api::event::EventKind;
    if !PLUGIN_WATCH.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Ok(event) = event else {
        return;
    };
    // Each arm asks for its own kind first: an event nobody subscribed to is
    // dropped before the room is looked up and the payload built, which is what
    // makes a busy account cost nothing when the one plugin watching only reads
    // messages.
    match event {
        Live::Created(message) if wants(EventKind::MessageCreate) => {
            plugin_message(discord, channels, events, EventKind::MessageCreate, message);
        }
        Live::Updated(message) if wants(EventKind::MessageUpdate) => {
            plugin_message(discord, channels, events, EventKind::MessageUpdate, message);
        }
        Live::Deleted { channel, id } if wants(EventKind::MessageDelete) => {
            // The message as it was, when a conversation Yapfast holds had it
            // loaded: the event comes before the conversation lets it go, so
            // a logger hears what was deleted, not only its id.
            let room = plugin_room(discord, channels, channel);
            let kept = id.parse::<u64>().ok().and_then(|order| {
                channels
                    .open
                    .iter()
                    .chain(&channels.aside)
                    .chain(&channels.recent)
                    .find(|held| held.channel == *channel)
                    .and_then(|held| held.message(order))
            });
            let (payload, author, own) = match kept {
                Some(message) => {
                    let (view, own) =
                        crate::application::plugins::message_view(discord, &room, message);
                    let author = view.author.id.clone();
                    (
                        serde_json::json!({ "id": format!("d:{id}"), "message": view }),
                        Some(author),
                        own,
                    )
                }
                None => (serde_json::json!({ "id": format!("d:{id}") }), None, false),
            };
            plugin_said(events, EventKind::MessageDelete, room, author, own, payload);
        }
        Live::Reaction {
            channel,
            message,
            key,
            emoji,
            me,
            added,
            user,
            ..
        } => {
            let kind = if *added {
                EventKind::ReactionAdd
            } else {
                EventKind::ReactionRemove
            };
            if wants(kind) {
                plugin_said(
                    events,
                    kind,
                    plugin_room(discord, channels, channel),
                    (!user.is_empty()).then(|| user.clone()),
                    *me,
                    serde_json::json!({ "message": format!("d:{message}"), "key": key, "emoji": emoji, "person": user }),
                );
            }
        }
        Live::Typing {
            guild,
            channel,
            user,
            name,
        } if wants(EventKind::Typing) => plugin_said(
            events,
            EventKind::Typing,
            crate::discord::room_id(
                guild.as_deref().unwrap_or(yapfast_discord::ready::PRIVATE),
                channel,
            ),
            Some(user.clone()),
            false,
            serde_json::json!({ "name": name }),
        ),
        _ => {}
    }
}

/// A message the gateway brought or changed, as a plugin sees it.
#[cfg(feature = "plugins")]
fn plugin_message(
    discord: &Discord,
    channels: &Channels,
    events: &UnboundedSender<Event>,
    kind: yapfast_plugin_api::event::EventKind,
    message: &Message,
) {
    use crate::application::plugins::message_view;
    let room = plugin_room(discord, channels, &message.channel_id);
    let (view, own) = message_view(discord, &room, message);
    plugin_said(
        events,
        kind,
        room,
        Some(view.author.id.clone()),
        own,
        serde_json::to_value(&view).unwrap_or_default(),
    );
}

/// One envelope to the plugin system, by the event path every other event
/// takes.
#[cfg(feature = "plugins")]
fn plugin_said(
    events: &UnboundedSender<Event>,
    kind: yapfast_plugin_api::event::EventKind,
    room: String,
    author: Option<String>,
    own: bool,
    payload: serde_json::Value,
) {
    use crate::application::plugins::{News, envelope};
    let envelope = envelope(
        kind,
        yapfast_plugin_api::event::Network::Discord,
        Some(room),
        author,
        own,
        payload,
    );
    let _ = events.send(Event::Plugin(News::Observed(envelope)));
}

/// The room Discord shows a channel in: one of the conversations held here, or
/// from the account's own channel list for a channel nobody has open.
#[cfg(feature = "plugins")]
fn plugin_room(discord: &Discord, channels: &Channels, channel: &str) -> String {
    let held = channels
        .open
        .iter()
        .chain(&channels.aside)
        .chain(&channels.recent)
        .find(|held| held.channel == channel)
        .map(|held| held.room.clone());
    if let Some(room) = held {
        return room;
    }
    let snapshot = discord.snapshots().borrow().clone();
    let guild = snapshot.servers.iter().find_map(|marked| {
        let server = &marked.server;
        server
            .text_channels
            .iter()
            .chain(&server.voice_channels)
            .chain(server.threads.iter())
            .any(|known| known.id == channel)
            .then(|| server.id.clone())
    });
    crate::discord::room_id(
        guild.as_deref().unwrap_or(yapfast_discord::ready::PRIVATE),
        channel,
    )
}

/// Answers a command for Discord while Discord isn't running, which `why`
/// explains: it fails, so nothing waits on it.
pub(crate) fn without(command: Command, why: &str, events: &UnboundedSender<Event>) {
    #[cfg(feature = "plugins")]
    if let Command::Discord(DiscordCommand::ForPlugin { command, .. }) = command {
        return without(*command, why, events);
    }
    let (done, _) = tokio::sync::mpsc::unbounded_channel();
    self::command(command, Err(why), &mut Channels::default(), &done, events);
}

#[cfg(test)]
mod tests;
