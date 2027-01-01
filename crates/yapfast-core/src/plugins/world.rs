//! What the application knows, kept where the bridge answers a guest's reads
//! from.
//!
//! A host call is answered in the bridge's own task, which is not the thread
//! that holds the application's state, so the few facts a read needs are
//! published here as they change: the account's own name, the lists, the open
//! room's timeline and its members. Publishing is an `Arc` clone or a short
//! `String`, never a copy of a timeline, and it happens only when the
//! application's own counters say something changed — see
//! `Application::plugins_sync_world`. With no plugin enabled nothing is
//! published at all.
//!
//! The answers are built here rather than in `bridge`, so the bridge's match
//! stays one line per method; each is capped by
//! [`yapfast_plugin_api::frame::MAX_FRAME`], because one answer is one frame,
//! and a plugin asking for a thousand messages is told what it got rather than
//! cut off mid-frame.
//!
//! What a read may say is decided by what the application already knew for the
//! interface: the account, the rooms it lists, the room on screen and the
//! people in it. Nothing here asks a network for anything, and no answer
//! carries a token.

use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard};

use yapfast_plugin_api::call::{AccountView, AppInfo, MemberView};
use yapfast_plugin_api::event::{MessageView, PersonView, RoomView};
use yapfast_plugin_api::frame::MAX_FRAME;

use crate::chat::{ChatMember, ChatMessage, ChatRoom};

use yapfast_plugins::bridge::world::MemberAnswer;
/// The room an id names, as the room list answers it.
///
/// One answer carries at most this much: the frame's cap minus the room the
/// answer's own object takes, so a list of long names still fits in one frame.
const ANSWER_BYTES: usize = MAX_FRAME - 4096;

/// The most rooms one `rooms.list` answers with, whatever it asks for.
pub const MAX_ROOMS: usize = 200;

/// The most messages one `messages.history` answers with.
pub const MAX_MESSAGES: usize = 100;

/// The size of one item of an answer, as JSON, plus the comma after it.
///
/// The answer is serialized once, where it is written to the guest, so measuring
/// it here must not build a copy of every item to throw away.
fn json_len(value: &impl serde::Serialize) -> usize {
    // A value that can't be serialized can't be written either, and measures as
    // nothing, which only makes the cap optimistic by one item's worth.
    super::store::json_bytes(value).map_or(0, |bytes| bytes as usize + 1)
}

/// The application's state as the bridge reads it: what a guest's calls are
/// answered from, in the wire's own shapes. The methods above do the work; this
/// is the trait the bridge names, so that crate never sees `World`'s own fields.
impl yapfast_plugins::bridge::world::World for World {
    fn app(&self) -> yapfast_plugin_api::call::AppInfo {
        World::app(self)
    }

    fn me(&self) -> Option<yapfast_plugin_api::call::AccountView> {
        World::me(self)
    }

    fn selected(&self) -> Option<yapfast_plugin_api::event::RoomView> {
        World::selected(self)
    }

    fn room(&self, id: &str) -> Option<yapfast_plugin_api::event::RoomView> {
        World::room(self, id)
    }

    fn rooms(&self, limit: Option<usize>) -> Vec<yapfast_plugin_api::event::RoomView> {
        World::rooms(self, limit)
    }

    fn message(&self, room: &str, id: &str) -> Option<yapfast_plugin_api::event::MessageView> {
        World::message(self, room, id)
    }

    fn history(
        &self,
        room: &str,
        before: Option<&str>,
        limit: Option<usize>,
    ) -> Option<Vec<yapfast_plugin_api::event::MessageView>> {
        World::history(self, room, before, limit)
    }

    fn person(&self, id: &str) -> Option<yapfast_plugin_api::event::PersonView> {
        World::person(self, id)
    }

    fn member(&self, server: &str, id: &str) -> MemberAnswer {
        World::member(self, server, id)
    }

    fn members(&self) -> Option<Vec<MemberView>> {
        let held = self.read();
        let members = held.members.as_ref()?;
        Some(
            members
                .people
                .iter()
                .map(|member| MemberView {
                    person: person(member),
                    server: room_server(&members.room),
                    roles: member.roles.iter().cloned().collect(),
                    presence: member
                        .presence
                        .map(|around| crate::plugins::presence::name(around).to_owned()),
                    colour: member.color,
                    activity: member.activity.clone(),
                    timed_out_until: member.timed_out_until,
                })
                .collect(),
        )
    }

    fn voice(&self) -> Option<yapfast_plugin_api::call::VoiceView> {
        self.read().voice.clone()
    }
}

/// The call this account is in, as `voice.state` answers it and the
/// `voice_state` event carries it, or nothing outside a call.
///
/// What the call panel shows and nothing else: who is there, who talks, who
/// shares a screen or a camera, and this account's own mute. No picture, no
/// audio and no device leaves through it.
pub fn voice_view(state: &crate::voice::State) -> Option<yapfast_plugin_api::call::VoiceView> {
    use crate::voice::{CameraPhase, Phase};
    use yapfast_plugin_api::call::{VoicePerson, VoiceView};
    let room = state.room.clone()?;
    let phase = match state.phase {
        Phase::Disconnected | Phase::Leaving => return None,
        Phase::Joining => "joining",
        Phase::Connected => "connected",
        Phase::Reconnecting => "reconnecting",
    };
    let server = crate::discord::parse_room(&room)
        .map(|(guild, _)| guild.to_owned())
        .filter(|guild| guild != crate::discord::DM_GUILD);
    let watching = state.watching.first().map(|watching| {
        state
            .participants
            .iter()
            .find(|person| person.id == watching.user)
            .map_or_else(|| watching.user.clone(), |person| person.person.clone())
    });
    Some(VoiceView {
        room,
        name: state.name.clone(),
        server,
        phase: phase.to_owned(),
        muted: state.muted,
        deafened: state.deafened,
        streaming: state.sharing.is_some(),
        video: state.camera_phase == CameraPhase::On,
        watching,
        people: state
            .participants
            .iter()
            .take(VoiceView::MAX_PEOPLE)
            .map(|person| VoicePerson {
                id: person.person.clone(),
                name: person.user.clone(),
                own: person.local,
                muted: person.muted,
                deafened: person.deafened,
                server_muted: person.server_muted,
                speaking: person.speaking,
                streaming: person.streaming,
                video: person.video.is_some(),
            })
            .collect(),
    })
}

/// The picture store as Yapfast keeps it: the Discord client's disk cache,
/// which holds what a conversation, a member list or a profile has already
/// shown. It is read and never filled: a URL the store doesn't hold is a miss
/// and not a request, because asking Discord for it would be a fetch the
/// network gate never saw.
pub struct Disk;

impl super::media::Pictures for Disk {
    fn bytes(&self, url: &str) -> Option<Vec<u8>> {
        use std::io::Read;
        let kept = yapfast_discord::cache::kept_picture(url)?;
        let mut reader = kept.open().ok()?;
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }
}

/// The account, as `account.me` answers it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Me {
    pub id: String,
    pub name: String,
    pub username: Option<String>,
    pub avatar: Option<String>,
    pub status: Option<String>,
    pub trusted: bool,
}

/// The open room's timeline, as the application last showed it.
struct Timeline {
    room: String,
    /// Shared with the application's own state, so publishing one costs a
    /// count and answers a page without a copy.
    items: Arc<Vec<Arc<ChatMessage>>>,
}

/// The open room's member list.
struct Members {
    room: String,
    people: Arc<Vec<ChatMember>>,
}

#[derive(Default)]
struct Held {
    me: Option<Me>,
    version: String,
    /// `light` or `dark`, once the interface said.
    theme: Option<&'static str>,
    /// The list generation the rooms were published at, as
    /// [`crate::application::AppState::list_changes`] counts it.
    lists: Option<u64>,
    /// The rooms as the sidebar lists them, translated once per change rather
    /// than per answer.
    rooms: Arc<Vec<RoomView>>,
    selected: Option<String>,
    timeline: Option<Timeline>,
    members: Option<Members>,
    /// The call, as `voice.state` answers it; `voice_published` says whether
    /// anything was published yet, so the first sync after a plugin is turned
    /// on in a call publishes it.
    voice: Option<yapfast_plugin_api::call::VoiceView>,
    voice_published: bool,
    /// The friends, by Discord user id, for `people.get`, at the
    /// `people_changes` they were published at.
    friends: Option<(u64, Arc<Vec<PersonView>>)>,
}

/// What the bridge answers a guest's reads from.
#[derive(Default)]
pub struct World {
    held: RwLock<Held>,
}

impl World {
    /// A world with the version this Yapfast is, which never changes.
    pub fn new(version: impl Into<String>) -> Self {
        World {
            held: RwLock::new(Held {
                version: version.into(),
                ..Held::default()
            }),
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, Held> {
        self.held.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// The account, or nothing while nobody is signed in.
    ///
    /// Compared before it is kept, because this runs on every event the
    /// application handles: an account that hasn't changed costs five string
    /// comparisons and no copy.
    pub fn publish_account(
        &self,
        id: Option<&str>,
        name: Option<&str>,
        username: Option<&str>,
        avatar: Option<&str>,
        status: Option<&str>,
        trusted: bool,
    ) {
        {
            let held = self.read();
            let same = match (&held.me, id) {
                (None, None) => true,
                (Some(me), Some(id)) => {
                    me.id == id
                        && me.name == name.unwrap_or_default()
                        && me.username.as_deref() == username
                        && me.avatar.as_deref() == avatar
                        && me.status.as_deref() == status
                        && me.trusted == trusted
                }
                _ => false,
            };
            if same {
                return;
            }
        }
        let me = id.map(|id| Me {
            id: id.to_owned(),
            name: name.unwrap_or_default().to_owned(),
            username: username.map(str::to_owned),
            avatar: avatar.map(str::to_owned),
            status: status.map(str::to_owned),
            trusted,
        });
        self.held.write().unwrap_or_else(PoisonError::into_inner).me = me;
    }

    /// Whether the interface's theme is dark, which `app.theme_mode` answers.
    pub fn publish_theme(&self, dark: bool) {
        self.held
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .theme = Some(if dark { "dark" } else { "light" });
    }

    /// The list generation the rooms were published at, so the application
    /// translates them only when they changed.
    pub fn lists(&self) -> Option<u64> {
        self.read().lists
    }

    /// The lists, at the generation `changes` counts. The application builds
    /// them only when [`World::lists`] says they moved.
    pub fn publish_lists(&self, changes: u64, rooms: Vec<RoomView>) {
        let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
        held.rooms = Arc::new(rooms);
        held.lists = Some(changes);
    }

    /// The generation of the friends published last.
    pub fn friends_at(&self) -> Option<u64> {
        self.read().friends.as_ref().map(|(at, _)| *at)
    }

    /// The friends list, for `people.get` to answer about a friend who isn't
    /// in the open room.
    pub fn publish_friends(&self, at: u64, friends: Vec<PersonView>) {
        self.held
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .friends = Some((at, Arc::new(friends)));
    }

    /// The open room, by the id the sidebar gives it.
    pub fn publish_selected(&self, selected: Option<&str>) {
        {
            let held = self.read();
            if held.selected.as_deref() == selected {
                return;
            }
        }
        self.held
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .selected = selected.map(str::to_owned);
    }

    /// The open room's timeline, which is the only one the application keeps.
    pub fn publish_timeline(&self, room: &str, items: &Arc<Vec<Arc<ChatMessage>>>) {
        {
            let held = self.read();
            let same = held
                .timeline
                .as_ref()
                .is_some_and(|held| held.room == room && Arc::ptr_eq(&held.items, items));
            if same {
                return;
            }
        }
        let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
        held.timeline = Some(Timeline {
            room: room.to_owned(),
            items: Arc::clone(items),
        });
    }

    /// The call this account is in, or none.
    pub fn publish_voice(&self, voice: Option<yapfast_plugin_api::call::VoiceView>) {
        let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
        held.voice = voice;
        held.voice_published = true;
    }

    /// Whether the call was published since this world was made.
    pub fn voice_published(&self) -> bool {
        self.read().voice_published
    }

    /// The open room's members.
    pub fn publish_members(&self, room: &str, people: &Arc<Vec<ChatMember>>) {
        {
            let held = self.read();
            let same = held
                .members
                .as_ref()
                .is_some_and(|held| held.room == room && Arc::ptr_eq(&held.people, people));
            if same {
                return;
            }
        }
        let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
        held.members = Some(Members {
            room: room.to_owned(),
            people: Arc::clone(people),
        });
    }

    /// `app.version`, `app.locale` and `app.theme_mode`.
    ///
    /// Yapfast has one language and one window, so all three name the same
    /// answer. The language is the system's: Yapfast reads `LC_ALL`, then
    /// `LANG`, and answers `en-GB` when neither says, which is what it shows.
    pub fn app(&self) -> AppInfo {
        let held = self.read();
        AppInfo {
            version: held.version.clone(),
            locale: system_locale(),
            theme_mode: held.theme.unwrap_or("dark").to_owned(),
            time_zone: system_time_zone(),
            utc_offset_minutes: chrono::Local::now().offset().local_minus_utc() / 60,
        }
    }

    /// `account.me`.
    pub fn me(&self) -> Option<AccountView> {
        let held = self.read();
        held.me.as_ref().map(|me| AccountView {
            id: me.id.clone(),
            name: me.name.clone(),
            username: me.username.clone(),
            avatar: me.avatar.clone(),
            status: me.status.clone(),
            trusted: me.trusted,
        })
    }

    /// `rooms.selected`.
    pub fn selected(&self) -> Option<RoomView> {
        let held = self.read();
        let selected = held.selected.as_deref()?;
        held.rooms.iter().find(|room| room.id == selected).cloned()
    }

    /// `rooms.get`: a room the sidebar lists, or a Discord category one of
    /// them is listed under.
    pub fn room(&self, id: &str) -> Option<RoomView> {
        let held = self.read();
        held.rooms
            .iter()
            .find(|room| room.id == id)
            .cloned()
            .or_else(|| {
                held.rooms
                    .iter()
                    .find(|room| room.category_id.as_deref() == Some(id))
                    .map(|under| category_view(id, under))
            })
    }

    /// `rooms.list`, in the order the sidebar lists them, cut to `limit` and to
    /// one frame.
    pub fn rooms(&self, limit: Option<usize>) -> Vec<RoomView> {
        let held = self.read();
        let most = limit.unwrap_or(MAX_ROOMS).min(MAX_ROOMS);
        let mut out = Vec::new();
        let mut bytes = 2;
        for room in held.rooms.iter().take(most) {
            let size = json_len(room);
            if bytes + size > ANSWER_BYTES {
                break;
            }
            bytes += size;
            out.push(room.clone());
        }
        out
    }

    /// `messages.get`: one message of the open room.
    pub fn message(&self, room: &str, id: &str) -> Option<MessageView> {
        let held = self.read();
        let timeline = held.timeline.as_ref().filter(|held| held.room == room)?;
        // As the timeline names it, or by the bare Discord id an older build
        // gave.
        // By the id every surface sends (`d:<id>`), a bare Discord id an older
        // build gave, or the `n:` row id an own message sent this session kept.
        let item = crate::application::plugins::calls::message_item(room, id);
        timeline
            .items
            .iter()
            .find(|message| message.item == item || message.id == id || message.id == item)
            .map(|message| message_view(message, room))
    }

    /// `messages.history`: a page of the open room's timeline, oldest first, as
    /// the timeline orders it. `before` names the message to stop at, and the
    /// newest page is what the room has when it's absent.
    ///
    /// `None` when the room isn't the one on screen: the application keeps one
    /// timeline, and answering for another room would be inventing one.
    pub fn history(
        &self,
        room: &str,
        before: Option<&str>,
        limit: Option<usize>,
    ) -> Option<Vec<MessageView>> {
        let held = self.read();
        let timeline = held.timeline.as_ref().filter(|held| held.room == room)?;
        let end = match before {
            Some(before) => {
                let item = crate::application::plugins::calls::message_item(room, before);
                timeline
                    .items
                    .iter()
                    .position(|message| {
                        message.item == item || message.id == before || message.id == item
                    })
                    .unwrap_or(timeline.items.len())
            }
            None => timeline.items.len(),
        };
        let most = limit.unwrap_or(MAX_MESSAGES).min(MAX_MESSAGES);
        let mut out: Vec<MessageView> = Vec::new();
        let mut bytes = 2;
        for message in timeline.items[..end].iter().rev().take(most) {
            let message = message_view(message, room);
            let size = json_len(&message);
            if bytes + size > ANSWER_BYTES {
                break;
            }
            bytes += size;
            out.push(message);
        }
        out.reverse();
        Some(out)
    }

    /// `people.get`: the account itself, one of the open room's members, a
    /// friend, or nobody. A person by any shape a plugin kept of their id
    /// (`discord:<id>`, `<@id>`), and the account by the word `Discord` an
    /// older build gave as its id.
    pub fn person(&self, id: &str) -> Option<PersonView> {
        let id = yapfast_plugin_api::shapes::person(id);
        let held = self.read();
        if let Some(me) = held
            .me
            .as_ref()
            .filter(|me| me.id == id || id == OLD_ACCOUNT)
        {
            return Some(PersonView {
                id: me.id.clone(),
                name: me.name.clone(),
                display_name: me.username.clone(),
                own: true,
                bot: false,
                avatar: web_avatar(me.avatar.as_deref()),
            });
        }
        let member = held.members.as_ref().and_then(|members| {
            members
                .people
                .iter()
                .find(|member| member.id == id)
                .map(person)
        });
        member.or_else(|| {
            let (_, friends) = held.friends.as_ref()?;
            friends.iter().find(|friend| friend.id == id).cloned()
        })
    }

    /// `people.member`: one person as one server sees them.
    ///
    /// Only the conversation on screen has its members in memory, so a question
    /// about any other server is [`Members::NotOpen`]: the caller can say which
    /// one it would have to be.
    pub fn member(&self, server: &str, id: &str) -> MemberAnswer {
        let (server, id) = (
            yapfast_plugin_api::shapes::server(server),
            yapfast_plugin_api::shapes::person(id),
        );
        let held = self.read();
        let Some(members) = held.members.as_ref() else {
            return MemberAnswer::NotOpen;
        };
        if room_server(&members.room).as_deref() != Some(server) {
            return MemberAnswer::NotOpen;
        }
        MemberAnswer::Open(
            members
                .people
                .iter()
                .find(|member| member.id == id)
                .map(|member| MemberView {
                    person: person(member),
                    server: room_server(&members.room),
                    roles: member.roles.iter().cloned().collect(),
                    presence: member
                        .presence
                        .map(|around| crate::plugins::presence::name(around).to_owned()),
                    colour: member.color,
                    activity: member.activity.clone(),
                    timed_out_until: member.timed_out_until,
                }),
        )
    }
}

/// What builds before one id per kind gave as the account's id on Discord:
/// `people.get` of it is still the account.
const OLD_ACCOUNT: &str = "Discord";

/// The server a room id belongs to, for Discord's channel ids; nothing for a
/// DM or a Matrix room, which no server holds.
fn room_server(room: &str) -> Option<String> {
    crate::discord::parse_room(room)
        .map(|(server, _)| server.to_owned())
        .filter(|server| server != crate::discord::DM_GUILD)
}

/// A room as a plugin sees it: what the sidebar shows of it, and the server it
/// belongs to, which is how a plugin tells a channel from a conversation.
pub fn room_view(
    room: &ChatRoom,
    account: Option<&str>,
    folded: &std::collections::BTreeSet<String>,
) -> RoomView {
    RoomView {
        id: room.id.clone(),
        name: room.name.clone(),
        network: match room.network {
            crate::network::Network::Discord => yapfast_plugin_api::event::Network::Discord,
            crate::network::Network::Matrix => yapfast_plugin_api::event::Network::Matrix,
        },
        server: room_server(&room.id),
        dm: room.direct,
        group: is_group(room),
        nsfw: room.mark.age_restricted,
        category: false,
        category_id: room.category_id.as_deref().map(str::to_owned),
        category_name: room
            .category_id
            .is_some()
            .then(|| room.category.clone())
            .filter(|name| !name.is_empty()),
        voice: voice_people(room, account),
        unread: room.unread,
        mentions: room.mentions,
        muted: room.muted,
        kind: room_kind(room).to_owned(),
        parent: room.parent.clone(),
        user_limit: room.voice_limit.map(std::num::NonZeroU8::get),
        locked: room.locked || room.join_locked,
        read_only: room.read_only,
        members: room.recipients.clone(),
        collapsed: false,
        category_collapsed: room
            .category_id
            .as_deref()
            .is_some_and(|category| folded.contains(category)),
    }
}

/// What kind of room it is, as the sidebar's icon says.
pub fn room_kind(room: &ChatRoom) -> &'static str {
    use crate::chat::MarkKind;
    if room.direct {
        return if is_group(room) { "group" } else { "dm" };
    }
    if room.parent.is_some() {
        return "thread";
    }
    if room.forum {
        return if room.mark.kind == MarkKind::Media {
            "media"
        } else {
            "forum"
        };
    }
    match room.mark.kind {
        MarkKind::Stage => "stage",
        MarkKind::Announcement => "announcement",
        MarkKind::Rules => "rules",
        MarkKind::Media => "media",
        MarkKind::Plain if room.voice => "voice",
        MarkKind::Plain => "text",
    }
}

/// A DM with several people: a Discord group DM, which has no one other
/// person, or a Matrix room marked direct with more than two members.
pub fn is_group(room: &ChatRoom) -> bool {
    room.direct && room.person.is_none()
}

/// A Discord category as `rooms.get` answers it, from a channel listed
/// under it: its id and name, its server, and that it is one.
fn category_view(id: &str, under: &RoomView) -> RoomView {
    RoomView {
        id: id.to_owned(),
        name: under.category_name.clone().unwrap_or_default(),
        network: under.network,
        server: under.server.clone(),
        dm: false,
        group: false,
        nsfw: false,
        category: true,
        category_id: None,
        category_name: None,
        voice: Vec::new(),
        unread: 0,
        mentions: 0,
        muted: false,
        kind: "category".to_owned(),
        parent: None,
        user_limit: None,
        locked: false,
        read_only: false,
        members: Vec::new(),
        collapsed: under.category_collapsed,
        category_collapsed: false,
    }
}

/// Who is in a voice channel or a DM's call, as the sidebar lists them.
pub fn voice_people(
    room: &ChatRoom,
    account: Option<&str>,
) -> Vec<yapfast_plugin_api::call::VoicePerson> {
    room.people
        .iter()
        .take(yapfast_plugin_api::call::VoiceView::MAX_PEOPLE)
        .map(|person| yapfast_plugin_api::call::VoicePerson {
            id: person.id.clone(),
            name: person.name.clone(),
            own: person.elsewhere || account == Some(person.id.as_str()),
            muted: person.muted,
            deafened: person.deafened,
            server_muted: person.server_muted || person.server_deafened,
            speaking: false,
            streaming: person.streaming,
            video: person.video,
        })
        .collect()
}

/// A member as a plugin sees them.
fn person(member: &ChatMember) -> PersonView {
    PersonView {
        id: member.id.clone(),
        name: member.name.clone(),
        display_name: member.username.clone(),
        own: false,
        bot: member.bot,
        avatar: web_avatar(member.avatar.as_deref()),
    }
}

/// An avatar's address as a plugin is given it: an `https` one only (a
/// Discord CDN address, which an image cell shows through Yapfast's own
/// session), never a Matrix `mxc://` or a local path.
pub fn web_avatar(avatar: Option<&str>) -> Option<String> {
    avatar
        .filter(|url| url.starts_with("https://"))
        .map(str::to_owned)
}

/// A message of the open room as a plugin sees it.
///
/// The body is the text the timeline shows, and its files are listed with the
/// address `media.get` reads them by: a plugin gets no token, and the address
/// is the one the message carries.
fn message_view(message: &ChatMessage, room: &str) -> MessageView {
    // A Discord message by its own id, `d:<id>`, as live events, decorations
    // and menus name it: the row id of a message this client sent this
    // session is its nonce (`n:<nonce>`), which names nothing on Discord.
    let id = if crate::discord::parse_room(room).is_some() && message.item.starts_with("d:") {
        message.item.clone()
    } else {
        message.id.clone()
    };
    MessageView {
        room: room.to_owned(),
        author: PersonView {
            // The person as every surface names them: the bare snowflake.
            id: crate::discord::sender_user(&message.sender)
                .unwrap_or(&message.sender)
                .to_owned(),
            name: message.author.clone(),
            display_name: None,
            own: message.own,
            bot: message.bot,
            avatar: web_avatar(message.avatar.as_deref()),
        },
        body: message.body.clone(),
        body_raw: raw_body(message, room),
        at: message.timestamp * 1000,
        edited: message.edited,
        deleted: message.deleted,
        attachments: message
            .attachments
            .iter()
            .enumerate()
            .map(|(index, file)| yapfast_plugin_api::event::AttachmentView {
                id: format!("{id}:{index}"),
                name: file.name.clone(),
                bytes: file.size.unwrap_or_default(),
                media: file.url.as_deref().unwrap_or_default().to_owned(),
                content_type: crate::application::plugins::content_type(&file.name),
            })
            .collect(),
        reply_to: message.reply.as_ref().and_then(|reply| reply.item.clone()),
        mentions_me: message.mentions_me,
        pinned: message.pinned,
        webhook: message.webhook,
        stickers: chat_stickers(message)
            .map(|(id, name)| yapfast_plugin_api::event::StickerView {
                id: id.to_owned(),
                name: name.to_owned(),
            })
            .collect(),
        flags: message.flags,
        embeds: message
            .embeds
            .iter()
            .map(|embed| yapfast_plugin_api::event::EmbedView {
                url: embed.url.clone(),
                title: embed.title.clone(),
                description: embed.description.clone(),
                provider: embed.provider.clone(),
                author: embed.author.clone(),
                footer: embed.footer.clone(),
                colour: embed.color,
                video: embed.video,
                ..Default::default()
            })
            .collect(),
        id,
    }
}

/// A timeline message's body as Discord holds it: each mention the timeline
/// shows by name (`@Bob`, `@Mods`, `#general`) put back as `<@id>`,
/// `<@&role>` or `<#channel>`, where the body says that name at the places
/// its mention notes, and each custom emoji it shows as `:name:` as
/// `<:name:id>` or `<a:name:id>`. `@everyone` and `@here` read the same
/// either way, and a Matrix room's body is what it is. A `<t:…>` time is the
/// date the timeline shows: Yapfast keeps no other. A picture's link that is
/// all the text there is, which the timeline leaves out, is the body.
pub fn raw_body(message: &ChatMessage, room: &str) -> String {
    use crate::mention::Target;
    if message.body.is_empty() && !message.left_out.is_empty() {
        return message.left_out.clone();
    }
    if crate::discord::parse_room(room).is_none()
        || (message.mentions.is_empty() && message.emoji.is_empty())
    {
        return message.body.clone();
    }
    let mut spans: Vec<(usize, usize, String)> = Vec::new();
    // The message's own emoji come first in its list, then those of its
    // reactions: the first of a name is the one its text shows.
    let mut named: Vec<&str> = Vec::new();
    for emoji in &message.emoji {
        if emoji.text.len() < 3 || named.contains(&emoji.text.as_str()) {
            continue;
        }
        named.push(&emoji.text);
        let name = emoji.text.trim_matches(':');
        let token = if emoji.animated {
            format!("<a:{name}:{}>", emoji.id)
        } else {
            format!("<:{name}:{}>", emoji.id)
        };
        for (at, text) in message.body.match_indices(emoji.text.as_str()) {
            spans.push((at, at + text.len(), token.clone()));
        }
    }
    for mention in &message.mentions {
        let token = match &mention.target {
            Target::User(id) => format!("<@{id}>"),
            Target::Role(id) => format!("<@&{id}>"),
            Target::Channel(room) => match crate::discord::parse_room(room) {
                Some((_, channel)) => format!("<#{channel}>"),
                None => continue,
            },
            Target::Everyone => continue,
        };
        for &at in &mention.at {
            let end = at + mention.text.len();
            if message.body.get(at..end) == Some(mention.text.as_str()) {
                spans.push((at, end, token.clone()));
            }
        }
    }
    spans.sort_by_key(|(at, ..)| *at);
    let mut raw = String::with_capacity(message.body.len());
    let mut from = 0;
    for (at, end, token) in spans {
        if at < from {
            continue;
        }
        raw.push_str(&message.body[from..at]);
        raw.push_str(&token);
        from = end;
    }
    raw.push_str(&message.body[from..]);
    raw
}

/// The stickers a message of the timeline carries, by the id their picture's
/// address names.
pub(crate) fn chat_stickers(message: &ChatMessage) -> impl Iterator<Item = (&str, &str)> {
    message
        .attachments
        .iter()
        .filter(|file| file.placement == crate::chat::Placement::Sticker)
        .filter_map(|file| {
            let id = yapfast_plugin_api::event::StickerView::id_of(file.url.as_deref()?)?;
            Some((id, file.name.as_str()))
        })
}

/// The system's time zone by its IANA name: `TZ`, else what `/etc/localtime`
/// links to, as every program on a Unix reads it.
fn system_time_zone() -> Option<String> {
    if let Ok(zone) = std::env::var("TZ") {
        let zone = zone.trim_start_matches(':');
        if !zone.is_empty() && !zone.starts_with('/') {
            return Some(zone.to_owned());
        }
    }
    let target = std::fs::read_link("/etc/localtime").ok()?;
    let target = target.to_str()?;
    let (_, zone) = target.split_once("zoneinfo/")?;
    (!zone.is_empty()).then(|| zone.to_owned())
}

/// The person's language, from the environment: `LC_ALL` first, then `LANG`,
/// as every program on a Unix reads them, and `en-GB` when neither says.
fn system_locale() -> String {
    for name in ["LC_ALL", "LANG"] {
        let Ok(value) = std::env::var(name) else {
            continue;
        };
        let tag = language_tag(&value);
        if !tag.is_empty() {
            return tag;
        }
    }
    "en-GB".to_owned()
}

/// `en_GB.UTF-8` as a language tag, `en-GB`: what a POSIX locale looks like as
/// the tag every other program uses.
fn language_tag(locale: &str) -> String {
    let locale = locale.split('.').next().unwrap_or_default();
    let locale = locale.split('@').next().unwrap_or_default();
    if locale.is_empty() || locale == "C" || locale == "POSIX" {
        return String::new();
    }
    let mut parts = locale.split('_');
    let language = parts.next().unwrap_or_default().to_ascii_lowercase();
    let country = parts.next().map(str::to_ascii_uppercase);
    match country {
        Some(country) if !country.is_empty() => format!("{language}-{country}"),
        _ => language,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn participant(person: &str, local: bool) -> crate::voice::Participant {
        crate::voice::Participant {
            id: person.to_owned(),
            user: person.to_owned(),
            person: person.to_owned(),
            local,
            muted: false,
            deafened: false,
            server_muted: false,
            server_deafened: false,
            speaking: !local,
            speaking_blocked: false,
            connected: true,
            problem: None,
            streaming: !local,
            video: None,
            avatar: None,
        }
    }

    #[test]
    fn the_call_reads_as_the_panel_shows_it_and_is_capped() {
        assert_eq!(
            voice_view(&crate::voice::State::default()),
            None,
            "outside a call there is none"
        );
        let mut state = crate::voice::State {
            phase: crate::voice::Phase::Connected,
            room: Some("discord:1/2".to_owned()),
            name: "General".to_owned(),
            muted: true,
            ..crate::voice::State::default()
        };
        state.participants = (0..150)
            .map(|at| participant(&format!("person-{at}"), at == 0))
            .collect();
        let view = voice_view(&state).expect("a call");
        assert_eq!(view.phase, "connected");
        assert!(view.muted && !view.deafened);
        assert_eq!(
            view.people.len(),
            yapfast_plugin_api::call::VoiceView::MAX_PEOPLE
        );
        assert!(view.people[0].own && !view.people[0].speaking);
        assert!(view.people[1].speaking && view.people[1].streaming);
        assert!(
            serde_json::to_vec(&view).expect("JSON").len()
                < yapfast_plugin_api::frame::MAX_FRAME / 8,
            "a full call is far under one frame"
        );
        state.phase = crate::voice::Phase::Leaving;
        assert_eq!(voice_view(&state), None, "a call being left is over");
    }
    use crate::chat::{ChatMessage, Presence};
    use std::sync::Arc;

    /// A room as the sidebar lists it, which is what the application publishes.
    fn room(id: &str, name: &str) -> RoomView {
        RoomView {
            id: id.to_owned(),
            name: name.to_owned(),
            network: if id.starts_with("discord:") {
                yapfast_plugin_api::event::Network::Discord
            } else {
                yapfast_plugin_api::event::Network::Matrix
            },
            server: room_server(id),
            dm: false,
            group: false,
            nsfw: false,
            category: false,
            category_id: None,
            category_name: None,
            voice: Vec::new(),
            unread: 0,
            mentions: 0,
            muted: false,
            kind: String::new(),
            parent: None,
            user_limit: None,
            locked: false,
            read_only: false,
            members: Vec::new(),
            collapsed: false,
            category_collapsed: false,
        }
    }

    fn message(id: &str, body: &str) -> Arc<ChatMessage> {
        Arc::new(ChatMessage {
            id: id.to_owned(),
            item: id.to_owned(),
            sender: "person-1".to_owned(),
            author: "Ann".to_owned(),
            body: body.to_owned(),
            timestamp: 1_700_000_000,
            ..ChatMessage::default()
        })
    }

    fn world() -> World {
        let world = World::new("0.3.0");
        world.publish_account(
            Some("person-1"),
            Some("Ann"),
            Some("ann"),
            None,
            Some("online"),
            false,
        );
        world.publish_lists(
            1,
            vec![
                room("discord:1:2", "general"),
                room("!matrix:example", "Matrix room"),
            ],
        );
        world.publish_selected(Some("discord:1:2"));
        world
    }

    #[test]
    fn the_account_and_the_lists_answer_as_the_application_knows_them() {
        let world = world();
        assert_eq!(world.app().version, "0.3.0");
        let me = world.me().expect("the account");
        assert_eq!(me.id, "person-1");
        assert_eq!(me.name, "Ann");
        assert_eq!(me.username.as_deref(), Some("ann"));

        let selected = world.selected().expect("the open room");
        assert_eq!(selected.id, "discord:1:2");
        assert_eq!(
            selected.server.as_deref(),
            Some("1"),
            "a channel names its server"
        );
        assert!(!selected.dm);

        let matrix = world.room("!matrix:example").expect("the other one");
        assert_eq!(matrix.server, None, "a Matrix room is nobody's channel");
        assert_eq!(
            world.rooms(None).len(),
            2,
            "the list is what the sidebar lists"
        );
        assert!(world.room("discord:9:9").is_none());
        assert_eq!(
            world.rooms(Some(1)).len(),
            1,
            "a plugin's own limit is kept"
        );
    }

    #[test]
    fn the_timeline_answers_a_page_and_one_message() {
        let world = world();
        let mut hooked = (*message("3", "three")).clone();
        hooked.webhook = true;
        let timeline = Arc::new(vec![
            message("1", "one"),
            message("2", "two"),
            Arc::new(hooked),
        ]);
        world.publish_timeline("discord:1:2", &timeline);

        let history = world
            .history("discord:1:2", None, None)
            .expect("the open room");
        let bodies: Vec<&str> = history.iter().map(|view| view.body.as_str()).collect();
        assert_eq!(bodies, ["one", "two", "three"], "the page is oldest first");
        assert_eq!(history[0].at, 1_700_000_000_000, "a time is milliseconds");
        assert_eq!(history[0].author.id, "person-1");
        let webhooks: Vec<bool> = history.iter().map(|view| view.webhook).collect();
        assert_eq!(
            webhooks,
            [false, false, true],
            "a webhook's message says so"
        );

        let page = world
            .history("discord:1:2", Some("3"), Some(10))
            .expect("the open room");
        assert_eq!(page.len(), 2, "`before` stops at the message it names");
        // As call.rs says: the newest `limit`, still oldest first.
        let newest: Vec<String> = world
            .history("discord:1:2", None, Some(2))
            .expect("the open room")
            .into_iter()
            .map(|view| view.body)
            .collect();
        assert_eq!(newest, ["two", "three"], "the newest two, the newest last");
        assert_eq!(
            world.history("discord:1:3", None, None),
            None,
            "the application keeps one timeline, and it says so"
        );
        assert_eq!(
            world.message("discord:1:2", "2").map(|view| view.body),
            Some("two".to_owned())
        );
        assert!(world.message("discord:1:2", "9").is_none());
    }

    #[test]
    fn a_page_stops_at_one_frame_rather_than_being_cut() {
        let world = world();
        let long = "x".repeat(64 << 10);
        let timeline: Vec<Arc<ChatMessage>> = (0..MAX_MESSAGES * 2)
            .map(|index| message(&index.to_string(), &long))
            .collect();
        world.publish_timeline("discord:1:2", &Arc::new(timeline));
        let page = world
            .history("discord:1:2", None, None)
            .expect("the open room");
        let bytes = serde_json::to_string(&page).expect("it serializes").len();
        assert!(page.len() < MAX_MESSAGES, "the cap stops the page first");
        assert!(bytes <= ANSWER_BYTES, "{bytes} fits one frame");
    }

    #[test]
    fn a_member_is_answered_only_for_the_server_open() {
        let world = world();
        let member = ChatMember {
            id: "person-2".to_owned(),
            bot: false,
            name: "Bo".to_owned(),
            username: Some("bo".to_owned()),
            role: crate::chat::Role::Member,
            avatar: Some("https://cdn.discordapp.com/avatars/2/a.png".to_owned()),
            decoration: None,
            nameplate: None,
            style: None,
            group: None,
            group_icon: None,
            role_icon: None,
            presence: Some(Presence::DoNotDisturb),
            color_end: None,
            color: Some(0x00ff00),
            activity: Some("Listening to something".to_owned()),
            activities: crate::chat::Activities::default(),
            roles: Arc::from(vec!["7".to_owned()]),
            timed_out_until: None,
            tag: None,
            boosting_since: None,
        };
        world.publish_members("discord:1:2", &Arc::new(vec![member]));
        let found = world
            .member("1", "person-2")
            .open()
            .expect("the server is open")
            .expect("the member");
        assert_eq!(found.person.name, "Bo");
        assert_eq!(
            found.person.avatar.as_deref(),
            Some("https://cdn.discordapp.com/avatars/2/a.png"),
            "with the avatar an image cell can show"
        );
        assert_eq!(
            found.server.as_deref(),
            Some("1"),
            "the list says its server"
        );
        assert_eq!(found.roles, ["7"]);
        assert_eq!(found.presence.as_deref(), Some("dnd"));
        assert_eq!(found.colour, Some(0x00ff00));
        assert!(
            world.member("2", "person-2").open().is_none(),
            "another server's list isn't here"
        );
        assert_eq!(
            world
                .member("1", "person-9")
                .open()
                .expect("the server is open"),
            None
        );
        assert_eq!(
            world.person("person-2").map(|person| person.name),
            Some("Bo".to_owned())
        );
        assert_eq!(
            world.person("person-1").map(|person| person.own),
            Some(true),
            "the account itself is known without a member list"
        );
    }

    #[test]
    fn a_body_raw_puts_mentions_back_as_discord_holds_them() {
        use crate::mention::{Mentioned, Target};
        let mention = |text: &str, target: Target, at: usize| Mentioned {
            text: text.to_owned(),
            target,
            color: None,
            at: vec![at],
        };
        let mut said = (*message("1", "hi @Bob and @Mods in #general, @everyone")).clone();
        said.mentions = vec![
            mention("@Bob", Target::User("11".into()), 3),
            mention("@Mods", Target::Role("20".into()), 12),
            mention("#general", Target::Channel("discord:1:30".into()), 21),
            mention("@everyone", Target::Everyone, 31),
        ];
        assert_eq!(
            raw_body(&said, "discord:1:2"),
            "hi <@11> and <@&20> in <#30>, @everyone"
        );
        assert_eq!(
            raw_body(&said, "!room:matrix.org"),
            said.body,
            "a Matrix body is what it is"
        );
        // An offset that no longer reads the name changes nothing.
        said.mentions[0].at = vec![0];
        assert!(raw_body(&said, "discord:1:2").starts_with("hi @Bob and <@&20>"));
    }

    /// One id per kind, whichever read hands it out: the person, the message
    /// and its files from the timeline as a live event names them, the
    /// account by its own id, and the older shapes still found.
    #[test]
    fn the_timeline_names_people_messages_and_files_as_every_surface_does() {
        let world = World::new("0.3.0");
        world.publish_account(Some("1111"), Some("Me"), None, None, None, true);
        world.publish_lists(1, vec![room("discord:1:2", "general")]);
        world.publish_selected(Some("discord:1:2"));
        let mut sent = (*message("n:9999", "mine")).clone();
        sent.item = "d:5555".to_owned();
        sent.sender = "discord:7777".to_owned();
        sent.attachments = vec![crate::chat::Attachment {
            from_embed: false,
            name: "a.png".into(),
            size: None,
            image: true,
            dimensions: None,
            preview: None,
            preview_failed: false,
            placement: crate::chat::Placement::Message,
            gif: None,
            spoiler: false,
            video: false,
            audio: false,
            url: None,
            description: None,
        }];
        let timeline = Arc::new(vec![message("d:4444", "before"), Arc::new(sent)]);
        world.publish_timeline("discord:1:2", &timeline);

        let view = world
            .message("discord:1:2", "d:5555")
            .expect("by its Discord id");
        assert_eq!(view.id, "d:5555", "never the row's nonce");
        assert_eq!(
            view.author.id, "7777",
            "the person as a live event names them"
        );
        assert_eq!(view.attachments[0].id, "d:5555:0");
        assert_eq!(
            world.message("discord:1:2", "5555").map(|view| view.id),
            Some("d:5555".to_owned()),
            "a bare id is the same message"
        );
        assert_eq!(
            world.message("discord:1:2", "n:9999").map(|view| view.id),
            Some("d:5555".to_owned()),
            "the nonce an older build gave still finds it"
        );
        let page = world
            .history("discord:1:2", Some("d:5555"), None)
            .expect("the open room");
        assert_eq!(page.len(), 1, "`before` by its Discord id");

        for shape in ["1111", "Discord"] {
            assert_eq!(
                world.person(shape).map(|me| (me.id, me.own)),
                Some(("1111".to_owned(), true)),
                "{shape}"
            );
        }
        assert_eq!(world.me().map(|me| me.id).as_deref(), Some("1111"));
    }

    #[test]
    fn people_and_servers_are_found_by_the_shapes_plugins_kept() {
        let world = world();
        let member = ChatMember {
            id: "2222".to_owned(),
            bot: false,
            name: "Bo".to_owned(),
            username: None,
            role: crate::chat::Role::Member,
            avatar: None,
            decoration: None,
            nameplate: None,
            style: None,
            group: None,
            group_icon: None,
            role_icon: None,
            presence: None,
            color_end: None,
            color: None,
            activity: None,
            activities: crate::chat::Activities::default(),
            roles: Arc::from(Vec::new()),
            timed_out_until: None,
            tag: None,
            boosting_since: None,
        };
        world.publish_members("discord:1:2", &Arc::new(vec![member]));
        for shape in ["2222", "discord:2222", "<@2222>", "<@!2222>"] {
            assert_eq!(
                world.person(shape).map(|person| person.id).as_deref(),
                Some("2222"),
                "{shape}"
            );
            assert!(
                world
                    .member("discord:1", shape)
                    .open()
                    .expect("the server is open")
                    .is_some(),
                "{shape} in discord:1"
            );
        }
    }

    #[test]
    fn a_body_raw_puts_custom_emoji_back_as_discord_holds_them() {
        let emoji = |text: &str, id: &str, animated: bool| crate::chat::CustomEmoji {
            text: text.to_owned(),
            id: id.to_owned(),
            animated,
            usable: true,
            picture: String::new(),
        };
        let mut said = (*message("1", "gg :pog: :dance: :pog:")).clone();
        said.emoji = vec![emoji(":pog:", "10", false), emoji(":dance:", "20", true)];
        assert_eq!(
            raw_body(&said, "discord:1:2"),
            "gg <:pog:10> <a:dance:20> <:pog:10>"
        );
    }

    #[test]
    fn publishing_what_has_not_changed_replaces_nothing() {
        let world = world();
        let rooms = world.rooms(None);
        world.publish_selected(Some("discord:1:2"));
        assert_eq!(world.rooms(None), rooms, "the list is the one already held");

        let timeline = Arc::new(vec![message("1", "one")]);
        world.publish_timeline("discord:1:2", &timeline);
        world.publish_timeline("discord:1:2", &timeline);
        assert_eq!(
            world
                .history("discord:1:2", None, None)
                .map(|page| page.len()),
            Some(1)
        );

        let other = Arc::new(vec![message("1", "one")]);
        world.publish_timeline("discord:1:2", &other);
        assert_eq!(
            world
                .history("discord:1:2", None, None)
                .map(|page| page.len()),
            Some(1),
            "a timeline that came anew is published"
        );
    }

    #[test]
    fn a_theme_is_the_interfaces_until_it_says_otherwise() {
        let world = World::new("0.3.0");
        assert_eq!(world.app().theme_mode, "dark");
        world.publish_theme(false);
        assert_eq!(world.app().theme_mode, "light");
    }

    #[test]
    fn a_posix_locale_becomes_a_language_tag() {
        assert_eq!(language_tag("en_GB.UTF-8"), "en-GB");
        assert_eq!(language_tag("de_DE@euro"), "de-DE");
        assert_eq!(language_tag("fr"), "fr");
        assert_eq!(language_tag("C.UTF-8"), "");
        assert_eq!(language_tag(""), "");
    }
}
