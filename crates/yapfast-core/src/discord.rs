//! Discord servers, channels and DMs in Yapfast's lists. They appear as servers,
//! channels and DMs with ids that can't collide with Matrix ones, so the
//! rail, channel list, DM list, timeline, voice dock and the one-call rule
//! cover them. A DM's id takes `@me` for its server, as in Discord's links.
//! The ids are known in every build; listing needs the `discord` feature.
#[cfg(feature = "discord")]
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

#[cfg(feature = "discord")]
use futures_util::future::{AbortHandle, AbortRegistration, Abortable};
#[cfg(feature = "discord")]
use tokio::{
    sync::{Notify, mpsc::UnboundedSender},
    task::JoinSet,
};
#[cfg(feature = "discord")]
use yapfast_discord::{
    marked::{ChannelMarks, MarkedChannel, MarkedServer},
    ready::{Access, PRIVATE},
    service::{Conversation, Discord, Snapshot, VoiceMember},
};

#[cfg(feature = "discord")]
use crate::{
    chat::{self, ChatRoom, ChatServer, Event, Reacts, VoicePerson},
    network::Network,
};

pub(crate) const PREFIX: &str = "discord:";
/// Discord channels kept after closing, so going back to one shows it at
/// once, and of each, the newest messages kept. Decoded previews use one
/// eight MiB cache across these channels and come back from disk after eviction.
pub const KEPT_CHANNELS: usize = 40;
pub const KEPT_MESSAGES: usize = 200;

/// The games this device names itself: an executable, by file name or full
/// path, and the game to show for it. Detection running takes them at once.
pub fn set_custom_games(games: &[(String, String)]) {
    #[cfg(feature = "discord")]
    yapfast_discord::game_detection::custom_games::set(
        games
            .iter()
            .map(
                |(executable, name)| yapfast_discord::game_detection::custom_games::CustomGame {
                    executable: executable.clone(),
                    name: name.clone(),
                },
            )
            .collect(),
    );
    #[cfg(not(feature = "discord"))]
    let _ = games;
}

/// The programs and games this device never shows as the game being played,
/// each an executable (a file name or a full path) or the name shown after
/// Playing. Detection running takes them at once.
pub fn set_blocked_games(blocked: &[String]) {
    #[cfg(feature = "discord")]
    yapfast_discord::game_detection::custom_games::set_blocked(blocked.to_vec());
    #[cfg(not(feature = "discord"))]
    let _ = blocked;
}

/// The games the running programs are taken for now, each by the name that
/// would show after Playing; none while detection isn't scanning, as when
/// sharing the game is off.
pub fn detected_games() -> Vec<String> {
    #[cfg(feature = "discord")]
    {
        yapfast_discord::game_detection::custom_games::detected()
    }
    #[cfg(not(feature = "discord"))]
    {
        Vec::new()
    }
}

#[cfg(feature = "discord")]
use crate::chat::is_frame_layer;

/// The categories message requests are listed under in the DM list.
pub const REQUESTS: &str = "Message requests";
pub const SPAM: &str = "Spam";
/// Icons and avatars are small; anything larger isn't one.
#[cfg(feature = "discord")]
const MAX_PICTURE_BYTES: usize = 4 * 1024 * 1024;
/// Profile banners, at the full profile's width; Discord's are 5:2.
#[cfg(feature = "discord")]
const BANNER_SIZE: (u32, u32) = (600, 240);
/// Decorations and nameplates. A decoration is 288 pixels square, shrunk to
/// show on the card's 96 pixels as sharply as an avatar on its 80. A nameplate,
/// 448x84 or 672x126, is shrunk to the smaller, twice a row's height.
#[cfg(feature = "discord")]
const COLLECTIBLE_SIZE: (u32, u32) = (448, 160);
/// A layer of a profile frame, about as wide as a card draws it past its
/// sides; a rail runs the card's height. Shrinking one twice as wide when
/// it's drawn leaves its edges jagged.
#[cfg(feature = "discord")]
const FRAME_SIZE: (u32, u32) = (460, 1600);
/// The most a profile badge's icon is decoded at: twice the 20px it shows at.
#[cfg(feature = "discord")]
const BADGE_SIZE: u32 = 40;
/// The most a profile effect's picture is decoded at: Discord's are 450 by 880
/// pixels, and cover a card of 340 pixels or so.
#[cfg(feature = "discord")]
const EFFECT_SIZE: (u32, u32) = (340, 680);
/// Pictures downloading at once. They have turns of their own, apart from
/// the previews' (see `Api::download`), so neither waits behind the other.
#[cfg(feature = "discord")]
const PARALLEL_DOWNLOADS: usize = 8;
/// Pictures decoding at once, from disk or the network.
#[cfg(feature = "discord")]
const PARALLEL_DECODES: usize = 4;
/// Encoded pictures held while downloading or decoding. Keeping room for
/// both preserves the eight network slots without reading an unbounded
/// number of cached pictures ahead of the four decoders.
#[cfg(feature = "discord")]
const PARALLEL_BUFFERS: usize = PARALLEL_DOWNLOADS + PARALLEL_DECODES;
/// Background cache-fill workers, shared across every prefetch call, enough
/// to use all network slots when no foreground picture is waiting.
#[cfg(feature = "discord")]
const PREFETCH_WORKERS: usize = PARALLEL_DOWNLOADS;
/// Tries per picture whose download may work later, before its initial
/// shows for good.
#[cfg(feature = "discord")]
const PICTURE_TRIES: u32 = 6;
/// How long downloads wait after a failure, doubling with each one after.
#[cfg(feature = "discord")]
const FIRST_WAIT: Duration = Duration::from_secs(10);
#[cfg(feature = "discord")]
const LAST_WAIT: Duration = Duration::from_secs(5 * 60);

/// The server part of a DM's room id.
pub const DM_GUILD: &str = "@me";

/// Encoded bytes held until a decoder takes its turn. Public pictures
/// above one cache chunk can be read in place. Small files stay cheaper
/// to read directly, and private pictures stay encrypted on disk.
#[cfg(feature = "discord")]
enum Encoded {
    Bytes(Vec<u8>),
    Mapped(memmap2::Mmap),
}

#[cfg(feature = "discord")]
impl Encoded {
    fn cached(url: &str) -> Option<Self> {
        use std::io::Read;
        use yapfast_discord::cache::{KeptReader, open_picture};

        let mut reader = open_picture(url, MAX_PICTURE_BYTES)?;
        let size = reader.length()? as usize;
        if size >= 64 * 1024
            && let KeptReader::Plain(file) = &reader
        {
            // SAFETY: the public picture cache publishes a new file
            // by rename. Neither replacement nor eviction edits this one.
            if let Ok(mapped) = unsafe { memmap2::Mmap::map(file) } {
                return Some(Self::Mapped(mapped));
            }
        }
        let mut data = Vec::with_capacity(size);
        reader.read_to_end(&mut data).ok()?;
        Some(Self::Bytes(data))
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Self::Bytes(data) => data,
            Self::Mapped(data) => data,
        }
    }
}

/// A picture decoded from what was downloaded from `url`. When it's an
/// animation and Yapfast keeps the file on disk, its frames read from there
/// rather than from a copy in memory.
#[cfg(feature = "discord")]
pub(crate) fn read_kept(url: &str, mut picture: chat::Picture) -> chat::Picture {
    if picture.animation.is_some()
        && let Some(file) = yapfast_discord::cache::kept_picture(url)
    {
        picture.read_from(file);
    }
    picture
}

/// The start of a Discord folder's [`chat::ServerFolder::id`].
const FOLDER_PREFIX: &str = "discord-folder:";

/// The Discord folder a rail tile names.
pub fn parse_folder(id: &str) -> Option<&str> {
    id.strip_prefix(FOLDER_PREFIX)
}

pub fn server_id(guild: &str) -> String {
    format!("{PREFIX}{guild}")
}

pub fn room_id(guild: &str, channel: &str) -> String {
    format!("{PREFIX}{guild}:{channel}")
}

/// The sender of a Discord user's messages in Yapfast's timeline.
pub fn sender_id(user: &str) -> String {
    format!("{PREFIX}{user}")
}

/// The Discord user a timeline message's sender names; none for Matrix.
pub fn sender_user(sender: &str) -> Option<&str> {
    sender.strip_prefix(PREFIX)
}

/// The Discord server and channel of a channel's room id.
pub fn parse_room(id: &str) -> Option<(&str, &str)> {
    id.strip_prefix(PREFIX)?.split_once(':')
}

/// A place in Discord named by one of Discord's own links.
#[cfg(feature = "discord")]
pub use yapfast_discord::link::Route as DiscordRoute;

/// The Discord route a link names, when Yapfast can open it itself.
#[cfg(feature = "discord")]
pub fn discord_route(link: &str) -> Option<DiscordRoute> {
    yapfast_discord::link::parse(link)
}

/// A link Yapfast can open itself, written as one word, as
/// [`yapfast_discord::link::parse_written`] writes it.
#[cfg(feature = "discord")]
pub fn discord_link(link: &str) -> Option<String> {
    yapfast_discord::link::parse_written(link).map(|(_, link)| link)
}

/// How many coded links Discord's client takes from one message.
#[cfg(feature = "discord")]
const CODED_LINKS: usize = 10;

/// The hosts a link may be written without `http://` for, at a word's
/// start, as Discord's client reads them: its invite, template and web
/// hosts.
#[cfg(feature = "discord")]
const BARE_HOSTS: [&str; 4] = ["discord.gg", "discord.new", "discord.com", "discordapp.com"];

/// The invite codes linked in `body`, each once and in order, as Discord's
/// client finds them for its invite cards: code blocks and spans left out,
/// a link ending at a space or one of `"()[]<>` and losing trailing
/// punctuation, `discord.gg/...` taken without its `https://`, and a link
/// in `<...>` still taken. At most 10, as the client takes.
pub fn invite_codes(body: &str) -> Vec<String> {
    #[cfg(not(feature = "discord"))]
    {
        let _ = body;
        Vec::new()
    }
    #[cfg(feature = "discord")]
    {
        if !body
            .as_bytes()
            .windows(7)
            .any(|word| word.eq_ignore_ascii_case(b"discord"))
        {
            return Vec::new();
        }
        let text = without_code(body);
        let mut codes: Vec<String> = Vec::new();
        let mut at = 0;
        while at < text.len() && codes.len() < CODED_LINKS {
            let rest = &text[at..];
            let schemed = ["http://", "https://"].iter().any(|scheme| {
                rest.get(..scheme.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
            });
            // Unblanked text sits on the same characters as `body`'s.
            let bare = !schemed
                && BARE_HOSTS.iter().any(|host| rest.starts_with(host))
                && body[..at]
                    .chars()
                    .next_back()
                    .is_none_or(char::is_whitespace);
            if !schemed && !bare {
                at += rest.chars().next().map_or(1, char::len_utf8);
                continue;
            }
            let end = rest
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '"' | '(' | ')' | '[' | ']' | '<' | '>')
                })
                .unwrap_or(rest.len());
            let link =
                rest[..end].trim_end_matches(['.', ',', ';', ':', '?', '\'', '*', '_', '~', '|']);
            let link = if bare {
                format!("http://{link}")
            } else {
                link.to_owned()
            };
            if let Some((DiscordRoute::Invite { code }, _)) =
                yapfast_discord::link::parse_written(&link)
                && !codes.contains(&code)
            {
                codes.push(code);
            }
            at += end.max(1);
        }
        codes
    }
}

/// `body` with its code blanked to spaces, as Discord's client blanks it
/// before looking for links: a block in three or more backticks, to the
/// next three or the end, and a span in one or two.
#[cfg(feature = "discord")]
fn without_code(body: &str) -> String {
    let mut text = body.as_bytes().to_vec();
    let ticks = |at: usize| {
        body.as_bytes()[at..]
            .iter()
            .take_while(|&&b| b == b'`')
            .count()
    };
    let mut at = 0;
    while at < text.len() {
        if text[at] != b'`' {
            at += 1;
            continue;
        }
        let opening = ticks(at);
        let end = if opening >= 3 {
            let mut look = at + opening;
            loop {
                if look >= text.len() {
                    break Some(text.len());
                }
                let run = ticks(look);
                if run >= 3 {
                    break Some(look + run);
                }
                look += run.max(1);
            }
        } else {
            // The span's ticks, its text without a tick, then as many
            // ticks again and no more.
            let inside = at + opening;
            let text_end = inside
                + body.as_bytes()[inside..]
                    .iter()
                    .take_while(|&&b| b != b'`')
                    .count();
            (text_end > inside && text_end < text.len() && ticks(text_end) == opening)
                .then_some(text_end + opening)
        };
        match end {
            Some(end) => {
                text[at..end].fill(b' ');
                at = end;
            }
            None => at += 1,
        }
    }
    // Only whole characters became spaces, between backticks.
    String::from_utf8(text).unwrap_or_default()
}

/// The Discord server a server id names, as [`server_id`] makes it.
pub fn parse_server(id: &str) -> Option<&str> {
    id.strip_prefix(PREFIX).filter(|guild| !guild.contains(':'))
}

/// A custom status or what someone is doing, as it shows: the address of the
/// picture of the custom emoji it starts with, and its words. See
/// `yapfast_discord::member_list::activity`.
pub fn status_parts(status: &str) -> (Option<String>, &str) {
    #[cfg(feature = "discord")]
    if let Some((emoji, words)) = yapfast_discord::member_list::status_emoji(status) {
        return (emoji_picture(&emoji.id), words);
    }
    (None, status)
}

/// `text` with each custom emoji in Discord's markup (`<:name:id>`,
/// `<a:name:id>`) written as the timeline writes it, `:name:`, and those
/// emoji, each once, with their pictures: what a plugin's replacement says
/// draws as a message's own emoji do. Text without any comes back as it was.
pub fn emoji_markup(text: &str) -> (String, Vec<crate::chat::CustomEmoji>) {
    #[cfg(feature = "discord")]
    {
        let found = yapfast_discord::message::custom_emoji(text);
        if found.is_empty() {
            return (text.to_owned(), Vec::new());
        }
        let mut shown = text.to_owned();
        let emoji = found
            .into_iter()
            .map(|emoji| {
                let named = format!(":{}:", emoji.name);
                for markup in [
                    format!("<:{}:{}>", emoji.name, emoji.id),
                    format!("<a:{}:{}>", emoji.name, emoji.id),
                ] {
                    shown = shown.replace(&markup, &named);
                }
                chat::CustomEmoji {
                    text: named,
                    picture: yapfast_discord::ready::custom_emoji(
                        &emoji.id,
                        emoji.animated,
                        chat::EMOJI_PICTURE_SIZE,
                    ),
                    id: emoji.id,
                    animated: emoji.animated,
                    usable: true,
                }
            })
            .collect();
        (shown, emoji)
    }
    #[cfg(not(feature = "discord"))]
    (text.to_owned(), Vec::new())
}

/// The address of a custom emoji's picture; none in a build without Discord.
pub fn emoji_picture(id: &str) -> Option<String> {
    #[cfg(feature = "discord")]
    return Some(yapfast_discord::ready::custom_emoji(
        id,
        false,
        crate::chat::EMOJI_PICTURE_SIZE,
    ));
    #[cfg(not(feature = "discord"))]
    {
        let _ = id;
        None
    }
}

/// When the session of a voice channel with people in it started; none
/// once it's empty, though Discord's word that it ended may lag.
#[cfg(feature = "discord")]
fn voice_started(snapshot: &Snapshot, channel: &str) -> Option<u64> {
    snapshot
        .voice
        .get(channel)
        .is_some_and(|members| !members.is_empty())
        .then(|| snapshot.voice_started.get(channel).copied())
        .flatten()
}

/// Who is in a voice channel or DM call.
#[cfg(feature = "discord")]
fn in_voice(snapshot: &Snapshot, channel: &str) -> Vec<VoicePerson> {
    snapshot
        .voice
        .get(channel)
        .into_iter()
        .flatten()
        .map(voice_person)
        .collect()
}

#[cfg(feature = "discord")]
/// A server tag as Yapfast's chat shows it.
pub fn server_tag(tag: Option<yapfast_discord::message::Tag>) -> Option<chat::ServerTag> {
    let tag = tag?;
    Some(chat::ServerTag {
        text: tag.text,
        badge: tag.badge,
        guild: tag.guild,
    })
}

#[cfg(feature = "discord")]
/// Discord's presence as Yapfast's chat names it.
pub fn presence(presence: yapfast_discord::member_list::Presence) -> chat::Presence {
    use yapfast_discord::member_list::Presence as Discord;
    match presence {
        Discord::Online => chat::Presence::Online,
        Discord::Mobile => chat::Presence::Mobile,
        Discord::Idle => chat::Presence::Idle,
        Discord::DoNotDisturb => chat::Presence::DoNotDisturb,
        Discord::Offline => chat::Presence::Offline,
    }
}

#[cfg(feature = "discord")]
fn voice_person(member: &yapfast_discord::service::VoiceMember) -> VoicePerson {
    VoicePerson {
        id: member.user_id.clone(),
        name: member.name.clone(),
        avatar: Some(member.avatar.clone()),
        muted: member.muted,
        deafened: member.deafened,
        server_muted: member.server_muted,
        speaking_blocked: member.speaking_blocked,
        server_deafened: member.server_deafened,
        streaming: member.streaming,
        video: member.video,
        elsewhere: member.elsewhere,
        joined: member.joined,
        style: member.style.map(|style| Arc::new(style.into())),
        tag: server_tag(member.tag.clone()),
    }
}

#[cfg(feature = "discord")]
/// The servers, channels and DMs to list, in Discord's order: by category,
/// text channels before voice channels in each, and the latest DM first.
/// They stay listed while Discord reconnects; joining and sending wait for
/// the connection. Voice channels this account can see but not join are
/// listed locked, as in Discord, though their chat may be read, and
/// channels it can't send in are read-only. Channels hidden from it are
/// listed locked only with `show_hidden`.
pub fn index(snapshot: &Snapshot, show_hidden: bool) -> (Vec<Arc<ChatRoom>>, Vec<Arc<ChatServer>>) {
    let mut index = Index::default();
    index.update(snapshot, show_hidden);
    (
        index.rooms().cloned().collect(),
        index.servers().cloned().collect(),
    )
}

/// [`index`], kept between snapshots: each server's rooms are made again
/// only when the server, this account's marks in it, who is in its voice
/// channels or its listed member count changed, so a large account's
/// thousands of channels aren't remade for every change. Rooms and servers
/// that come out the same as before are kept, so the application's lists go
/// on sharing them.
#[cfg(feature = "discord")]
#[derive(Default)]
pub struct Index {
    /// The DMs, the latest first.
    dms: Vec<Arc<ChatRoom>>,
    /// Each DM's room and what it was made from, by DM id.
    dm_sources: HashMap<String, IndexedDm>,
    /// Who the DMs were listed for: those a call rings leave this account out.
    me: String,
    servers: Vec<Indexed>,
    favorites: Arc<yapfast_discord::favorites::Favorites>,
}

/// One DM's room, and what it was made from.
#[cfg(feature = "discord")]
struct IndexedDm {
    /// Compared by address: the tracker shares a DM between snapshots while
    /// it doesn't change.
    source: Arc<Conversation>,
    premium: u8,
    /// Who was in its call.
    voice: Vec<VoiceMember>,
    room: Arc<ChatRoom>,
}

/// One server's rooms, and what they were made from.
#[cfg(feature = "discord")]
struct Indexed {
    /// Compared by address: the server and its marks are each shared
    /// between snapshots while they don't change.
    source: MarkedServer,
    show_hidden: bool,
    premium: u8,
    /// Who was in each of its voice channels with anyone in it, by channel
    /// id, and when its session started.
    voice: Vec<(
        String,
        Vec<yapfast_discord::service::VoiceMember>,
        Option<u64>,
    )>,
    /// The member count of its channel whose list was on screen.
    listed: Option<(String, u64)>,
    /// Its threads on screen, which list while they show.
    viewing: Vec<String>,
    /// References to this server's threads in Favorites, even if not followed.
    favorite_threads: Vec<String>,
    rooms: Vec<Arc<ChatRoom>>,
    server: Arc<ChatServer>,
}

#[cfg(feature = "discord")]
impl Indexed {
    fn voice<'a>(
        snapshot: &'a Snapshot,
        server: &'a yapfast_discord::ready::Server,
    ) -> impl Iterator<
        Item = (
            &'a String,
            &'a Vec<yapfast_discord::service::VoiceMember>,
            Option<u64>,
        ),
    > {
        server.voice_channels.iter().filter_map(|channel| {
            snapshot
                .voice
                .get_key_value(&channel.id)
                .filter(|(_, members)| !members.is_empty())
                .map(|(id, members)| (id, members, voice_started(snapshot, id)))
        })
    }

    fn listed<'a>(
        snapshot: &'a Snapshot,
        server: &yapfast_discord::ready::Server,
    ) -> Option<&'a (String, u64)> {
        snapshot.listed.as_ref().filter(|(channel, _)| {
            server
                .text_channels
                .iter()
                .chain(server.threads.iter())
                .any(|text| &text.id == channel)
        })
    }

    fn viewing(snapshot: &Snapshot, server: &yapfast_discord::ready::Server) -> Vec<String> {
        snapshot
            .viewing
            .iter()
            .filter(|viewing| server.threads.iter().any(|thread| &thread.id == *viewing))
            .cloned()
            .collect()
    }

    fn favorite_threads<'a>(
        snapshot: &'a Snapshot,
        server: &'a yapfast_discord::ready::Server,
    ) -> impl Iterator<Item = &'a str> {
        server
            .threads
            .iter()
            .filter(|thread| favorite_thread(snapshot, &thread.id))
            .map(|thread| thread.id.as_str())
    }

    /// Whether these rooms still show `server` in `snapshot`.
    fn current(
        &self,
        snapshot: &Snapshot,
        server: &MarkedServer,
        show_hidden: bool,
        premium: u8,
        favorites_changed: bool,
    ) -> bool {
        Arc::ptr_eq(&self.source.server, &server.server)
            && Arc::ptr_eq(&self.source.marks, &server.marks)
            && self.show_hidden == show_hidden
            && self.premium == premium
            && self.listed.as_ref() == Self::listed(snapshot, server)
            && self.viewing == Self::viewing(snapshot, server)
            && (!favorites_changed
                || self
                    .favorite_threads
                    .iter()
                    .map(String::as_str)
                    .eq(Self::favorite_threads(snapshot, server)))
            && Self::voice(snapshot, server)
                .map(Some)
                .chain(std::iter::once(None))
                .zip(self.voice.iter().map(Some).chain(std::iter::once(None)))
                .all(|(now, then)| match (now, then) {
                    (Some((id, members, started)), Some((was_id, was, was_started))) => {
                        id == was_id && members == was && started == *was_started
                    }
                    (None, None) => true,
                    _ => false,
                })
    }
}

#[cfg(feature = "discord")]
impl Index {
    /// The DMs, then each server's rooms, as listed from the last snapshot.
    pub fn rooms(&self) -> impl Iterator<Item = &Arc<ChatRoom>> {
        self.dms
            .iter()
            .chain(self.servers.iter().flat_map(|indexed| &indexed.rooms))
    }

    /// The servers, as listed from the last snapshot.
    pub fn servers(&self) -> impl Iterator<Item = &Arc<ChatServer>> {
        self.servers.iter().map(|indexed| &indexed.server)
    }

    /// Lists `snapshot`, making again only the servers that changed; see
    /// [`Self::rooms`] and [`Self::servers`].
    pub fn update(&mut self, snapshot: &Snapshot, show_hidden: bool) {
        let premium = snapshot
            .account
            .as_ref()
            .map_or(0, |account| account.premium_type);
        let me = snapshot.user_id.as_deref().unwrap_or_default();
        let favorites_changed = !Arc::ptr_eq(&self.favorites, &snapshot.favorites);
        if favorites_changed {
            self.favorites = snapshot.favorites.clone();
        }
        let mut kept: std::collections::HashMap<String, Indexed> =
            std::mem::take(&mut self.servers)
                .into_iter()
                .map(|indexed| (indexed.source.id.clone(), indexed))
                .collect();
        let folders: std::collections::HashMap<&str, &yapfast_discord::settings::Folder> = snapshot
            .folders
            .iter()
            .flat_map(|folder| folder.servers.iter().map(move |id| (id.as_str(), folder)))
            .collect();
        for server in &snapshot.servers {
            let folder = folders
                .get(server.id.as_str())
                .map(|folder| chat::ServerFolder {
                    id: format!("{FOLDER_PREFIX}{}", folder.id),
                    name: folder.name.clone(),
                    color: folder.color,
                });
            let mut indexed = match kept.remove(&server.id) {
                Some(indexed)
                    if indexed.current(
                        snapshot,
                        server,
                        show_hidden,
                        premium,
                        favorites_changed,
                    ) =>
                {
                    indexed
                }
                last => {
                    let (made, mut listed) = server_rooms(snapshot, server, show_hidden, premium);
                    listed.folder.clone_from(&folder);
                    let (mut rooms, shown) = match last {
                        Some(last) if *last.server == listed => (last.rooms, last.server),
                        Some(last) => (last.rooms, Arc::new(listed)),
                        None => (vec![], Arc::new(listed)),
                    };
                    chat::share_list(&mut rooms, made);
                    Indexed {
                        source: server.clone(),
                        show_hidden,
                        premium,
                        voice: Indexed::voice(snapshot, server)
                            .map(|(id, members, started)| (id.clone(), members.clone(), started))
                            .collect(),
                        listed: Indexed::listed(snapshot, server).cloned(),
                        viewing: Indexed::viewing(snapshot, server),
                        favorite_threads: Indexed::favorite_threads(snapshot, server)
                            .map(str::to_owned)
                            .collect(),
                        rooms,
                        server: shown,
                    }
                }
            };
            // A folder changes without its servers.
            if indexed.server.folder != folder {
                Arc::make_mut(&mut indexed.server).folder = folder;
            }
            self.servers.push(indexed);
        }
        self.update_dms(snapshot, premium, me);
    }

    /// Lists the DMs of `snapshot`, making again only those that changed.
    fn update_dms(&mut self, snapshot: &Snapshot, premium: u8, me: &str) {
        if self.me != me {
            self.dm_sources.clear();
            me.clone_into(&mut self.me);
        }
        self.dms.clear();
        for dm in &snapshot.conversations {
            let voice = snapshot.voice.get(&dm.id).map_or(&[][..], Vec::as_slice);
            let current = |indexed: &IndexedDm| {
                Arc::ptr_eq(&indexed.source, dm)
                    && indexed.premium == premium
                    && indexed.voice == voice
            };
            let room = match self.dm_sources.get_mut(dm.id.as_str()) {
                Some(indexed) if current(indexed) => indexed.room.clone(),
                Some(indexed) => {
                    // A call starting changes the DM but not its room.
                    let room = dm_room(snapshot, dm, premium, me);
                    if *indexed.room != room {
                        indexed.room = Arc::new(room);
                    }
                    indexed.source = dm.clone();
                    indexed.premium = premium;
                    voice.clone_into(&mut indexed.voice);
                    indexed.room.clone()
                }
                None => {
                    let room = Arc::new(dm_room(snapshot, dm, premium, me));
                    let indexed = IndexedDm {
                        source: dm.clone(),
                        premium,
                        voice: voice.to_vec(),
                        room: room.clone(),
                    };
                    self.dm_sources.insert(dm.id.clone(), indexed);
                    room
                }
            };
            self.dms.push(room);
        }
        // Each DM closed leaves one more indexed than listed.
        if self.dm_sources.len() > self.dms.len() {
            let open: HashSet<&str> = snapshot
                .conversations
                .iter()
                .map(|dm| dm.id.as_str())
                .collect();
            self.dm_sources.retain(|id, _| open.contains(id.as_str()));
        }
    }

    /// [`Self::update`], into lists that change only where they differ.
    #[cfg(test)]
    fn update_into(
        &mut self,
        snapshot: &Snapshot,
        show_hidden: bool,
        rooms: &mut Vec<Arc<ChatRoom>>,
        servers: &mut Vec<Arc<ChatServer>>,
    ) -> bool {
        self.update(snapshot, show_hidden);
        chat::sync_list(rooms, self.rooms()) | chat::sync_list(servers, self.servers())
    }
}

/// Discord's epoch, in Unix milliseconds, from which snowflakes count.
#[cfg(feature = "discord")]
const DISCORD_EPOCH: u64 = 1_420_070_400_000;

/// A thread of `server` with its `marks` as a list of its threads shows
/// it, naming people as `names` knows them; none for a channel that isn't a
/// thread.
#[cfg(feature = "discord")]
pub fn listed_thread(
    server: &yapfast_discord::ready::Server,
    names: &yapfast_discord::message::Names,
    thread: &yapfast_discord::ready::Channel,
    marks: ChannelMarks,
) -> Option<chat::ListedThread> {
    let details = thread.thread.as_deref()?;
    let last = details
        .last_message
        .max(thread.id.parse().unwrap_or_default());
    let person = |user: &str| {
        Some(chat::ThreadPerson {
            name: names.name(&server.id, user)?.to_owned(),
            avatar: names.avatar(Some(&server.id), user),
            color: server.color(names.roles(&server.id, user)),
        })
    };
    let recent = details
        .recent
        .as_deref()
        .map(|recent| recent_message(server, names, recent));
    Some(chat::ListedThread {
        room: room_id(&server.id, &thread.id),
        name: thread.name.clone(),
        private: details.private,
        joined: details.joined,
        archived: details.archived,
        last,
        active_ms: snowflake_ms(last),
        owner: details.owner.as_deref().and_then(person),
        recent,
        members: details.members,
        member_avatars: details
            .member_preview
            .iter()
            .map(|user| names.avatar(Some(&server.id), user))
            .collect(),
        tags: details.tags.clone(),
        pinned: details.pinned,
        replies: details.messages,
        opened: marks.opened,
        unread: marks.opened && marks.unread,
        created_ms: snowflake_ms(thread.id.parse().unwrap_or_default()),
    })
}

/// When a snowflake was made, in Unix milliseconds.
#[cfg(feature = "discord")]
pub fn snowflake_ms(snowflake: u64) -> u64 {
    (snowflake >> 22) + DISCORD_EPOCH
}

/// A thread's newest message in `server`, naming its author as `names`
/// knows them.
#[cfg(feature = "discord")]
pub fn recent_message(
    server: &yapfast_discord::ready::Server,
    names: &yapfast_discord::message::Names,
    recent: &yapfast_discord::ready::Recent,
) -> chat::RecentMessage {
    chat::RecentMessage {
        author: thread_person(server, names, &recent.author),
        tag: server_tag(names.server_tag(&recent.author).cloned()),
        text: one_line(&chat::notification_text(
            &names.render(Some(server), &recent.content),
        )),
    }
}

/// Someone a forum's card or a list of threads names, as `names` knows
/// them in `server`; "Unknown" for someone it doesn't.
#[cfg(feature = "discord")]
fn thread_person(
    server: &yapfast_discord::ready::Server,
    names: &yapfast_discord::message::Names,
    user: &str,
) -> chat::ThreadPerson {
    chat::ThreadPerson {
        name: names.name(&server.id, user).unwrap_or("Unknown").to_owned(),
        avatar: names.avatar(Some(&server.id), user),
        color: server.color(names.roles(&server.id, user)),
    }
}

/// A forum post's first message, as its card shows it.
#[cfg(feature = "discord")]
pub fn post_starter(
    server: &yapfast_discord::ready::Server,
    names: &yapfast_discord::message::Names,
    starter: &yapfast_discord::forum::Starter,
) -> chat::PostStarter {
    chat::PostStarter {
        author: thread_person(server, names, &starter.author),
        text: one_line(&chat::notification_text(
            &names.render(Some(server), &starter.content),
        )),
        reaction: starter
            .reaction
            .as_ref()
            .map(|(emoji, count)| (shown_emoji(emoji), *count)),
        picture: starter.picture.clone(),
        spoiler: starter.spoiler,
    }
}

/// Text on one line, its runs of space as one.
#[cfg(feature = "discord")]
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A forum's emoji as a tag or a card shows it.
#[cfg(feature = "discord")]
pub fn shown_emoji(emoji: &yapfast_discord::forum::Emoji) -> chat::ShownEmoji {
    use yapfast_discord::forum::Emoji;
    match emoji {
        Emoji::Unicode(text) => chat::ShownEmoji {
            text: text.clone(),
            picture: None,
        },
        Emoji::Custom { id, name } => chat::ShownEmoji {
            text: format!(":{name}:"),
            picture: Some(yapfast_discord::ready::custom_emoji(id, false, 48)),
        },
    }
}

/// The tags a forum's posts may take, in its order.
#[cfg(feature = "discord")]
pub fn forum_tags(forum: &yapfast_discord::forum::Forum) -> Vec<chat::ForumTag> {
    forum
        .tags
        .iter()
        .map(|tag| chat::ForumTag {
            id: tag.id.clone(),
            name: tag.name.clone(),
            emoji: tag.emoji.as_ref().map(shown_emoji),
            moderated: tag.moderated,
        })
        .collect()
}

/// The item of the last message read in a channel, from its snowflake.
#[cfg(feature = "discord")]
fn read_item(last_read: u64) -> Option<String> {
    (last_read != 0).then(|| format!("d:{last_read}"))
}

/// Where a Discord message's item falls in its channel: its snowflake.
pub fn item_order(item: &str) -> Option<u64> {
    item.strip_prefix("d:")?.parse().ok()
}

/// A DM or group DM as the DM list shows it.
#[cfg(feature = "discord")]
fn dm_room(snapshot: &Snapshot, dm: &Conversation, premium: u8, me: &str) -> ChatRoom {
    ChatRoom {
        id: room_id(PRIVATE, &dm.id),
        network: Network::Discord,
        capabilities: Network::Discord.capabilities(),
        name: dm.name.clone(),
        direct: true,
        voice: false,
        encrypted: false,
        members: dm.people as u64,
        unread: u64::from(dm.unread),
        mentions: dm.mentions,
        // Every message in a DM is a mention by name.
        mention_kinds: crate::mention::MentionKinds::of_total(dm.mentions),
        muted: dm.muted,
        last_read: read_item(dm.last_read),
        locked: false,
        join_locked: false,
        // Replying waits until the request is accepted.
        read_only: dm.request,
        can_attach: !dm.request,
        reacts: if dm.request {
            Reacts::None
        } else {
            Reacts::Any
        },
        voice_limit: None,
        slowmode: 0,
        slowed: false,
        timed_out_until: None,
        category: match (dm.request, dm.spam) {
            (_, true) => SPAM,
            (true, false) => REQUESTS,
            _ => "",
        }
        .into(),
        category_id: None,
        request: dm.request,
        person: dm.person.clone(),
        people: in_voice(snapshot, &dm.id),
        call_region: dm.call_region.clone(),
        ringing: dm
            .ringing
            .iter()
            .filter(|person| person.user_id != me)
            .map(voice_person)
            .collect(),
        incoming: dm.ringing.iter().any(|person| person.user_id == me),
        recipients: dm.members.clone(),
        avatar: dm.avatar.clone(),
        named: dm.named,
        group_avatars: dm.group_avatars.as_ref().map(|pair| {
            pair.clone().map(|member| chat::GroupAvatar {
                id: member.id,
                name: member.name,
                avatar: member.avatar,
            })
        }),
        decoration: dm.decoration.clone(),
        nameplate: dm.nameplate.clone().map(|plate| Arc::new(plate.into())),
        style: dm.style.map(|style| Arc::new(style.into())),
        upload_limit: yapfast_discord::api::upload_limit(premium, None),
        presence: dm.presence.map(presence),
        activity: dm.activity.clone(),
        activities: dm.activities.clone(),
        parent: None,
        forum: false,
        mark: Default::default(),
        unlisted: false,
        tag: server_tag(dm.tag.clone()),
        official: dm.official,
        empty: dm.empty,
        preview: dm.preview.as_ref().map(|preview| {
            Box::new(chat::RequestPreview {
                text: match (preview.text.trim(), preview.files) {
                    ("", 0) => String::new(),
                    ("", 1) => "Sent a file".into(),
                    ("", files) => format!("Sent {files} files"),
                    (text, _) => one_line(&chat::notification_text(text)),
                },
                at: yapfast_discord::message::snowflake_ms(&preview.id),
            })
        }),
        voice_started: None,
    }
}

/// A server's channels to list, in Discord's order, and the server.
#[cfg(feature = "discord")]
fn server_rooms(
    snapshot: &Snapshot,
    server: &MarkedServer,
    show_hidden: bool,
    premium: u8,
) -> (Vec<ChatRoom>, ChatServer) {
    let me = snapshot.user_id.as_deref().unwrap_or_default();
    let text = server.text_channels().map(|channel| (false, channel));
    let voice = server.voice_channels().map(|channel| (true, channel));
    let mut listed: Vec<_> = text
        .chain(voice)
        .filter(|(_, channel)| show_hidden || channel.marks.access != Access::Hidden)
        .collect();
    let mut rooms = Vec::with_capacity(listed.len());
    listed.sort_by_cached_key(|(voice, channel)| {
        (
            server.category_order(channel),
            *voice,
            channel.position,
            channel.id.clone(),
        )
    });
    // Threads list under their channels, as in Discord's client: those this
    // account is in that are still active, while they're new enough, unread
    // and not muted, or mention it; and those on screen.
    let mut threads: std::collections::HashMap<&str, Vec<MarkedChannel<'_>>> =
        std::collections::HashMap::new();
    for thread in server.threads() {
        let Some(details) = thread.thread.as_deref() else {
            continue;
        };
        let shown = thread_shown(snapshot, thread, details);
        if (shown || favorite_thread(snapshot, &thread.id))
            && thread.marks.access != Access::Hidden
            && let Some(parent) = thread.channel.parent.as_deref()
        {
            threads.entry(parent).or_default().push(thread);
        }
    }
    // Pinned channels list above the rest, as Discord's client lists them:
    // by their own position, voice channels after text ones.
    let mut pinned: Vec<_> = listed
        .iter()
        .filter(|(_, channel)| server.marks.notifications.of(&channel.id).pinned())
        .map(|&(voice, channel)| (voice, channel.position, &channel.channel.id))
        .collect();
    pinned.sort_unstable();
    let pinned = pinned
        .into_iter()
        .map(|(_, _, channel)| room_id(&server.id, channel))
        .collect();
    // With Show All Channels off, the list leaves out channels this account
    // doesn't follow directly or through their category, as Discord's
    // client does; pinned ones show above the rest all the same, and voice
    // ones left out list after the categories, as Discord's client lists
    // them.
    let follows_only = server.follows_only();
    let unlisted = |channel: &yapfast_discord::ready::Channel| {
        follows_only
            && !server.marks.notifications.of(&channel.id).pinned()
            && !server
                .marks
                .notifications
                .follows(&channel.id, channel.parent.as_deref())
    };
    let mut channels = Vec::new();
    // A category's channels come together, and share its room id.
    let mut shared: Option<(&str, Arc<str>)> = None;
    for (voice, MarkedChannel { channel, marks }) in listed {
        let id = room_id(&server.id, &channel.id);
        let category = server.category(channel);
        let category_id = category
            .and(channel.parent.as_deref())
            .map(|parent| match &shared {
                Some((known, id)) if *known == parent => id.clone(),
                _ => shared
                    .insert((parent, room_id(&server.id, parent).into()))
                    .1
                    .clone(),
            });
        let category = category
            .map(|category| category.name.clone())
            .unwrap_or_default();
        rooms.push(if voice {
            ChatRoom {
                id: id.clone(),
                network: Network::Discord,
                capabilities: Network::Discord.capabilities(),
                name: channel.name.clone(),
                direct: false,
                voice: true,
                // Its chat isn't end-to-end encrypted, as no Discord
                // channel's is; its calls are, as `call_encrypted` says.
                encrypted: false,
                members: snapshot
                    .voice
                    .get(&channel.id)
                    .map_or(0, |members| members.len() as u64),
                unread: u64::from(marks.unread),
                mentions: marks.mentions,
                mention_kinds: marks.mention_kinds().into(),
                muted: marks.muted,
                last_read: read_item(marks.last_read),
                locked: marks.access == Access::Hidden,
                join_locked: marks.access != Access::Join,
                read_only: !server.may_send(channel, me, &server.marks.roles),
                can_attach: server.may_attach(channel, me, &server.marks.roles),
                reacts: reacts(server, channel, me),
                voice_limit: channel.voice_limit,
                slowmode: channel.slowmode,
                slowed: server.slowed(channel, me, &server.marks.roles),
                timed_out_until: server.my_timeout.as_ref().map(|timeout| timeout.until),
                category,
                category_id,
                request: false,
                person: None,
                people: in_voice(snapshot, &channel.id),
                voice_started: voice_started(snapshot, &channel.id),
                ringing: vec![],
                recipients: Vec::new(),
                call_region: None,
                incoming: false,
                avatar: None,
                group_avatars: None,
                named: false,
                decoration: None,
                nameplate: None,
                style: None,
                presence: None,
                activity: None,
                activities: Default::default(),
                upload_limit: yapfast_discord::api::upload_limit(
                    premium,
                    Some(server.premium_tier),
                ),
                parent: None,
                forum: false,
                mark: mark(server, channel),
                unlisted: unlisted(channel),
                tag: None,
                official: false,
                empty: false,
                preview: None,
            }
        } else {
            ChatRoom {
                id: id.clone(),
                network: Network::Discord,
                capabilities: Network::Discord.capabilities(),
                name: channel.name.clone(),
                direct: false,
                voice: false,
                // Discord messages aren't end-to-end encrypted.
                encrypted: false,
                // Known for the channel whose member list is on screen.
                members: snapshot
                    .listed
                    .as_ref()
                    .filter(|(listed, _)| *listed == channel.id)
                    .map_or(0, |(_, count)| *count),
                unread: u64::from(marks.unread),
                mentions: marks.mentions,
                mention_kinds: marks.mention_kinds().into(),
                // Muted itself or through its category.
                muted: marks.muted,
                last_read: read_item(marks.last_read),
                locked: marks.access == Access::Hidden,
                voice_limit: None,
                join_locked: false,
                read_only: marks.access == Access::Locked,
                can_attach: server.may_attach(channel, me, &server.marks.roles),
                reacts: reacts(server, channel, me),
                slowmode: channel.slowmode,
                slowed: server.slowed(channel, me, &server.marks.roles),
                timed_out_until: server.my_timeout.as_ref().map(|timeout| timeout.until),
                category,
                category_id,
                request: false,
                person: None,
                people: vec![],
                ringing: vec![],
                recipients: Vec::new(),
                call_region: None,
                incoming: false,
                avatar: None,
                group_avatars: None,
                named: false,
                decoration: None,
                nameplate: None,
                style: None,
                presence: None,
                activity: None,
                activities: Default::default(),
                upload_limit: yapfast_discord::api::upload_limit(
                    premium,
                    Some(server.premium_tier),
                ),
                parent: None,
                forum: channel.forum.is_some(),
                mark: mark(server, channel),
                unlisted: unlisted(channel),
                tag: None,
                official: false,
                empty: false,
                preview: None,
                voice_started: None,
            }
        });
        channels.push(id);
        // Each thread's channel is the room listed before the first of them.
        let parent = rooms.len() - 1;
        for thread in threads.remove(channel.id.as_str()).into_iter().flatten() {
            let members = snapshot
                .listed
                .as_ref()
                .filter(|(listed, _)| rooms[parent].forum && *listed == thread.id)
                .map_or(0, |(_, count)| *count);
            let room = thread_room(server, thread, &rooms[parent], me, premium, members);
            let details = thread.thread.as_deref().expect("a listed thread");
            if thread_shown(snapshot, thread, details) {
                channels.push(room.id.clone());
            }
            rooms.push(room);
        }
    }
    let server = ChatServer {
        id: server_id(&server.id),
        name: server.name.clone(),
        channels,
        discord: true,
        muted: server.marks.muted,
        unavailable: server.unavailable,
        icon: server.icon.clone(),
        tag: server_tag(server.tag.clone()),
        // Index::update sets it, since a folder changes without its servers.
        folder: None,
        hide_muted: server.marks.notifications.hide_muted_channels,
        community: server.community,
        onboarding: server.onboarding,
        onboarding_needed: server.marks.onboarding_needed,
        pending_verification: server.marks.pending,
        afk_channel: server
            .afk_channel
            .as_deref()
            .map(|channel| room_id(&server.id, channel)),
        pinned,
        banner: server.banner.clone(),
        verified: server.verified,
        // Only those who may Manage Server hear of it, as in Discord's
        // client (its module 347951). The permissions are worked out only
        // for a server whose invites are paused.
        invites_paused_until: server
            .invites_paused(crate::clock::now_ms() / 1000)
            .filter(|_| {
                server.server_permissions(me, &server.marks.roles)
                    & yapfast_discord::ready::permission::MANAGE_GUILD
                    != 0
            }),
        boosts: server.boost_bar.then_some(server.boosts),
        premium_tier: (server.premium_tier > 0).then_some(server.premium_tier),
        boost_count: server.boosts,
        events: server
            .events
            .iter()
            .map(|event| chat::ServerEvent {
                id: event.id.clone(),
                name: event.name.clone(),
                start: yapfast_discord::message::iso_ms(&event.start)
                    .map_or(0, |ms| i64::try_from(ms / 1000).unwrap_or(0)),
                location: event.location.clone(),
                active: event.status == 2,
                interested: event.interested,
            })
            .collect(),
    };
    (rooms, server)
}

/// What reacting `me` may do in a server's channel or thread, as Discord's
/// client decides apart from sending: nothing while timed out, unless the
/// owner or an administrator, without Read Message History, or in an archived
/// thread that's locked or that `me` couldn't open again by sending in it;
/// any reaction with Add Reactions; and else only adding to those already
/// there.
#[cfg(feature = "discord")]
fn reacts(server: &MarkedServer, channel: &yapfast_discord::ready::Channel, me: &str) -> Reacts {
    use yapfast_discord::ready::permission::{
        ADD_REACTIONS, ALL, READ_MESSAGE_HISTORY, SEND_MESSAGES, SEND_MESSAGES_IN_THREADS,
    };
    // Without the server's roles, only the timeout is known.
    let permissions = if server.roles.is_empty() {
        ADD_REACTIONS | READ_MESSAGE_HISTORY | SEND_MESSAGES | SEND_MESSAGES_IN_THREADS
    } else {
        server.channel_permissions(channel, me, &server.marks.roles)
    };
    let reopens = SEND_MESSAGES | SEND_MESSAGES_IN_THREADS;
    let shut = channel.thread.as_ref().is_some_and(|thread| {
        thread.archived && (thread.locked || permissions & reopens != reopens)
    });
    if server.my_timeout.is_some() && permissions != ALL
        || shut
        || permissions & READ_MESSAGE_HISTORY == 0
    {
        Reacts::None
    } else if permissions & ADD_REACTIONS != 0 {
        Reacts::Any
    } else {
        Reacts::Existing
    }
}

/// What a server channel's icon shows besides, as Discord's client marks
/// it: the rules channel above all, then its kind, and whether @everyone is
/// kept out of it or it's age-restricted.
#[cfg(feature = "discord")]
fn mark(server: &MarkedServer, channel: &yapfast_discord::ready::Channel) -> chat::ChannelMark {
    use chat::MarkKind;
    chat::ChannelMark {
        kind: if server.rules_channel.as_deref() == Some(channel.id.as_str()) {
            MarkKind::Rules
        } else if channel.announcement {
            MarkKind::Announcement
        } else if channel.media {
            MarkKind::Media
        } else if channel.stage {
            MarkKind::Stage
        } else {
            MarkKind::Plain
        },
        private: server.private(channel),
        age_restricted: channel.nsfw,
    }
}

#[cfg(feature = "discord")]
fn favorite_thread(snapshot: &Snapshot, id: &str) -> bool {
    !snapshot.favorites.entries.is_empty()
        && id.parse().is_ok_and(|id| snapshot.favorites.contains(id))
}

#[cfg(feature = "discord")]
fn thread_shown(
    snapshot: &Snapshot,
    thread: MarkedChannel<'_>,
    details: &yapfast_discord::ready::Thread,
) -> bool {
    let marks = thread.marks;
    let relevant = !marks.quiet || marks.unread && !marks.muted || marks.mentions > 0;
    details.joined && !details.archived && relevant || snapshot.viewing.contains(&thread.id)
}

/// A thread as it lists under `parent`, its channel's room.
#[cfg(feature = "discord")]
fn thread_room(
    server: &MarkedServer,
    thread: MarkedChannel<'_>,
    parent: &ChatRoom,
    me: &str,
    premium: u8,
    members: u64,
) -> ChatRoom {
    ChatRoom {
        id: room_id(&server.id, &thread.id),
        network: Network::Discord,
        capabilities: Network::Discord.capabilities(),
        name: thread.name.clone(),
        direct: false,
        voice: false,
        encrypted: false,
        members,
        unread: u64::from(thread.marks.unread),
        mentions: thread.marks.mentions,
        mention_kinds: thread.marks.mention_kinds().into(),
        muted: thread.marks.muted,
        last_read: read_item(thread.marks.last_read),
        locked: false,
        join_locked: false,
        // Locked, or this account may not write in threads here.
        read_only: thread.marks.access == Access::Locked,
        can_attach: server.may_attach(&thread, me, &server.marks.roles),
        reacts: reacts(server, &thread, me),
        voice_limit: None,
        slowmode: thread.slowmode,
        slowed: server.slowed(&thread, me, &server.marks.roles),
        timed_out_until: server.my_timeout.as_ref().map(|timeout| timeout.until),
        category: parent.category.clone(),
        category_id: parent.category_id.clone(),
        request: false,
        person: None,
        people: vec![],
        ringing: vec![],
        recipients: Vec::new(),
        call_region: None,
        incoming: false,
        avatar: None,
        group_avatars: None,
        named: false,
        decoration: None,
        nameplate: None,
        style: None,
        presence: None,
        activity: None,
        activities: Default::default(),
        upload_limit: yapfast_discord::api::upload_limit(premium, Some(server.premium_tier)),
        parent: Some(parent.id.clone()),
        forum: false,
        mark: Default::default(),
        unlisted: parent.unlisted,
        tag: None,
        official: false,
        empty: false,
        preview: None,
        voice_started: None,
    }
}

/// Downloads server icons and avatars, and reports each as [`Event::Picture`].
/// Dropping it cancels the downloads.
#[cfg(feature = "discord")]
pub(crate) struct Pictures {
    /// Counts the batches asked for, which take turns newest first.
    batches: u64,
    loads: Arc<PictureLoads>,
    prefetch: Arc<Prefetch>,
    prefetch_started: bool,
    tasks: JoinSet<()>,
}

/// Foreground and background share jobs by URL, as well as all their limits.
#[cfg(feature = "discord")]
struct PictureLoads {
    turns: Arc<Turns>,
    /// Both queues take the newest batch first, before reading any encoded
    /// bytes and before decoding them respectively.
    buffers: Arc<Turns>,
    decodes: Arc<Turns>,
    backoff: Mutex<Backoff>,
    pending: Arc<Mutex<HashMap<String, Waiting>>>,
    /// The pictures that failed for good, which aren't tried again: Discord
    /// said there is none, or what came doesn't decode. One that failed only
    /// while Discord or the network was down is tried again when asked for.
    failed: Mutex<HashSet<String>>,
}

/// A picture on its way: the batch it goes in, what calls it off, and where
/// to show it. A prefetch promoted to the foreground gains an event sender
/// and a newer batch without starting a second download.
#[cfg(feature = "discord")]
struct Waiting {
    batch: Arc<AtomicU64>,
    cancel: AbortHandle,
    events: Option<UnboundedSender<Event>>,
}

/// Only URLs are queued; a fixed number of workers owns the active jobs.
#[cfg(feature = "discord")]
#[derive(Default)]
struct Prefetch {
    queue: Mutex<PrefetchQueue>,
    ready: Notify,
}

#[cfg(feature = "discord")]
#[derive(Default)]
struct PrefetchQueue {
    urls: VecDeque<Arc<str>>,
    queued: HashSet<Arc<str>>,
}

/// Locks `mutex`, through a poisoning: what it guards stays whole.
#[cfg(feature = "discord")]
fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Turns to download, the newest batch asked for going first, in its own
/// order: rows scrolled past wait behind those on screen now, which go top
/// to bottom.
#[cfg(feature = "discord")]
struct Turns {
    state: Mutex<TurnState>,
}

#[cfg(feature = "discord")]
struct TurnState {
    free: usize,
    /// With their batch, which can move to a newer one while it waits, in
    /// the order they came.
    waiting: Vec<TurnWaiter>,
}

#[cfg(feature = "discord")]
struct TurnWaiter {
    /// A batch can be shared by several waits; cancellation names this wait
    /// alone, even if another for the same batch has since been registered.
    identity: Arc<()>,
    batch: Arc<AtomicU64>,
    ready: tokio::sync::oneshot::Sender<Turn>,
}

/// Removes a queued wait as soon as its future is cancelled.
#[cfg(feature = "discord")]
struct QueuedTurn {
    turns: Arc<Turns>,
    identity: Arc<()>,
}

#[cfg(feature = "discord")]
impl Drop for QueuedTurn {
    fn drop(&mut self) {
        self.turns
            .state()
            .waiting
            .retain(|wait| !Arc::ptr_eq(&wait.identity, &self.identity));
    }
}

/// A turn to download, passed on to the newest waiting when dropped.
/// An undelivered handoff can be disarmed without forgetting its Arc or
/// recursively returning the turn while its scheduler is locked.
#[cfg(feature = "discord")]
struct Turn(Option<Arc<Turns>>);

#[cfg(feature = "discord")]
impl Turns {
    fn new(turns: usize) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(TurnState {
                free: turns,
                waiting: Vec::new(),
            }),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, TurnState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    async fn take(self: &Arc<Self>, batch: &Arc<AtomicU64>) -> Option<Turn> {
        let (queued, waiting) = {
            let mut state = self.state();
            if state.free > 0 {
                state.free -= 1;
                return Some(Turn(Some(self.clone())));
            }
            let (ready, waiting) = tokio::sync::oneshot::channel();
            let identity = Arc::new(());
            state.waiting.push(TurnWaiter {
                identity: identity.clone(),
                batch: batch.clone(),
                ready,
            });
            (
                QueuedTurn {
                    turns: self.clone(),
                    identity,
                },
                waiting,
            )
        };
        // Keep the registration across the await, including cancellation.
        // If a granted turn has not yet been read, dropping the receiver
        // returns it after this registration releases the state lock.
        let turn = waiting.await.ok();
        drop(queued);
        turn
    }
}

#[cfg(feature = "discord")]
impl Drop for Turn {
    fn drop(&mut self) {
        let Some(turns) = self.0.take() else { return };
        let mut state = turns.state();
        let batch = |waiting: &TurnWaiter| waiting.batch.load(Ordering::Relaxed);
        while let Some(newest) = state.waiting.iter().map(batch).max() {
            let next = state
                .waiting
                .iter()
                .position(|waiting| batch(waiting) == newest)
                .expect("the newest batch waits");
            let waiting = state.waiting.remove(next);
            match waiting.ready.send(Turn(Some(turns.clone()))) {
                Ok(()) => return,
                // Cancellation raced the handoff. This drop still owns the
                // turn: disarm the undelivered copy, releasing its Arc, and
                // try the next wait without re-locking the scheduler.
                Err(mut turn) => {
                    drop(turn.0.take());
                }
            }
        }
        state.free += 1;
    }
}

/// When pictures may next be downloaded, shared by every download. Each
/// failure that may pass doubles the wait, from [`FIRST_WAIT`] to
/// [`LAST_WAIT`], and a download that works ends it, so a CDN in trouble
/// hears from Yapfast rarely rather than once per picture.
#[cfg(feature = "discord")]
#[derive(Debug, Default)]
struct Backoff {
    wait: Duration,
    until: Option<Instant>,
}

#[cfg(feature = "discord")]
impl Backoff {
    /// When downloads may go again, if not yet at `now`.
    fn until(&self, now: Instant) -> Option<Instant> {
        self.until.filter(|until| *until > now)
    }

    /// A download begun at `started` failed at `now`, and may work later.
    /// One begun before the wait it would set, alongside the download that
    /// set it, leaves the wait as it is.
    fn failed(&mut self, started: Instant, now: Instant) {
        if self.until.is_some_and(|until| until > started) {
            return;
        }
        self.wait = (self.wait * 2).clamp(FIRST_WAIT, LAST_WAIT);
        // Spread, so Yapfasts that failed together don't come back together.
        self.until = Some(now + self.wait.mul_f64(rand::random_range(0.5..1.0)));
    }

    fn succeeded(&mut self) {
        *self = Self::default();
    }
}

#[cfg(feature = "discord")]
impl Pictures {
    pub(crate) fn new() -> Self {
        Self {
            batches: 0,
            loads: PictureLoads::new(),
            prefetch: Arc::default(),
            prefetch_started: false,
            tasks: JoinSet::new(),
        }
    }

    /// Fills the disk cache using a fixed worker pool and a deduplicated URL
    /// queue, without decoding or retaining pictures. Its batch goes behind
    /// everything shown. A foreground request promotes the same active job
    /// rather than downloading that URL twice.
    pub(crate) fn prefetch(&mut self, discord: &Discord, urls: Vec<String>) {
        while self.tasks.try_join_next().is_some() {}
        self.prefetch.enqueue(&self.loads, urls);
        self.start_prefetch(discord);
    }

    /// Cancellation can leave a foreground emoji to warm in the background
    /// even before an explicit prefetch call arrives.
    fn start_prefetch(&mut self, discord: &Discord) {
        if !self.prefetch_started {
            self.prefetch_started = true;
            for _ in 0..PREFETCH_WORKERS {
                let (discord, loads, prefetch) =
                    (discord.clone(), self.loads.clone(), self.prefetch.clone());
                self.tasks.spawn(async move {
                    prefetch.run(&discord, &loads).await;
                });
            }
        }
    }

    /// Shows `urls`: those kept on disk at once, the rest as they download,
    /// a few at a time, the newest batch asked for first, each in the order
    /// given. One already on its way moves into this batch rather than going
    /// twice, so what a picker shows now goes ahead of what it asked for as it
    /// scrolled past. A picture whose download may work later is tried again,
    /// after a wait every download keeps to; one that fails for good is logged
    /// and left out, and its initial shows instead.
    pub(crate) fn fetch(
        &mut self,
        discord: &Discord,
        urls: Vec<String>,
        events: &UnboundedSender<Event>,
    ) {
        while self.tasks.try_join_next().is_some() {}
        self.batches += 1;
        for url in urls {
            if url.contains("/emojis/") {
                self.start_prefetch(discord);
            }
            let Some((pending, registration)) =
                self.loads.register(url, self.batches, Some(events.clone()))
            else {
                continue;
            };
            let (discord, loads) = (discord.clone(), self.loads.clone());
            // The registration is captured before the task's first poll, so
            // even an immediate abort removes it from the pending map.
            self.tasks.spawn(async move {
                let _ = Abortable::new(loads.fetch(&discord, pending), registration).await;
            });
        }
    }

    /// Calls off foreground jobs for `urls`, including promoted prefetches.
    /// Emoji still warm the disk cache through the bounded background queue;
    /// an already cache-only job stays there, even on duplicate cancellation.
    /// A blocking decode finishes with its slots held but its result discarded.
    pub(crate) fn cancel(&mut self, urls: &[String]) {
        // A finished job keeps its place in the set until one is reaped, and
        // the next fetch may be long after a close: reap here, so what the
        // picker's burst ran keeps nothing once it has.
        while self.tasks.try_join_next().is_some() {}
        for url in urls {
            let waiting = {
                let mut pending = locked(&self.loads.pending);
                if pending
                    .get(url)
                    .is_some_and(|waiting| waiting.events.is_some())
                {
                    pending.remove(url)
                } else {
                    None
                }
            };
            if let Some(waiting) = waiting {
                waiting.cancel.abort();
                if url.contains("/emojis/") {
                    // Release pending before enqueue: the queue takes its lock
                    // first. The old Pending can only remove its own identity,
                    // not a worker or foreground replacement for the same URL.
                    self.prefetch.enqueue(&self.loads, vec![url.clone()]);
                }
            }
        }
    }
}

#[cfg(feature = "discord")]
impl PictureLoads {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            turns: Turns::new(PARALLEL_DOWNLOADS),
            buffers: Turns::new(PARALLEL_BUFFERS),
            decodes: Turns::new(PARALLEL_DECODES),
            backoff: Mutex::default(),
            pending: Arc::default(),
            failed: Mutex::default(),
        })
    }

    /// Registers a single job or promotes the one already doing this URL.
    /// Its guard is made before spawning, not inside the spawned future.
    fn register(
        &self,
        url: String,
        batch: u64,
        events: Option<UnboundedSender<Event>>,
    ) -> Option<(Pending, AbortRegistration)> {
        let mut pending = locked(&self.pending);
        if let Some(waiting) = pending.get_mut(&url) {
            if events.is_some() {
                waiting.batch.store(batch, Ordering::Relaxed);
                waiting.events = events;
            }
            return None;
        }
        if locked(&self.failed).contains(&url) {
            return None;
        }
        let batch = Arc::new(AtomicU64::new(batch));
        let (cancel, registration) = AbortHandle::new_pair();
        pending.insert(
            url.clone(),
            Waiting {
                batch: batch.clone(),
                cancel,
                events,
            },
        );
        Some((
            Pending {
                url,
                batch,
                pending: self.pending.clone(),
            },
            registration,
        ))
    }

    async fn fetch(&self, discord: &Discord, pending: Pending) {
        // Bound encoded data before reading the disk cache, and before
        // decoding what came, so the disk isn't read far ahead of the four
        // decoders. A picture the disk doesn't hold lets its turn go while it
        // downloads, which has turns of its own: downloads waiting out a
        // backoff held every turn, and kept the pictures the disk has from
        // showing until the network came back.
        let Some(reading) = self.buffers.take(&pending.batch).await else {
            return;
        };
        let url = pending.url.clone();
        let cached = tokio::task::spawn_blocking(move || Encoded::cached(&url))
            .await
            .ok()
            .flatten();
        let (data, buffer) = match cached {
            Some(kept) => (kept, Some(reading)),
            None => {
                drop(reading);
                match download(
                    discord,
                    &pending.url,
                    &self.turns,
                    &pending.batch,
                    &self.backoff,
                )
                .await
                {
                    Ok(data) => (Encoded::Bytes(data), None),
                    Err(for_good) => {
                        // Cache-only failures must not blacklist a picture
                        // before the foreground has ever tried to show it.
                        if for_good && pending.events().is_some() {
                            locked(&self.failed).insert(pending.url.clone());
                        }
                        return;
                    }
                }
            }
        };
        if pending.events().is_none() {
            return;
        }
        let buffer = match buffer {
            Some(buffer) => buffer,
            None => match self.buffers.take(&pending.batch).await {
                Some(buffer) => buffer,
                None => return,
            },
        };
        let (width, height) = if pending.url.ends_with(chat::VIEW_AVATAR) {
            (chat::VIEW_AVATAR_SIDE, chat::VIEW_AVATAR_SIDE)
        } else if pending.url.contains("/banners/") {
            BANNER_SIZE
        } else if pending.url.ends_with(chat::EFFECT_PICTURE) {
            EFFECT_SIZE
        } else if is_frame_layer(&pending.url) {
            FRAME_SIZE
        } else if pending.url.contains("/collectibles-shop/") {
            COLLECTIBLE_SIZE
        } else if pending.url.contains("/badge-icons/") {
            (BADGE_SIZE, BADGE_SIZE)
        } else {
            (chat::ICON_SIDE, chat::ICON_SIDE)
        };
        let Some(decoding) = self.decodes.take(&pending.batch).await else {
            return;
        };
        let address = pending.url.clone();
        let decoded = tokio::task::spawn_blocking(move || {
            // Blocking work cannot be stopped by aborting the async task.
            // Keep both bounds in force until that work actually finishes.
            let (_buffer, _decoding) = (buffer, decoding);
            let picture = if yapfast_discord::ready::is_asset_svg(&address) {
                chat::decode_svg(data.bytes(), width, height)
            } else if (width, height) == (chat::ICON_SIDE, chat::ICON_SIDE)
                && let Encoded::Bytes(bytes) = data
            {
                chat::decode_icon(bytes)
            } else {
                chat::decode_picture(data.bytes(), width, height)
            };
            picture.map(|picture| read_kept(&address, picture))
        })
        .await;
        match decoded {
            Ok(Some(picture)) => pending.show(picture),
            _ => {
                tracing::debug!(width, height, "picture decode failed");
                locked(&self.failed).insert(pending.url.clone());
            }
        }
    }
}

#[cfg(feature = "discord")]
impl Prefetch {
    fn enqueue(&self, loads: &PictureLoads, urls: Vec<String>) {
        {
            // Queue before pending is the only nested lock order here and
            // in `next`; foreground jobs never need the queue lock.
            let mut queue = locked(&self.queue);
            let pending = locked(&loads.pending);
            let failed = locked(&loads.failed);
            for url in urls {
                if !pending.contains_key(&url) && !failed.contains(&url) {
                    // The queue and its membership set share the URL bytes.
                    let url: Arc<str> = url.into();
                    if queue.queued.insert(url.clone()) {
                        queue.urls.push_back(url);
                    }
                }
            }
        }
        self.ready.notify_waiters();
    }

    fn next(&self, loads: &PictureLoads) -> Option<(Pending, AbortRegistration)> {
        let mut queue = locked(&self.queue);
        while let Some(url) = queue.urls.pop_front() {
            queue.queued.remove(&url);
            // Register while still holding the queue lock: overlapping
            // prefetch calls cannot slip this URL between the two maps.
            if let Some(job) = loads.register(url.to_string(), 0, None) {
                return Some(job);
            }
        }
        None
    }

    async fn run(&self, discord: &Discord, loads: &PictureLoads) {
        loop {
            let ready = self.ready.notified();
            tokio::pin!(ready);
            // Register the wake before checking the queue, so an enqueue
            // between that check and the await cannot strand work.
            ready.as_mut().enable();
            if let Some((pending, registration)) = self.next(loads) {
                let _ = Abortable::new(loads.fetch(discord, pending), registration).await;
            } else {
                ready.await;
            }
        }
    }
}

/// A picture on its way, which [`PictureLoads::pending`] lists until it ends.
#[cfg(feature = "discord")]
struct Pending {
    url: String,
    /// Its own batch, so it ends its own wait rather than a later one for
    /// the same picture, asked for after this one was called off.
    batch: Arc<AtomicU64>,
    pending: Arc<Mutex<HashMap<String, Waiting>>>,
}

#[cfg(feature = "discord")]
impl Pending {
    /// Finishes a cache-only job atomically with checking for promotion.
    /// A foreground request arriving afterwards creates a new cache read;
    /// one arriving before this check uses the bytes already in hand.
    fn events(&self) -> Option<UnboundedSender<Event>> {
        let mut pending = locked(&self.pending);
        let waiting = pending.get(&self.url)?;
        if !Arc::ptr_eq(&waiting.batch, &self.batch) {
            return None;
        }
        let events = waiting.events.clone();
        if events.is_none() {
            pending.remove(&self.url);
        }
        events
    }

    /// Cancellation and replacement may happen while a blocking decode runs.
    /// Keep the identity check and send under the same lock as cancellation.
    fn show(&self, picture: chat::Picture) {
        let pending = locked(&self.pending);
        if let Some(waiting) = pending.get(&self.url)
            && Arc::ptr_eq(&waiting.batch, &self.batch)
            && let Some(events) = &waiting.events
        {
            let _ = events.send(Event::Picture {
                url: self.url.clone(),
                picture: Arc::new(picture),
            });
        }
    }
}

#[cfg(feature = "discord")]
impl Drop for Pending {
    fn drop(&mut self) {
        let mut pending = locked(&self.pending);
        if pending
            .get(&self.url)
            .is_some_and(|waiting| Arc::ptr_eq(&waiting.batch, &self.batch))
        {
            pending.remove(&self.url);
        }
    }
}

/// Waits out the shared backoff without holding a network turn. A request
/// may have queued before another download failed, so it must check again
/// after getting its turn, not just before joining the queue.
#[cfg(feature = "discord")]
async fn download_turn(
    turns: &Arc<Turns>,
    batch: &Arc<AtomicU64>,
    backoff: &Mutex<Backoff>,
) -> Option<Turn> {
    loop {
        let until = locked(backoff).until(Instant::now());
        if let Some(until) = until {
            tokio::time::sleep_until(until.into()).await;
            continue;
        }
        let turn = turns.take(batch).await?;
        let until = locked(backoff).until(Instant::now());
        if let Some(until) = until {
            drop(turn);
            tokio::time::sleep_until(until.into()).await;
        } else {
            return Some(turn);
        }
    }
}

/// Downloads a picture in its turn, trying again after the wait every
/// download keeps to while it may work later. The turn is held only while
/// downloading. A failure says whether it was for good, as an answer that
/// there is no such picture is, rather than one that may work later or a
/// download called off.
#[cfg(feature = "discord")]
async fn download(
    discord: &Discord,
    url: &str,
    turns: &Arc<Turns>,
    batch: &Arc<AtomicU64>,
    backoff: &Mutex<Backoff>,
) -> Result<Vec<u8>, bool> {
    let mut tries = 0;
    loop {
        let turn = download_turn(turns, batch, backoff).await.ok_or(false)?;
        tries += 1;
        let started = Instant::now();
        let result = discord.download_now(url, MAX_PICTURE_BYTES).await;
        match result {
            Ok(data) => {
                locked(backoff).succeeded();
                return Ok(data);
            }
            Err(error) => {
                let retryable = yapfast_discord::api::may_work_later(&error);
                if retryable {
                    // Publish the wait before handing the turn to a queued
                    // request, including when this URL used its last try.
                    locked(backoff).failed(started, Instant::now());
                }
                if retryable && tries < PICTURE_TRIES {
                    tracing::trace!(failure = ?yapfast_discord::api::request_failure(&error), attempt = tries, "retrying picture download");
                } else {
                    tracing::debug!(failure = ?yapfast_discord::api::request_failure(&error), attempts = tries, "picture download failed");
                    return Err(!retryable);
                }
            }
        }
        drop(turn);
    }
}

#[cfg(all(test, feature = "discord"))]
mod tests {
    use yapfast_discord::{
        marked::ServerMarks,
        ready::{Channel, Server},
    };

    use super::*;

    #[test]
    fn a_frames_layers_decode_larger_than_a_decorations_still() {
        let cdn = "https://cdn.discordapp.com/media/v1/collectibles-shop";
        assert!(is_frame_layer(&format!("{cdn}/9/a/static")));
        assert!(!is_frame_layer(&format!("{cdn}/9/static")));
        assert!(!is_frame_layer(
            "https://cdn.discordapp.com/banners/1/a.png"
        ));
    }

    #[tokio::test]
    async fn cancelled_turn_waits_are_removed_independently_in_the_same_batch() {
        let turns = Turns::new(1);
        let batch = Arc::new(AtomicU64::new(1));
        let held = turns.take(&batch).await.unwrap();
        let mut first = Box::pin(turns.take(&batch));
        let mut second = Box::pin(turns.take(&batch));
        assert!(futures_util::poll!(&mut first).is_pending());
        assert!(futures_util::poll!(&mut second).is_pending());
        assert_eq!(turns.state().waiting.len(), 2);

        drop(first);
        assert_eq!(
            turns.state().waiting.len(),
            1,
            "cancellation removes its wait now"
        );
        let mut replacement = Box::pin(turns.take(&batch));
        assert!(futures_util::poll!(&mut replacement).is_pending());
        drop(second);
        assert_eq!(
            turns.state().waiting.len(),
            1,
            "the new wait has its own identity"
        );

        drop(held);
        drop(replacement.await.unwrap());
        assert!(turns.state().waiting.is_empty());
        assert_eq!(turns.state().free, 1);
        assert_eq!(Arc::strong_count(&turns), 1);
    }

    #[tokio::test]
    async fn cancelling_an_unread_granted_turn_returns_it() {
        let turns = Turns::new(1);
        let batch = Arc::new(AtomicU64::new(1));
        let held = turns.take(&batch).await.unwrap();
        let mut waiting = Box::pin(turns.take(&batch));
        assert!(futures_util::poll!(&mut waiting).is_pending());
        drop(held);
        assert!(
            turns.state().waiting.is_empty(),
            "the receiver now owns the turn"
        );
        assert_eq!(turns.state().free, 0);

        drop(waiting);
        assert_eq!(turns.state().free, 1);
        drop(turns.take(&batch).await.unwrap());
        assert_eq!(Arc::strong_count(&turns), 1);
    }

    #[tokio::test]
    async fn failed_turn_handoffs_do_not_leak_the_scheduler() {
        let turns = Turns::new(1);
        let batch = Arc::new(AtomicU64::new(1));
        let held = turns.take(&batch).await.unwrap();
        // Model cancellation racing a handoff, after the sender was chosen
        // but before it can deliver. Normal cancellations remove themselves.
        for _ in 0..256 {
            let (ready, receiver) = tokio::sync::oneshot::channel();
            drop(receiver);
            turns.state().waiting.push(TurnWaiter {
                identity: Arc::new(()),
                batch: batch.clone(),
                ready,
            });
        }
        let mut live = Box::pin(turns.take(&batch));
        assert!(futures_util::poll!(&mut live).is_pending());
        drop(held);
        drop(live.await.unwrap());
        assert!(turns.state().waiting.is_empty());
        assert_eq!(turns.state().free, 1);
        assert_eq!(Arc::strong_count(&turns), 1, "no forgotten handoff Arcs");
        let weak = Arc::downgrade(&turns);
        drop(turns);
        assert!(weak.upgrade().is_none(), "the scheduler can be destroyed");
    }

    #[tokio::test]
    async fn queued_downloads_recheck_backoff_without_holding_a_turn_asleep() {
        let turns = Turns::new(1);
        let batch = Arc::new(AtomicU64::new(1));
        let backoff = Mutex::new(Backoff::default());
        let held = turns.take(&batch).await.unwrap();
        let mut downloading = Box::pin(download_turn(&turns, &batch, &backoff));
        assert!(futures_util::poll!(&mut downloading).is_pending());
        assert_eq!(turns.state().waiting.len(), 1);

        // A sibling fails after this request already passed its first check.
        locked(&backoff).until = Some(Instant::now() + Duration::from_secs(3600));
        drop(held);
        assert!(futures_util::poll!(&mut downloading).is_pending());
        assert!(turns.state().waiting.is_empty());
        assert_eq!(
            turns.state().free,
            1,
            "sleeping must release the network slot"
        );
        drop(turns.take(&batch).await.unwrap());
        drop(downloading);
        assert_eq!(Arc::strong_count(&turns), 1);
    }

    #[test]
    fn dropping_an_unpolled_picture_job_removes_its_registration() {
        let loads = PictureLoads::new();
        let (pending, registration) = loads.register("picture".into(), 1, None).unwrap();
        let job = Abortable::new(
            async move {
                let _pending = pending;
                std::future::pending::<()>().await;
            },
            registration,
        );
        assert_eq!(locked(&loads.pending).len(), 1);
        drop(job);
        assert!(locked(&loads.pending).is_empty());
    }

    #[tokio::test]
    async fn cancelling_before_first_poll_does_not_remove_a_replacement_picture() {
        let mut pictures = Pictures::new();
        let url = "picture".to_owned();
        let (events, _receiver) = tokio::sync::mpsc::unbounded_channel();
        let (pending, registration) = pictures
            .loads
            .register(url.clone(), 1, Some(events.clone()))
            .unwrap();
        let old = Abortable::new(
            async move {
                let _pending = pending;
                panic!("a job cancelled before its first poll must not run");
            },
            registration,
        );
        pictures.cancel(std::slice::from_ref(&url));
        assert!(locked(&pictures.prefetch.queue).urls.is_empty());
        let (replacement, _registration) = pictures
            .loads
            .register(url.clone(), 2, Some(events))
            .unwrap();
        assert!(old.await.is_err());
        assert!(Arc::ptr_eq(
            &locked(&pictures.loads.pending)[&url].batch,
            &replacement.batch,
        ));
        drop(replacement);
        assert!(locked(&pictures.loads.pending).is_empty());
    }

    #[test]
    fn prefetch_deduplicates_queued_active_and_foreground_urls() {
        let loads = PictureLoads::new();
        let prefetch = Prefetch::default();
        let urls: Vec<_> = (0..1000).map(|n| format!("picture-{n}")).collect();
        prefetch.enqueue(&loads, urls.clone());
        prefetch.enqueue(&loads, urls.clone());
        assert_eq!(locked(&prefetch.queue).urls.len(), urls.len());
        assert!(
            locked(&loads.pending).is_empty(),
            "queued URLs are not tasks"
        );

        let mut active = Vec::new();
        for _ in 0..PREFETCH_WORKERS {
            active.push(prefetch.next(&loads).unwrap());
        }
        prefetch.enqueue(&loads, urls.clone());
        assert_eq!(locked(&loads.pending).len(), PREFETCH_WORKERS);
        assert_eq!(
            locked(&prefetch.queue).urls.len(),
            urls.len() - PREFETCH_WORKERS
        );
        assert!(
            active
                .iter()
                .all(|(job, _)| job.batch.load(Ordering::Relaxed) == 0)
        );

        let (events, _receiver) = tokio::sync::mpsc::unbounded_channel();
        // Foreground work takes over a queued URL before any worker gets it.
        let (foreground, _registration) = loads
            .register(urls[PREFETCH_WORKERS].clone(), 1, Some(events))
            .unwrap();
        let (next, _registration) = prefetch.next(&loads).unwrap();
        assert_eq!(next.url, urls[PREFETCH_WORKERS + 1]);
        assert_eq!(foreground.batch.load(Ordering::Relaxed), 1);
        drop((active, foreground, next));
        assert!(locked(&loads.pending).is_empty());
    }

    #[test]
    fn foreground_promotes_active_prefetch_without_a_second_job() {
        let loads = PictureLoads::new();
        let prefetch = Prefetch::default();
        let url = "picture".to_owned();
        prefetch.enqueue(&loads, vec![url.clone()]);
        let (active, _registration) = prefetch.next(&loads).unwrap();
        let (events, _receiver) = tokio::sync::mpsc::unbounded_channel();
        assert!(
            loads
                .register(url.clone(), 7, Some(events.clone()))
                .is_none()
        );
        assert_eq!(active.batch.load(Ordering::Relaxed), 7);
        assert_eq!(locked(&loads.pending).len(), 1);
        assert!(active.events().unwrap().same_channel(&events));

        // More background work must not demote or duplicate this job.
        prefetch.enqueue(&loads, vec![url.clone(), url.clone()]);
        assert!(prefetch.next(&loads).is_none());
        assert!(loads.register(url, 0, None).is_none());
        assert_eq!(active.batch.load(Ordering::Relaxed), 7);
        drop(active);
        assert!(locked(&loads.pending).is_empty());
    }

    #[tokio::test]
    async fn cancelled_promoted_prefetch_requeues_and_can_be_promoted_again() {
        let mut pictures = Pictures::new();
        let url = "https://cdn.discordapp.com/emojis/5.png?size=64".to_owned();
        pictures
            .prefetch
            .enqueue(&pictures.loads, vec![url.clone()]);
        let (obsolete, registration) = pictures.prefetch.next(&pictures.loads).unwrap();
        let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        assert!(
            pictures
                .loads
                .register(url.clone(), 7, Some(events.clone()))
                .is_none()
        );
        assert_eq!(obsolete.batch.load(Ordering::Relaxed), 7);

        pictures.cancel(&[url.clone(), url.clone()]);
        assert!(locked(&pictures.loads.pending).is_empty());
        assert_eq!(locked(&pictures.prefetch.queue).urls.len(), 1);
        assert_eq!(locked(&pictures.prefetch.queue).queued.len(), 1);
        let (warming, _registration) = pictures.prefetch.next(&pictures.loads).unwrap();
        assert_eq!(warming.batch.load(Ordering::Relaxed), 0);
        let warming_cancel = locked(&pictures.loads.pending)[&url].cancel.clone();

        // A repeated cancellation or prefetch intent cannot abort or duplicate
        // the cache-only replacement, even if a worker already picked it up.
        pictures.cancel(&[url.clone(), url.clone()]);
        pictures
            .prefetch
            .enqueue(&pictures.loads, vec![url.clone(), url.clone()]);
        assert!(!warming_cancel.is_aborted());
        assert!(pictures.prefetch.next(&pictures.loads).is_none());
        assert_eq!(locked(&pictures.loads.pending).len(), 1);
        assert!(
            pictures
                .loads
                .register(url.clone(), 8, Some(events.clone()))
                .is_none()
        );
        assert_eq!(warming.batch.load(Ordering::Relaxed), 8);
        assert!(warming.events().unwrap().same_channel(&events));

        // An old decoder or guard finishing after the new promotion must not
        // send an obsolete result or remove the replacement's registration.
        obsolete.show(chat::Picture::default());
        assert!(receiver.try_recv().is_err());
        assert!(obsolete.events().is_none());
        let old = Abortable::new(
            async move {
                let _pending = obsolete;
                panic!("the cancelled job must not run");
            },
            registration,
        );
        assert!(old.await.is_err());
        assert!(Arc::ptr_eq(
            &locked(&pictures.loads.pending)[&url].batch,
            &warming.batch,
        ));
        assert_eq!(locked(&pictures.loads.pending).len(), 1);
        warming.show(chat::Picture::default());
        assert!(
            matches!(receiver.try_recv(), Ok(Event::Picture { url: shown, .. }) if shown == url)
        );
        drop(warming);
        assert!(locked(&pictures.loads.pending).is_empty());
    }

    #[test]
    fn cancelled_foreground_requeues_prefetch_skipped_while_it_owned_the_url() {
        let mut pictures = Pictures::new();
        let url = "https://cdn.discordapp.com/emojis/6.png?size=64".to_owned();
        pictures
            .prefetch
            .enqueue(&pictures.loads, vec![url.clone()]);
        let (events, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let (obsolete, _registration) = pictures
            .loads
            .register(url.clone(), 1, Some(events))
            .unwrap();
        assert!(pictures.prefetch.next(&pictures.loads).is_none());
        assert!(locked(&pictures.prefetch.queue).urls.is_empty());
        assert!(locked(&pictures.prefetch.queue).queued.is_empty());
        pictures
            .prefetch
            .enqueue(&pictures.loads, vec![url.clone(), url.clone()]);
        assert!(locked(&pictures.prefetch.queue).urls.is_empty());

        pictures.cancel(&[url.clone(), url.clone()]);
        assert!(locked(&pictures.loads.pending).is_empty());
        assert_eq!(locked(&pictures.prefetch.queue).urls.len(), 1);
        let (warming, _registration) = pictures.prefetch.next(&pictures.loads).unwrap();
        assert_eq!(warming.batch.load(Ordering::Relaxed), 0);
        assert_eq!(locked(&pictures.loads.pending).len(), 1);
        obsolete.show(chat::Picture::default());
        assert!(receiver.try_recv().is_err());
        drop(obsolete);
        assert!(Arc::ptr_eq(
            &locked(&pictures.loads.pending)[&url].batch,
            &warming.batch,
        ));

        let warming_cancel = locked(&pictures.loads.pending)[&url].cancel.clone();
        pictures.cancel(&[url.clone(), url.clone()]);
        pictures
            .prefetch
            .enqueue(&pictures.loads, vec![url.clone(), url]);
        assert!(!warming_cancel.is_aborted());
        assert!(pictures.prefetch.next(&pictures.loads).is_none());
        assert_eq!(locked(&pictures.loads.pending).len(), 1);
        // A worker can finish cache-only: there is no foreground sender to
        // decode for, and completion removes this job rather than its intent
        // being silently lost when the queue first met the foreground job.
        warming.show(chat::Picture::default());
        assert!(receiver.try_recv().is_err());
        assert!(warming.events().is_none());
        drop(warming);
        assert!(locked(&pictures.loads.pending).is_empty());
        assert!(locked(&pictures.prefetch.queue).urls.is_empty());
    }

    #[test]
    fn foreground_arriving_as_prefetch_finishes_gets_a_new_cache_read() {
        let loads = PictureLoads::new();
        let url = "picture".to_owned();
        let (finished, _registration) = loads.register(url.clone(), 0, None).unwrap();
        assert!(finished.events().is_none());
        assert!(locked(&loads.pending).is_empty());

        let (events, _receiver) = tokio::sync::mpsc::unbounded_channel();
        let (foreground, _registration) = loads.register(url.clone(), 1, Some(events)).unwrap();
        drop(finished);
        assert!(Arc::ptr_eq(
            &locked(&loads.pending)[&url].batch,
            &foreground.batch
        ));
        assert!(
            foreground.events().is_some(),
            "foreground was not lost at completion"
        );
        drop(foreground);
        assert!(locked(&loads.pending).is_empty());
    }

    #[tokio::test]
    async fn encoded_buffer_budget_is_separate_from_download_and_decode_slots() {
        assert_eq!(PREFETCH_WORKERS, 8);
        assert_eq!(PARALLEL_BUFFERS, 12);
        let loads = PictureLoads::new();
        let batch = Arc::new(AtomicU64::new(1));
        let mut buffers = Vec::new();
        for _ in 0..PARALLEL_BUFFERS {
            buffers.push(loads.buffers.take(&batch).await.unwrap());
        }
        let mut queued = Box::pin(loads.buffers.take(&batch));
        assert!(futures_util::poll!(&mut queued).is_pending());
        assert_eq!(loads.turns.state().free, PARALLEL_DOWNLOADS);
        assert_eq!(loads.decodes.state().free, PARALLEL_DECODES);
        drop(buffers.pop());
        drop(queued.await.unwrap());
        drop(buffers);
        assert_eq!(loads.buffers.state().free, PARALLEL_BUFFERS);
    }

    #[tokio::test]
    async fn download_turns_go_to_the_newest_batch_in_its_order() {
        let turns = Turns::new(1);
        let held = turns
            .take(&Arc::new(AtomicU64::new(0)))
            .await
            .expect("one is free");
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut waits = Vec::new();
        // Two batches: the first of two pictures, the second of three.
        for (n, batch) in [(0, 1), (1, 1), (2, 2), (3, 2), (4, 2)] {
            let (taking, order) = (turns.clone(), order.clone());
            waits.push(tokio::spawn(async move {
                let turn = taking.take(&Arc::new(AtomicU64::new(batch))).await;
                order.lock().unwrap().push(n);
                drop(turn);
            }));
            while turns.state().waiting.len() <= n {
                tokio::task::yield_now().await;
            }
        }
        // One of the newer batch gives up waiting, as a download cancelled does.
        waits[3].abort();
        let _ = (&mut waits[3]).await;
        drop(held);
        for (n, wait) in waits.into_iter().enumerate() {
            if n != 3 {
                wait.await.unwrap();
            }
        }
        assert_eq!(
            *order.lock().unwrap(),
            [2, 4, 0, 1],
            "the newer batch first, each in its order, past the one gone"
        );
        assert_eq!(turns.state().free, 1, "the turn is back");
    }

    #[tokio::test]
    async fn a_wait_moved_to_a_newer_batch_goes_with_it() {
        let turns = Turns::new(1);
        let held = turns
            .take(&Arc::new(AtomicU64::new(0)))
            .await
            .expect("one is free");
        let order = Arc::new(Mutex::new(Vec::new()));
        let batches: Vec<_> = [1, 2, 2]
            .into_iter()
            .map(|batch| Arc::new(AtomicU64::new(batch)))
            .collect();
        let mut waits = Vec::new();
        for (n, batch) in batches.iter().enumerate() {
            let (taking, order, batch) = (turns.clone(), order.clone(), batch.clone());
            waits.push(tokio::spawn(async move {
                let turn = taking.take(&batch).await;
                order.lock().unwrap().push(n);
                drop(turn);
            }));
            while turns.state().waiting.len() <= n {
                tokio::task::yield_now().await;
            }
        }
        // The first, asked for again in a third batch, as a picker that
        // scrolled back to it asks.
        batches[0].store(3, Ordering::Relaxed);
        drop(held);
        for wait in waits {
            wait.await.unwrap();
        }
        assert_eq!(*order.lock().unwrap(), [0, 1, 2]);
    }

    /// `server` with the marks `marks` names for its channels by id, and
    /// the defaults for the rest.
    fn marked(server: Server, marks: &[(&str, ChannelMarks)]) -> MarkedServer {
        MarkedServer::marked(server, ServerMarks::default(), |channel| {
            marks
                .iter()
                .find(|(id, _)| *id == channel.id)
                .map_or_else(ChannelMarks::default, |(_, marks)| *marks)
        })
    }

    /// `server` with `threads` and their marks.
    fn with_threads(mut server: Server, threads: Vec<(Channel, ChannelMarks)>) -> MarkedServer {
        let marks: Vec<(String, ChannelMarks)> = threads
            .iter()
            .map(|(thread, marks)| (thread.id.clone(), *marks))
            .collect();
        server.threads = Arc::new(threads.into_iter().map(|(thread, _)| thread).collect());
        let marks: Vec<(&str, ChannelMarks)> = marks
            .iter()
            .map(|(id, marks)| (id.as_str(), *marks))
            .collect();
        marked(server, &marks)
    }

    #[test]
    fn picture_downloads_back_off_together() {
        let now = Instant::now();
        let mut backoff = Backoff::default();
        assert_eq!(backoff.until(now), None);
        backoff.failed(now, now);
        let first = backoff.until(now).expect("a wait");
        assert!(first >= now + FIRST_WAIT / 2 && first <= now + FIRST_WAIT);
        // Downloads begun alongside the one that failed leave its wait.
        backoff.failed(now, now + Duration::from_secs(1));
        assert_eq!(backoff.until(now), Some(first));
        // One that fails after the wait doubles it, up to the last.
        backoff.failed(first, first);
        assert_eq!(backoff.wait, FIRST_WAIT * 2);
        for _ in 0..10 {
            let until = backoff.until.unwrap();
            backoff.failed(until, until);
        }
        assert_eq!(backoff.wait, LAST_WAIT);
        backoff.succeeded();
        assert_eq!(backoff.until(now), None);
        assert_eq!(backoff.wait, Duration::ZERO);
    }

    #[test]
    fn lists_channels_by_category() {
        let channel = |id: &str, parent: Option<&str>, position| Channel {
            id: id.into(),
            name: id.into(),
            parent: parent.map(Into::into),
            position,
            ..Default::default()
        };
        let server = Server {
            id: "10".into(),
            text_channels: vec![
                channel("21", None, 5),
                channel("22", Some("2"), 0),
                channel("23", Some("1"), 0),
            ],
            voice_channels: vec![channel("31", Some("1"), 0), channel("32", None, 0)],
            categories: [("1", "Talk", 1), ("2", "Games", 2)]
                .map(|(id, name, position)| {
                    let category = yapfast_discord::ready::Category {
                        name: name.into(),
                        position,
                        ..Default::default()
                    };
                    (id.to_owned(), category)
                })
                .into_iter()
                .collect::<std::collections::HashMap<_, _>>()
                .into(),
            ..Default::default()
        };
        let snapshot = Snapshot {
            servers: vec![MarkedServer::from(server)],
            ..Default::default()
        };
        let (rooms, _) = index(&snapshot, false);
        let listed: Vec<_> = rooms
            .iter()
            .map(|room| (room.name.as_str(), room.category.as_str()))
            .collect();
        assert_eq!(
            listed,
            [
                ("21", ""),
                ("32", ""),
                ("23", "Talk"),
                ("31", "Talk"),
                ("22", "Games")
            ]
        );
    }

    #[test]
    fn lists_threads_under_their_channel() {
        let thread = |id: &str, parent: &str, joined, archived, access| {
            let thread = Channel {
                id: id.into(),
                name: format!("thread {id}"),
                parent: Some(parent.into()),
                thread: Some(Box::new(yapfast_discord::ready::Thread {
                    joined,
                    archived,
                    ..Default::default()
                })),
                ..Default::default()
            };
            let marks = ChannelMarks {
                access,
                unread: true,
                ..Default::default()
            };
            (thread, marks)
        };
        let channel = |id: &str| Channel {
            id: id.into(),
            name: id.into(),
            parent: Some("1".into()),
            ..Default::default()
        };
        let server = Server {
            id: "10".into(),
            text_channels: vec![channel("21"), channel("22")],
            categories: Arc::new(
                [(
                    "1".to_owned(),
                    yapfast_discord::ready::Category {
                        name: "Talk".into(),
                        ..Default::default()
                    },
                )]
                .into(),
            ),
            ..Default::default()
        };
        let server = with_threads(
            server,
            vec![
                thread("44", "21", true, false, Access::Join),
                // Archived, not joined, or hidden, it doesn't list.
                thread("43", "21", true, true, Access::Join),
                thread("42", "22", false, false, Access::Join),
                thread("41", "22", true, false, Access::Hidden),
                thread("40", "22", true, false, Access::Locked),
            ],
        );
        let first = Snapshot {
            servers: vec![server],
            ..Default::default()
        };
        let listed = |rooms: &[Arc<ChatRoom>]| -> Vec<(String, Option<String>, bool)> {
            rooms
                .iter()
                .map(|room| (room.name.clone(), room.parent.clone(), room.read_only))
                .collect()
        };
        let parent = |id: &str| Some(room_id("10", id));
        let (rooms, servers) = index(&first, false);
        assert_eq!(
            listed(&rooms),
            [
                ("21".into(), None, false),
                ("thread 44".into(), parent("21"), false),
                ("22".into(), None, false),
                ("thread 40".into(), parent("22"), true),
            ]
        );
        assert_eq!(rooms[1].category, "Talk");
        assert!(rooms[1].unread > 0);
        assert_eq!(servers[0].channels.len(), 4);
        let mut favorite = first.clone();
        favorite.favorites = Arc::new(yapfast_discord::favorites::Favorites {
            entries: vec![yapfast_discord::favorites::Favorite {
                id: 42,
                kind: 1,
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut indexed = Index::default();
        indexed.update(&first, false);
        indexed.update(&favorite, false);
        assert!(indexed.rooms().any(|room| room.id == room_id("10", "42")));
        assert!(
            !indexed
                .servers()
                .next()
                .unwrap()
                .channels
                .contains(&room_id("10", "42"))
        );
        indexed.update(&first, false);
        assert!(!indexed.rooms().any(|room| room.id == room_id("10", "42")));
        // The thread on screen lists while it shows, joined or not.
        let viewing = Snapshot {
            viewing: vec!["42".into()],
            ..first.clone()
        };
        let mut kept = Index::default();
        let (mut rooms, mut servers) = (Vec::new(), Vec::new());
        kept.update_into(&first, false, &mut rooms, &mut servers);
        kept.update_into(&viewing, false, &mut rooms, &mut servers);
        assert_eq!(rooms[3].name, "thread 42");
        // A channel's second thread is in it too, not in its first.
        assert_eq!(
            (rooms[4].name.as_str(), rooms[4].parent.clone()),
            ("thread 40", parent("22"))
        );
        assert!((rooms, servers) == index(&viewing, false));
    }

    #[test]
    fn a_forum_posts_member_count_follows_its_own_list() {
        let server = with_threads(
            Server {
                id: "10".into(),
                text_channels: vec![Channel {
                    id: "21".into(),
                    forum: Some(Box::default()),
                    ..Default::default()
                }],
                ..Default::default()
            },
            vec![(
                Channel {
                    id: "44".into(),
                    parent: Some("21".into()),
                    thread: Some(Box::default()),
                    ..Default::default()
                },
                ChannelMarks {
                    access: Access::Join,
                    ..Default::default()
                },
            )],
        );
        let mut snapshot = Snapshot {
            servers: vec![server],
            viewing: vec!["44".into()],
            ..Default::default()
        };
        let mut index = Index::default();
        index.update(&snapshot, false);
        assert_eq!(
            index
                .rooms()
                .find(|room| room.id == room_id("10", "44"))
                .unwrap()
                .members,
            0
        );
        snapshot.listed = Some(("44".into(), 70));
        index.update(&snapshot, false);
        assert_eq!(
            index
                .rooms()
                .find(|room| room.id == room_id("10", "44"))
                .unwrap()
                .members,
            70
        );
        assert_eq!(
            index
                .rooms()
                .find(|room| room.id == room_id("10", "21"))
                .unwrap()
                .members,
            0
        );
    }

    #[test]
    fn a_quiet_thread_lists_only_while_unread_mentioned_or_on_screen() {
        let thread = |id: &str, unread, muted, mentions| {
            let thread = Channel {
                id: id.into(),
                name: format!("thread {id}"),
                parent: Some("21".into()),
                thread: Some(Box::new(yapfast_discord::ready::Thread {
                    joined: true,
                    ..Default::default()
                })),
                ..Default::default()
            };
            let marks = ChannelMarks {
                unread,
                muted,
                mentions,
                quiet: id != "45",
                ..Default::default()
            };
            (thread, marks)
        };
        let server = Server {
            id: "10".into(),
            text_channels: vec![Channel {
                id: "21".into(),
                name: "21".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let server = with_threads(
            server,
            vec![
                // Not quiet yet.
                thread("45", false, false, 0),
                // Quiet: unread, or mentioning this account even when muted.
                thread("44", true, false, 0),
                thread("43", true, true, 1),
                // Quiet and read, or unread but muted, it doesn't list.
                thread("42", false, false, 0),
                thread("41", true, true, 0),
            ],
        );
        let snapshot = Snapshot {
            servers: vec![server],
            ..Default::default()
        };
        let names = |snapshot: &Snapshot| -> Vec<String> {
            index(snapshot, false)
                .0
                .into_iter()
                .map(|room| room.name.clone())
                .collect()
        };
        assert_eq!(
            names(&snapshot),
            ["21", "thread 45", "thread 44", "thread 43"]
        );
        // The thread on screen lists while it shows.
        let viewing = Snapshot {
            viewing: vec!["42".into()],
            ..snapshot
        };
        assert_eq!(
            names(&viewing),
            ["21", "thread 45", "thread 44", "thread 43", "thread 42"]
        );
    }

    #[test]
    fn a_kept_index_lists_what_a_new_one_would() {
        let channel = |id: &str| Channel {
            id: id.into(),
            name: id.into(),
            ..Default::default()
        };
        let server = |id: &str, text: &str, voice: &str| {
            MarkedServer::from(Server {
                id: id.into(),
                name: id.into(),
                text_channels: vec![channel(text)],
                voice_channels: vec![channel(voice)],
                ..Default::default()
            })
        };
        let ann = yapfast_discord::service::VoiceMember {
            joined: None,
            user_id: "2".into(),
            name: "Ann".into(),
            avatar: "ann.png".into(),
            muted: false,
            deafened: false,
            streaming: false,
            video: false,
            elsewhere: false,
            server_muted: false,
            speaking_blocked: false,
            server_deafened: false,
            style: None,
            tag: None,
        };
        let first = Snapshot {
            servers: vec![server("10", "11", "12"), server("20", "21", "22")],
            ..Default::default()
        };
        let unread = marked(
            (*first.servers[1].server).clone(),
            &[(
                "21",
                ChannelMarks {
                    unread: true,
                    ..Default::default()
                },
            )],
        );
        let changes = [
            // Someone joins a voice channel.
            Snapshot {
                voice: [("12".to_owned(), vec![ann.clone()])].into(),
                ..first.clone()
            },
            // The member list on screen counts its readers.
            Snapshot {
                voice: [("12".to_owned(), vec![ann])].into(),
                listed: Some(("21".into(), 7)),
                ..first.clone()
            },
            // One server changes; another is gone.
            Snapshot {
                servers: vec![unread],
                ..first.clone()
            },
            // The servers go into a folder, unchanged themselves.
            Snapshot {
                folders: vec![yapfast_discord::settings::Folder {
                    id: "7".into(),
                    name: Some("Games".into()),
                    color: Some(0x5865f2),
                    servers: vec!["10".into(), "20".into()],
                }],
                ..first.clone()
            },
            first.clone(),
        ];
        let mut kept = Index::default();
        let (mut rooms, mut servers) = (Vec::new(), Vec::new());
        kept.update_into(&first, false, &mut rooms, &mut servers);
        for snapshot in &changes {
            kept.update_into(snapshot, false, &mut rooms, &mut servers);
            let (new_rooms, new_servers) = index(snapshot, false);
            assert!(rooms == new_rooms && servers == new_servers);
            let folders: Vec<_> = servers
                .iter()
                .map(|server| server.folder.as_ref().map(|folder| folder.id.as_str()))
                .collect();
            let foldered = !snapshot.folders.is_empty();
            assert_eq!(
                folders,
                [foldered.then_some("discord-folder:7"); 2][..servers.len()]
            );
        }
        assert_eq!(rooms.len(), 4);
    }

    #[test]
    fn rooms_that_stay_the_same_stay_shared() {
        let channel = |id: &str| Channel {
            id: id.into(),
            name: id.into(),
            ..Default::default()
        };
        let first = Snapshot {
            servers: vec![MarkedServer::from(Server {
                id: "10".into(),
                text_channels: vec![channel("11"), channel("12")],
                ..Default::default()
            })],
            ..Default::default()
        };
        let mut kept = Index::default();
        let (mut rooms, mut servers) = (Vec::new(), Vec::new());
        assert!(kept.update_into(&first, false, &mut rooms, &mut servers));
        let shared = |rooms: &[Arc<ChatRoom>], servers: &[Arc<ChatServer>], kept: &Index| {
            rooms
                .iter()
                .zip(kept.rooms())
                .all(|(a, b)| Arc::ptr_eq(a, b))
                && servers
                    .iter()
                    .zip(kept.servers())
                    .all(|(a, b)| Arc::ptr_eq(a, b))
        };
        assert!(shared(&rooms, &servers, &kept));
        assert!(!kept.update_into(&first, false, &mut rooms, &mut servers));
        // One channel turns unread: only the server's marks change, its
        // rooms are made again, and only that one is new.
        let before = rooms.clone();
        let mut unread = first.servers[0].clone();
        Arc::make_mut(&mut unread.marks)
            .channel_mut(&unread.server, "11")
            .unwrap()
            .unread = true;
        let next = Snapshot {
            servers: vec![unread],
            ..first.clone()
        };
        assert!(kept.update_into(&next, false, &mut rooms, &mut servers));
        assert_eq!(rooms[0].unread, 1);
        assert!(!Arc::ptr_eq(&rooms[0], &before[0]));
        assert!(Arc::ptr_eq(&rooms[1], &before[1]));
        assert!(shared(&rooms, &servers, &kept));
    }

    #[test]
    fn dms_that_stay_the_same_stay_shared() {
        let dm = |id: &str| {
            Arc::new(Conversation {
                id: id.into(),
                name: id.into(),
                people: 2,
                ..Default::default()
            })
        };
        let first = Snapshot {
            conversations: vec![dm("20"), dm("30")],
            ..Default::default()
        };
        let mut kept = Index::default();
        let (mut rooms, mut servers) = (Vec::new(), Vec::new());
        assert!(kept.update_into(&first, false, &mut rooms, &mut servers));
        let before = rooms.clone();
        assert!(!kept.update_into(&first, false, &mut rooms, &mut servers));

        // A message comes to one: only its room is new, and it goes first.
        let unread = Arc::new(Conversation {
            unread: true,
            ..(*first.conversations[1]).clone()
        });
        let next = Snapshot {
            conversations: vec![unread, first.conversations[0].clone()],
            ..Default::default()
        };
        assert!(kept.update_into(&next, false, &mut rooms, &mut servers));
        assert_eq!(
            (rooms[0].id.as_str(), rooms[0].unread),
            ("discord:@me:30", 1)
        );
        assert!(Arc::ptr_eq(&rooms[1], &before[0]));

        // Someone joining one's call makes its room again; a DM closed is
        // forgotten.
        let mut call = Snapshot {
            conversations: vec![next.conversations[1].clone()],
            ..Default::default()
        };
        call.voice.insert(
            "20".into(),
            vec![VoiceMember {
                joined: None,
                user_id: "2".into(),
                name: "Ann".into(),
                avatar: String::new(),
                muted: false,
                deafened: false,
                server_muted: false,
                speaking_blocked: false,
                server_deafened: false,
                streaming: false,
                video: true,
                elsewhere: false,
                style: None,
                tag: None,
            }],
        );
        assert!(kept.update_into(&call, false, &mut rooms, &mut servers));
        assert_eq!(rooms.len(), 1);
        assert_eq!(rooms[0].people.len(), 1);
        assert!(rooms[0].people[0].video, "the DM's call shows its camera");
        assert_eq!(kept.dm_sources.len(), 1);
    }

    #[test]
    fn reacting_follows_add_reactions_rather_than_sending() {
        use yapfast_discord::ready::{
            Overwrite, Thread, Timeout,
            permission::{
                ADD_REACTIONS, READ_MESSAGE_HISTORY, SEND_MESSAGES, SEND_MESSAGES_IN_THREADS,
                VIEW_CHANNEL,
            },
        };
        let reader = VIEW_CHANNEL | READ_MESSAGE_HISTORY | ADD_REACTIONS;
        let everyone = |allow, deny| Overwrite {
            id: "10".into(),
            member: false,
            allow,
            deny,
        };
        let channel = |overwrites| Channel {
            id: "21".into(),
            overwrites: std::sync::Arc::new(overwrites),
            ..Default::default()
        };
        let server = |my_timeout| {
            marked(
                Server {
                    id: "10".into(),
                    roles: HashMap::from([("10".to_owned(), reader)]).into(),
                    my_timeout,
                    ..Default::default()
                },
                &[],
            )
        };
        let timed_out = server(Some(Timeout {
            user: "1".into(),
            until: u64::MAX,
        }));
        let server = server(None);
        // An announcement channel: nobody sends, everyone reacts.
        let announcements = channel(vec![]);
        assert!(!server.may_send(&announcements, "1", &[]));
        assert_eq!(reacts(&server, &announcements, "1"), Reacts::Any);
        let no_reactions = channel(vec![everyone(SEND_MESSAGES, ADD_REACTIONS)]);
        assert_eq!(
            reacts(&server, &no_reactions, "1"),
            Reacts::Existing,
            "adding to a reaction there needs no Add Reactions"
        );
        let archived = |locked| Channel {
            thread: Some(Box::new(Thread {
                archived: true,
                locked,
                ..Default::default()
            })),
            ..channel(vec![everyone(SEND_MESSAGES | SEND_MESSAGES_IN_THREADS, 0)])
        };
        assert_eq!(reacts(&server, &archived(false), "1"), Reacts::Any);
        assert_eq!(
            reacts(&server, &archived(true), "1"),
            Reacts::None,
            "an archived thread that's locked takes none"
        );
        assert_eq!(
            reacts(&timed_out, &announcements, "1"),
            Reacts::None,
            "a timeout takes reacting away"
        );
        let no_history = channel(vec![everyone(
            SEND_MESSAGES | ADD_REACTIONS,
            READ_MESSAGE_HISTORY,
        )]);
        assert_eq!(
            reacts(&server, &no_history, "1"),
            Reacts::None,
            "reacting requires Read Message History"
        );
    }

    #[test]
    fn a_busy_voice_channel_counts_from_when_its_call_started() {
        let channel = |id: &str| Channel {
            id: id.into(),
            name: id.into(),
            ..Default::default()
        };
        let ann = yapfast_discord::service::VoiceMember {
            joined: None,
            user_id: "2".into(),
            name: "Ann".into(),
            avatar: String::new(),
            muted: false,
            deafened: false,
            server_muted: false,
            speaking_blocked: false,
            server_deafened: false,
            streaming: false,
            video: false,
            elsewhere: false,
            style: None,
            tag: None,
        };
        let snapshot = Snapshot {
            servers: vec![MarkedServer::marked(
                Server {
                    id: "10".into(),
                    name: "Test".into(),
                    voice_channels: vec![channel("11"), channel("12")],
                    ..Default::default()
                },
                ServerMarks::default(),
                |_| ChannelMarks {
                    access: Access::Join,
                    ..Default::default()
                },
            )],
            voice: [("11".to_owned(), vec![ann])].into(),
            // Discord's word that 12's call ended hasn't come yet.
            voice_started: Arc::new([("11".to_owned(), 100), ("12".to_owned(), 50)].into()),
            ..Default::default()
        };
        let mut kept = Index::default();
        kept.update(&snapshot, false);
        let started = |kept: &Index| {
            kept.rooms()
                .map(|room| room.voice_started)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            started(&kept),
            [Some(100), None],
            "an empty channel has none"
        );

        // A new start time alone makes the server's rooms again.
        let restarted = Snapshot {
            voice_started: Arc::new([("11".to_owned(), 200)].into()),
            ..snapshot.clone()
        };
        kept.update(&restarted, false);
        assert_eq!(started(&kept), [Some(200), None]);
    }

    #[test]
    fn lists_channels_under_their_server() {
        let channel = |id: &str| Channel {
            id: id.into(),
            name: id.into(),
            ..Default::default()
        };
        let access = |access| ChannelMarks {
            access,
            ..Default::default()
        };
        let snapshot = Snapshot {
            servers: vec![MarkedServer::marked(
                Server {
                    id: "10".into(),
                    name: "Test".into(),
                    text_channels: vec![channel("21"), channel("22"), channel("23")],
                    voice_channels: vec![channel("11"), channel("12"), channel("13")],
                    icon: Some("icon.png".into()),
                    ..Default::default()
                },
                ServerMarks::default(),
                // Each server's second channel is locked, its third hidden.
                |channel| match &channel.id[1..] {
                    "2" => access(Access::Locked),
                    "3" => access(Access::Hidden),
                    _ => access(Access::Join),
                },
            )],
            voice: [
                (
                    "11".to_owned(),
                    vec![yapfast_discord::service::VoiceMember {
                        joined: None,
                        user_id: "2".into(),
                        name: "Ann".into(),
                        avatar: "ann.png".into(),
                        muted: true,
                        deafened: false,
                        streaming: true,
                        video: false,
                        elsewhere: false,
                        server_muted: false,
                        speaking_blocked: false,
                        server_deafened: false,
                        style: None,
                        tag: None,
                    }],
                ),
                // Discord sends who is in a hidden voice channel too.
                (
                    "13".to_owned(),
                    vec![yapfast_discord::service::VoiceMember {
                        joined: None,
                        user_id: "3".into(),
                        name: "Bea".into(),
                        avatar: "bea.png".into(),
                        muted: false,
                        deafened: true,
                        streaming: false,
                        video: false,
                        elsewhere: false,
                        server_muted: false,
                        speaking_blocked: false,
                        server_deafened: false,
                        style: None,
                        tag: None,
                    }],
                ),
            ]
            .into(),
            ..Default::default()
        };
        let snapshot = Snapshot {
            listed: Some(("21".into(), 4)),
            ..snapshot
        };
        let (rooms, servers) = index(&snapshot, false);
        assert_eq!(
            (rooms[0].members, rooms[1].members),
            (4, 0),
            "a listed text channel counts its readers"
        );
        assert_eq!(rooms[0].id, "discord:10:21");
        assert!(rooms.iter().all(|room| room.network == Network::Discord));
        assert!(rooms[0].capabilities.categories && rooms[0].capabilities.forward);
        assert_eq!(
            rooms[2].people[0].name, "Ann",
            "who is in voice shows without joining"
        );
        assert!(rooms[2].people[0].muted && rooms[3].people.is_empty());
        assert!(rooms[2].people[0].streaming, "who is live shows");
        assert_eq!(rooms[2].people[0].avatar.as_deref(), Some("ann.png"));
        assert!(rooms.iter().all(|room| room.category.is_empty()));
        assert!(!rooms[0].voice && !rooms[0].encrypted && !rooms[0].read_only);
        assert!(rooms[1].read_only && !rooms[1].locked);
        assert_eq!(rooms[2].id, "discord:10:11");
        assert!(rooms[2].voice && !rooms[2].locked);
        assert!(rooms[3].join_locked && !rooms[3].locked);
        assert_eq!(rooms.len(), 4, "hidden channels stay hidden");
        assert_eq!(servers[0].id, "discord:10");
        assert_eq!(servers[0].icon.as_deref(), Some("icon.png"));
        assert_eq!(
            servers[0].channels,
            [
                "discord:10:21",
                "discord:10:22",
                "discord:10:11",
                "discord:10:12"
            ]
        );
        let (rooms, _) = index(&snapshot, true);
        assert!(rooms.len() == 6 && rooms[2].locked && rooms[5].locked);
        // A hidden voice channel lists who is in it, as a voice channel
        // does, though it can't be joined.
        assert_eq!(rooms[5].id, "discord:10:13");
        assert!(rooms[5].voice && rooms[5].join_locked);
        assert_eq!(rooms[5].people.len(), 1);
        assert_eq!(rooms[5].people[0].name, "Bea");
        assert!(rooms[5].people[0].deafened && rooms[5].members == 1);
        assert_eq!(parse_room("discord:10:11"), Some(("10", "11")));
        assert_eq!(parse_room("!room:example.org"), None);
    }

    #[test]
    fn only_one_who_may_manage_a_server_hears_its_invites_are_paused() {
        use yapfast_discord::ready::permission::MANAGE_GUILD;
        let now = crate::clock::now_ms() / 1000;
        // This account, 1, with @everyone's permissions `everyone`.
        let paused = |everyone: u64, disabled: bool, until: Option<u64>| {
            let snapshot = Snapshot {
                user_id: Some("1".into()),
                servers: vec![MarkedServer::from(Server {
                    id: "10".into(),
                    owner_id: Some("99".into()),
                    roles: std::sync::Arc::new([("10".to_owned(), everyone)].into_iter().collect()),
                    invites_disabled: disabled,
                    invites_paused_until: until,
                    ..Default::default()
                })],
                ..Default::default()
            };
            index(&snapshot, false).1[0].invites_paused_until
        };
        let later = now + 600;
        assert_eq!(paused(MANAGE_GUILD, false, Some(later)), Some(later));
        assert_eq!(paused(MANAGE_GUILD, true, None), Some(u64::MAX), "no end");
        assert_eq!(paused(0, false, Some(later)), None, "without Manage Server");
        assert_eq!(paused(0, true, None), None, "without Manage Server");
        assert_eq!(
            paused(MANAGE_GUILD, false, Some(now - 600)),
            None,
            "resumed"
        );
    }
}
