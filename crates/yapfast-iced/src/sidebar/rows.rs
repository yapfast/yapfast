//! The sidebar's rows as the core's lists make them, with no window in
//! them: each room's row, the headings, links and drop spaces between,
//! and the server's top.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

use yapfast_core::{
    application::{AppState, Application, DmScreen, ListedCategory, MenuChoice, Navigation},
    chat::{ChatRoom, MarkKind, Permission, Presence, VoicePerson},
    discord,
    i18n::{self, tr},
    mention::{MentionKind, MentionKinds},
    network::Network,
};

use crate::{
    controls::count_badge,
    looks::Status,
    mention_badge::badge_for,
    pictures::{GroupIcon, Icon, room_group_icon},
};

use super::{DM_ROW, GAP, HEADING, PERSON, ROW, link_height};

/// A conversation's row.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub id: String,
    pub name: String,
    pub icon: Icon,
    pub selected: bool,
    pub unread: bool,
    pub badge: String,
    /// The mentions the badge counts.
    pub mentions: u64,
    /// The most important kind of them, which gives the badge its colour.
    pub badge_kind: MentionKind,
    /// A forum's unread posts, as its row counts them (empty for none).
    pub posts: String,
    pub muted: bool,
    /// The colour a plugin draws the name in (`ui.mark_row` `colour`).
    pub name_colour: Option<u32>,
    pub locked: bool,
    pub voice: bool,
    pub voice_limit: Option<std::num::NonZeroU8>,
    /// A DM, with its picture, its person's presence and the line under it.
    pub direct: bool,
    pub person: Option<String>,
    pub avatar: Option<String>,
    pub group_icon: Option<GroupIcon>,
    pub presence: Option<Presence>,
    pub status: Status,
    /// A DM's person's looks: the decoration round the avatar, the
    /// nameplate's still and palette, the name's style, the server tag's
    /// letters and badge; Discord's own account; and a DM nobody has
    /// written in yet, which offers to wave.
    pub decoration: Option<Arc<str>>,
    pub nameplate: Option<(Arc<str>, Option<u32>)>,
    pub style: Option<crate::looks::NameLook>,
    pub tag: Option<(Arc<str>, Option<Arc<str>>)>,
    pub official: bool,
    pub wave: bool,
    /// The server voice channel a one-to-one DM's person is in: its room
    /// id, its name and its server's.
    pub voice_spot: Option<(String, String, String)>,
    /// A DM with a call going on, and a DM pinned to the top.
    pub call: bool,
    pub pinned: bool,
    /// A DM someone else is typing in, whose avatar shows Discord's typing
    /// dots in place of its status dot.
    pub typing: bool,
    /// A thread under its channel, and whether another of its follows.
    pub thread: bool,
    pub thread_continues: bool,
    /// A parent whose first visible thread follows it.
    pub has_threads: bool,
    /// Who is in a voice channel, and since when (Unix seconds).
    pub people: Vec<VoicePerson>,
    pub started: Option<u64>,
    /// A voice channel with a chat of its own, which a button opens.
    pub chat: bool,
    /// A Discord DM's close button on its row, by its label: Close DM, or
    /// Leave Group for a group.
    pub close: Option<&'static str>,
}

impl Room {
    /// The row's own height, without the people under it.
    pub(super) fn row_height(&self, theme: &crate::theme::Theme) -> f32 {
        // A theme's channel rows size channels; a DM keeps its own row.
        if self.direct {
            return DM_ROW;
        }
        theme.spacing().channel_row_height.unwrap_or(ROW)
    }
}

/// A row of the list.
#[derive(Clone, Debug, PartialEq)]
pub enum SideRow {
    /// Friends and Requests, at the top of the DMs.
    Screens {
        friends: bool,
        requests: bool,
        badge: String,
    },
    /// "Direct Messages", with its buttons; under a plugin's sections
    /// (`ui.mark_row` `section`) when there are any, as PinDMs moves
    /// Discord's header under its categories.
    DmHeading,
    /// Browse Channels, at the top of a Community server's list.
    Browse {
        open: bool,
    },
    /// "PINNED CHANNELS" over a server's pinned channels, and the line after
    /// them.
    Pinned,
    PinnedEnd,
    /// A category's heading: its name, what it folds by, whether it's folded.
    Heading {
        name: String,
        fold: String,
        collapsed: bool,
    },
    Room(Box<Room>),
    /// The line over the voice channels a Discord server's list leaves out
    /// with Show All Channels off, which Discord's client lists after the
    /// categories: "ACTIVE NOW" under it while that section is folded
    /// (`active`), or a gap when a channel comes first (`gap`).
    VoiceStart {
        active: bool,
        gap: bool,
    },
    /// A category's name over its channels in that section, by its room id.
    VoiceCategory {
        name: String,
        id: String,
    },
    /// The section's button: Show All while it's folded, else Hide Voice
    /// Channels.
    VoiceToggle {
        open: bool,
    },
    /// What the list says when it has no rows.
    Empty(&'static str),
}

/// What the server's set of folded categories holds while its voice
/// section shows all its channels: Discord's client folds it by default.
pub const VOICE_SHOWN: &str = "@voice-shown";

impl SideRow {
    pub fn key(&self) -> String {
        match self {
            SideRow::Screens { .. } => "screens".into(),
            SideRow::DmHeading => "dm-heading".into(),
            SideRow::Browse { .. } => "browse".into(),
            SideRow::Pinned => "pinned".into(),
            SideRow::PinnedEnd => "pinned-end".into(),
            SideRow::Heading { fold, .. } => format!("heading:{fold}"),
            SideRow::Room(room) => room.id.clone(),
            SideRow::VoiceStart { .. } => "voice-start".into(),
            SideRow::VoiceCategory { id, .. } => format!("voice-category:{id}"),
            SideRow::VoiceToggle { .. } => "voice-toggle".into(),
            SideRow::Empty(_) => "empty".into(),
        }
    }

    /// The row's height, its gap after included.
    pub fn height(&self, theme: &crate::theme::Theme, gap: f32) -> f32 {
        // As Slint, a heading sits 2 px over its first row whatever the
        // list's gap.
        let gap = if matches!(
            self,
            SideRow::Heading { .. } | SideRow::VoiceStart { .. } | SideRow::VoiceCategory { .. }
        ) {
            GAP
        } else {
            gap
        };
        gap + match self {
            SideRow::Screens { .. } => 9.0 + link_height(true) + GAP + link_height(true) + 6.0,
            SideRow::DmHeading => 40.0,
            SideRow::Browse { .. } => 6.0 + link_height(false) + 6.0,
            SideRow::Pinned => 36.0,
            SideRow::PinnedEnd => 9.0,
            SideRow::Heading { .. } => theme.spacing().channel_heading_height.unwrap_or(HEADING),
            SideRow::Room(room) => {
                room.row_height(theme)
                    + if room.people.is_empty() {
                        0.0
                    } else {
                        GAP + room.people.len() as f32 * PERSON + 4.0
                    }
            }
            // As Discord's client: the line's 9 px, its 40 px label and
            // 16 px gap; a category's name as tall as a heading; the
            // button's 44 px.
            SideRow::VoiceStart { active, gap } => {
                9.0 + if *active { 40.0 } else { 0.0 } + if *gap { 16.0 } else { 0.0 }
            }
            SideRow::VoiceCategory { .. } => {
                theme.spacing().channel_heading_height.unwrap_or(HEADING)
            }
            SideRow::VoiceToggle { .. } => 44.0,
            SideRow::Empty(_) => 40.0,
        }
    }
}

/// The sidebar's header: the server's name and badge, or the DMs' search;
/// and over a server's channels, its banner, boost goal and events row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SideHeader {
    /// The open server, by id; none on the DM home.
    pub server: Option<String>,
    pub icon: Option<String>,
    pub name: String,
    pub community: bool,
    /// Verified or partnered: Discord's green badge before its name.
    pub verified: bool,
    /// Its Boost level, the number in the badge before its name.
    pub tier: Option<u8>,
    /// Its banner's address, which the header sits over.
    pub banner: Option<String>,
    /// This account may invite people to it, from the header's button.
    pub invite: bool,
    /// How many boosts it has, while its owner shows the progress bar.
    pub boosts: Option<u32>,
    /// How many scheduled events it has, while its Events row shows: while
    /// it has some, or this account may schedule one, as Discord's.
    pub events: Option<usize>,
    /// Its Server Boosts row shows: for an administrator, as Discord's.
    pub boosts_row: bool,
    /// Its boost level, 0 to 3, and its boosts, which the Server Boosts
    /// row's dialog shows.
    pub boost_level: u8,
    pub boost_count: u32,
    /// The name opens the server's menu, as Discord's does: a Discord
    /// server's, outside the preview (as Slint decides). Otherwise it's
    /// a plain title.
    pub menu: bool,
}

/// The header, from the core's state.
pub fn side_header(app: &Application) -> SideHeader {
    let state = &app.state;
    match &state.navigation {
        Navigation::Server(id) => state
            .servers
            .iter()
            .find(|server| &server.id == id)
            .map_or_else(SideHeader::default, |server| SideHeader {
                server: Some(server.id.clone()),
                icon: server.icon.clone(),
                name: server.name.clone(),
                community: server.community,
                verified: server.verified,
                tier: server.premium_tier,
                banner: server.banner.clone(),
                invite: app.header_choices(id).contains(&MenuChoice::Invite),
                boosts: server.boosts,
                events: (!server.events.is_empty() || app.may(id, Permission::CreateEvents))
                    .then_some(server.events.len()),
                boosts_row: server.discord && app.may(id, Permission::Administrator),
                boost_level: server.premium_tier.unwrap_or(0),
                // The goal's count where only it is known, as in the
                // preview.
                boost_count: server.boost_count.max(server.boosts.unwrap_or(0)),
                menu: server.discord && !state.preview,
            }),
        Navigation::Favorites => SideHeader {
            server: Some("@favorites".into()),
            name: tr("Favorites").into(),
            ..Default::default()
        },
        Navigation::DirectMessages => SideHeader::default(),
    }
}

/// A conversation's icon, as the sidebar shows it: a lock for one this
/// account may not read, else its kind's, marked private or age-restricted.
pub fn room_icon(room: &ChatRoom) -> Icon {
    if room.locked {
        return Icon::Lock;
    }
    if room.direct {
        return Icon::Dm;
    }
    if room.parent.is_some() {
        return Icon::Thread;
    }
    let (plain, private, warning) = match room.mark.kind {
        MarkKind::Rules => return Icon::Rules,
        MarkKind::Stage => (Icon::Stage, Icon::StageLock, Icon::Stage),
        _ if room.voice => (Icon::Voice, Icon::VoiceLock, Icon::VoiceWarning),
        MarkKind::Media => (Icon::Media, Icon::MediaLock, Icon::MediaWarning),
        _ if room.forum => (Icon::Forum, Icon::ForumLock, Icon::ForumWarning),
        MarkKind::Announcement => (
            Icon::Announcement,
            Icon::AnnouncementLock,
            Icon::AnnouncementWarning,
        ),
        MarkKind::Plain => (Icon::Hash, Icon::HashLock, Icon::HashWarning),
    };
    if room.mark.age_restricted {
        warning
    } else if room.mark.private {
        private
    } else {
        plain
    }
}

/// The list's rows, from the core's state: on the DM home Friends and
/// Requests, the heading and the DMs (pinned first), message requests and
/// spam left to their screen; in a server its pinned channels under their
/// heading, then each category's heading and channels, folded as
/// `collapsed` says, a channel's threads after it. `filter` keeps the
/// conversations whose names hold it.
pub fn sidebar(
    state: &AppState,
    categories: &[ListedCategory],
    collapsed: &HashMap<String, BTreeSet<String>>,
    filter: &str,
    dark: bool,
) -> Vec<SideRow> {
    sidebar_in(
        state,
        &state.navigation,
        categories,
        collapsed,
        filter,
        dark,
    )
}

/// [`sidebar`]'s rows for `navigation`, which a server tree lists while
/// another place is open: the open one's rows are [`sidebar`]'s.
pub fn sidebar_in(
    state: &AppState,
    navigation: &Navigation,
    categories: &[ListedCategory],
    collapsed: &HashMap<String, BTreeSet<String>>,
    filter: &str,
    dark: bool,
) -> Vec<SideRow> {
    if *navigation == Navigation::Favorites {
        return favorite_rows(state, collapsed.get("@favorites"), filter, dark);
    }

    let direct = *navigation == Navigation::DirectMessages;
    let query = filter.to_lowercase();
    // Who is in a voice channel of a server this account is in, as the DM
    // list marks them.
    let spots = if direct {
        crate::people::voice_spots(state)
    } else {
        HashMap::new()
    };
    let mut listed: Vec<&ChatRoom> = state
        .rooms_in(navigation)
        .filter(|room| room.name.to_lowercase().contains(&query))
        .collect();
    // A row a plugin keeps out of the list goes, unless it's open or the call
    // this account is in, so the person never loses where they are.
    #[cfg(feature = "plugins")]
    listed.retain(|room| {
        state.selected.as_ref() == Some(&room.id)
            || (state.voice.active() && state.voice.room.as_ref() == Some(&room.id))
            || !crate::plugin_slots::row_hidden(state, &room.id, None)
    });
    // A forum's row counts its posts that are unread, and its badge the
    // mentions in them, as Discord's does. Only the row: the server's badge
    // counts each post already.
    let mut posts: HashMap<&str, (u64, MentionKinds)> = HashMap::new();
    for room in state.scoped_rooms() {
        if let Some(parent) = room.parent.as_deref()
            && (room.unread > 0 || room.mentions > 0)
        {
            let (unread, mentions) = posts.entry(parent).or_default();
            *unread += u64::from(room.unread > 0);
            *mentions += room.mention_kinds();
        }
    }
    let mut rows = Vec::new();
    if direct {
        if state.discord_linked && !state.preview {
            rows.push(SideRow::Screens {
                friends: state.dm_screen == Some(DmScreen::Friends),
                requests: state.dm_screen == Some(DmScreen::Requests),
                badge: count_badge(crate::friends::waiting(state) as u64),
            });
        }
        // The heading goes under a plugin's sections when there are any
        // (pushed as the first DM outside them comes, or last).
        #[cfg(feature = "plugins")]
        let sectioned = crate::plugin_slots::sections_rows(state);
        #[cfg(not(feature = "plugins"))]
        let sectioned = false;
        if !state.preview && !sectioned {
            rows.push(SideRow::DmHeading);
        }
        listed.retain(|room| {
            !room.request && room.category != discord::REQUESTS && room.category != discord::SPAM
        });
        // Pinned DMs come first, in the order they were pinned.
        listed.sort_by_key(|room| {
            state
                .pinned
                .iter()
                .position(|id| *id == room.id)
                .unwrap_or(usize::MAX)
        });
        // Then a plugin's order (`ui.mark_row` `order`), lowest first, over
        // Discord's pins: the DMs no plugin orders keep their place after.
        #[cfg(feature = "plugins")]
        crate::plugin_slots::order_dms(state, &mut listed);
        // Then a plugin's sections (`ui.mark_row` `section`): the DMs of one
        // section sit together under its heading, in the order they had,
        // sections first in the order they first appear, the rest after.
        #[cfg(feature = "plugins")]
        if crate::plugin_slots::sections_rows(state) {
            let mut order: Vec<String> = Vec::new();
            let section_at = |room: &ChatRoom, order: &mut Vec<String>| {
                crate::plugin_slots::row_section(state, &room.id).map(|section| {
                    order
                        .iter()
                        .position(|known| *known == section)
                        .unwrap_or_else(|| {
                            order.push(section);
                            order.len() - 1
                        })
                })
            };
            let mut keyed: Vec<(usize, &ChatRoom)> = listed
                .iter()
                .map(|room| (section_at(room, &mut order).unwrap_or(usize::MAX), *room))
                .collect();
            keyed.sort_by_key(|(at, _)| *at);
            listed = keyed.into_iter().map(|(_, room)| room).collect();
        }
    }
    // The DM home's folded plugin sections.
    #[cfg(feature = "plugins")]
    let dm_folded = collapsed
        .get(discord::DM_GUILD)
        .filter(|_| query.is_empty());
    #[cfg(feature = "plugins")]
    let mut dm_section: Option<String> = None;
    #[cfg(feature = "plugins")]
    let mut dm_under_fold = false;
    // Whether "Direct Messages" still waits to go under the sections.
    #[cfg(feature = "plugins")]
    let mut dm_heading_due = direct && crate::plugin_slots::sections_rows(state);
    let server = match navigation {
        Navigation::Server(id) => state.servers.iter().find(|server| &server.id == id),
        Navigation::DirectMessages | Navigation::Favorites => None,
    };
    // Browse Channels browses the open server.
    if server.is_some_and(|server| server.community)
        && state.discord_online
        && *navigation == state.navigation
    {
        rows.push(SideRow::Browse {
            open: state.browse.is_some(),
        });
    }
    // A Discord server's voice channels this account doesn't follow list
    // after the categories, as in Discord's client: all of them while that
    // section is open, else only those with people in them. One it leaves
    // out that's open or mentions this account stays in its category,
    // where Discord's client suggests it at the top.
    let voice_open = !query.is_empty()
        || server.is_some_and(|server| {
            collapsed
                .get(&server.id)
                .is_some_and(|shown| shown.contains(VOICE_SHOWN))
        });
    let unfollowed: Vec<&ChatRoom> = state
        .unfollowed_voice(navigation)
        .filter(|room| room.name.to_lowercase().contains(&query))
        .collect();
    let voice_section: Vec<&ChatRoom> = unfollowed
        .iter()
        .copied()
        .filter(|room| voice_open || !room.people.is_empty())
        .collect();
    if !voice_section.is_empty() {
        let moved: HashSet<&str> = voice_section.iter().map(|room| room.id.as_str()).collect();
        listed.retain(|room| !moved.contains(room.id.as_str()));
    }
    // A Discord server's pinned channels come first, each with its
    // threads, under a heading of their own, and leave their categories.
    let pinned = server.map_or(&[][..], |server| server.pinned.as_slice());
    let pinned_at = |room: &ChatRoom| {
        pinned
            .iter()
            .position(|id| *id == room.id || room.parent.as_ref() == Some(id))
    };
    let mut in_pinned = 0;
    if !pinned.is_empty() {
        listed.sort_by_key(|room| pinned_at(room).unwrap_or(usize::MAX));
        in_pinned = listed
            .iter()
            .take_while(|room| pinned_at(room).is_some())
            .count();
    }
    let folded = server
        .and_then(|server| collapsed.get(&server.id))
        .filter(|_| query.is_empty());
    let is_folded = |by: &str| folded.is_some_and(|folded| folded.contains(by));
    let voice_room = state
        .voice
        .active()
        .then_some(state.voice.room.as_deref())
        .flatten();
    // Categories with no channel show as their heading alone, where
    // Discord's order puts them among the others.
    let empty_heading = |category: &ListedCategory| SideRow::Heading {
        name: category.name.clone(),
        fold: category.id.clone(),
        collapsed: is_folded(&category.id),
    };
    let mut next_category = 0;
    let mut category: Option<(Option<&str>, &str)> = None;
    let (mut listed_text, mut listed_voice) = (false, false);
    // Whether the category the rows now come under is folded.
    let mut under_fold = false;
    let mut previous_parent = None;
    for (index, room) in listed.iter().enumerate() {
        if !direct && index == 0 && in_pinned > 0 {
            rows.push(SideRow::Pinned);
        }
        if !direct && index == in_pinned && in_pinned > 0 {
            rows.push(SideRow::PinnedEnd);
        }
        if !direct && index >= in_pinned {
            let heading = if room.capabilities.categories {
                let this = (room.category_id.as_deref(), room.category.as_str());
                (category.replace(this) != Some(this) && !room.category.is_empty()).then(|| {
                    let by = room.category_id.as_deref().unwrap_or(&room.category);
                    (room.category.clone(), by.to_owned())
                })
            } else if room.voice && !listed_voice {
                listed_voice = true;
                Some((
                    tr("VOICE CHANNELS").to_owned(),
                    tr("VOICE CHANNELS").to_owned(),
                ))
            } else if !room.voice && !listed_text {
                listed_text = true;
                Some((
                    tr("TEXT CHANNELS").to_owned(),
                    tr("TEXT CHANNELS").to_owned(),
                ))
            } else {
                None
            };
            if let Some((name, by)) = heading {
                if query.is_empty()
                    && let Some(at) = categories[next_category..]
                        .iter()
                        .position(|known| known.id == by)
                {
                    rows.extend(
                        categories[next_category..next_category + at]
                            .iter()
                            .filter(|category| category.empty)
                            .map(empty_heading),
                    );
                    next_category += at + 1;
                }
                under_fold = is_folded(&by);
                // A plugin's name for the category (`ui.mark_row` `name`).
                #[cfg(feature = "plugins")]
                let name = crate::plugin_slots::row_name(state, &by).unwrap_or(name);
                rows.push(SideRow::Heading {
                    name,
                    fold: by,
                    collapsed: under_fold,
                });
            }
        }
        let selected = state.selected.as_ref() == Some(&room.id);
        let unread = room.unread > 0;
        // A plugin's section heading over the DMs it groups (`ui.mark_row`
        // `section`), folding as a category does; under a folded one only
        // the open DM and unread ones stay.
        #[cfg(feature = "plugins")]
        if direct {
            let section = crate::plugin_slots::row_section(state, &room.id);
            if section != dm_section {
                dm_under_fold = false;
                // The first DM outside the sections: Discord's own heading
                // over it, spaced as any heading, as PinDMs has it.
                if section.is_none() && dm_heading_due {
                    rows.push(SideRow::DmHeading);
                    dm_heading_due = false;
                }
                if let Some(name) = &section {
                    let fold = format!("plugin:{name}");
                    dm_under_fold = dm_folded.is_some_and(|folded| folded.contains(&fold));
                    rows.push(SideRow::Heading {
                        name: name.clone(),
                        fold,
                        collapsed: dm_under_fold,
                    });
                }
                dm_section = section;
            }
            if dm_under_fold && !(selected || unread) {
                continue;
            }
        }
        // Under a folded category only the open channel, unread ones and
        // voice channels with people in them stay, as in Discord.
        if !direct
            && index >= in_pinned
            && under_fold
            && !(selected
                || unread
                || !room.people.is_empty()
                || voice_room == Some(room.id.as_str()))
        {
            continue;
        }
        // Join consecutive visible rows only when they belong to the same tree.
        if let Some(parent) = room.parent.as_deref()
            && let Some(SideRow::Room(previous)) = rows.last_mut()
        {
            previous.thread_continues = previous_parent == Some(parent);
            previous.has_threads = previous.id == parent;
        }
        previous_parent = room.parent.as_deref();
        rows.push(SideRow::Room(Box::new(room_row(
            state, room, dark, &posts, &spots,
        ))));
    }
    // Every DM is in a section: Discord's heading closes the list.
    #[cfg(feature = "plugins")]
    if dm_heading_due {
        rows.push(SideRow::DmHeading);
    }
    if !direct && query.is_empty() {
        rows.extend(
            categories[next_category.min(categories.len())..]
                .iter()
                .filter(|category| category.empty)
                .map(empty_heading),
        );
    }
    if !unfollowed.is_empty() {
        // Open, each channel under its category's name; folded, "ACTIVE
        // NOW" over the busy ones alone.
        fn heading(room: &ChatRoom, open: bool) -> Option<&str> {
            room.category_id
                .as_deref()
                .filter(|_| open && !room.category.is_empty())
        }
        if let Some(first) = voice_section.first() {
            rows.push(SideRow::VoiceStart {
                active: !voice_open,
                gap: voice_open && heading(first, voice_open).is_none(),
            });
        }
        let mut under = None;
        for room in voice_section {
            let this = heading(room, voice_open);
            if let Some(id) = this
                && this != under
            {
                rows.push(SideRow::VoiceCategory {
                    name: room.category.clone(),
                    id: id.to_owned(),
                });
            }
            under = this;
            rows.push(SideRow::Room(Box::new(room_row(
                state, room, dark, &posts, &spots,
            ))));
        }
        // A search shows them all, with no button to fold them.
        if query.is_empty() {
            rows.push(SideRow::VoiceToggle { open: voice_open });
        }
    }
    if !rows.iter().any(|row| {
        matches!(
            row,
            SideRow::Room(_) | SideRow::Heading { .. } | SideRow::VoiceToggle { .. }
        )
    }) {
        let empty = if state.rooms_in(navigation).next().is_some() {
            tr("No matching conversations.")
        } else if direct {
            tr("No direct messages yet. Existing DMs appear here after syncing.")
        } else {
            tr("No channels in this server that you can see.")
        };
        rows.push(SideRow::Empty(empty));
    }
    rows
}

fn room_row(
    state: &AppState,
    room: &ChatRoom,
    dark: bool,
    posts: &HashMap<&str, (u64, MentionKinds)>,
    spots: &HashMap<&str, (&str, &str, &str)>,
) -> Room {
    let cosmetics = state.cosmetics;
    let selected = state.selected.as_ref() == Some(&room.id);
    let unread = room.unread > 0;
    let mut mentions = room.mention_kinds();
    if let Some(&(_, posted)) = posts.get(room.id.as_str()).filter(|_| room.forum) {
        mentions += posted;
    }
    let (badge, badge_kind) = badge_for(mentions);
    let status = if room.direct && room.network == Network::Discord {
        if room.person.is_none() {
            Status::words(i18n::fill(tr("{} members"), &[&room.members]))
        } else {
            Status::activity(&room.activities, room.activity.as_deref())
        }
    } else {
        Status::default()
    };
    // A plugin's name for the row, and its words under a DM's name
    // (`ui.mark_row` `name`, `line`).
    #[cfg(feature = "plugins")]
    let status = match crate::plugin_slots::row_line(state, &room.id) {
        Some(line) if room.direct => Status::words(line),
        _ => status,
    };
    #[cfg(feature = "plugins")]
    let name = crate::plugin_slots::row_name(state, &room.id).unwrap_or_else(|| room.name.clone());
    #[cfg(not(feature = "plugins"))]
    let name = room.name.clone();
    #[cfg(feature = "plugins")]
    let (name_colour, plugin_muted) = (
        crate::plugin_slots::row_colour(state, &room.id),
        crate::plugin_slots::row_muted(state, &room.id),
    );
    #[cfg(not(feature = "plugins"))]
    let (name_colour, plugin_muted) = (None, false);
    Room {
        id: room.id.clone(),
        person: room.person.clone(),
        name,
        name_colour,
        icon: room_icon(room),
        selected,
        unread,
        badge,
        mentions: mentions.total(),
        badge_kind,
        posts: posts
            .get(room.id.as_str())
            .filter(|_| room.forum)
            .map_or_else(String::new, |&(unread, _)| count_badge(unread)),
        muted: (room.muted && !room.voice) || plugin_muted,
        locked: room.locked || room.join_locked,
        voice: room.voice,
        // As Discord's client: not on the open channel, nor where this
        // account may not connect.
        voice_limit: room
            .voice_limit
            .filter(|_| !selected && !room.locked && !room.join_locked),
        direct: room.direct,
        avatar: room.avatar.clone(),
        group_icon: room_group_icon(room),
        // Discord sends the presence of friends and of those sharing a
        // server; anyone else in a one-to-one DM shows offline.
        presence: if room.person.is_some() && room.network == Network::Discord {
            room.presence.or(Some(Presence::Offline))
        } else {
            room.presence
        },
        status,
        decoration: cosmetics
            .decoration(room.decoration.as_deref())
            .map(Arc::from),
        nameplate: room
            .nameplate
            .as_ref()
            .filter(|_| !state.hide_nameplates && room.direct)
            .map(|plate| {
                let palette = plate.colors.map(|colors| colors[usize::from(!dark)]);
                (plate.picture.clone(), palette)
            }),
        style: room
            .direct
            .then(|| {
                crate::looks::name_look(
                    cosmetics.style(room.style.as_deref()),
                    &room.name,
                    false,
                    dark,
                )
            })
            .flatten(),
        tag: cosmetics
            .tag(room.tag.as_ref())
            .map(|tag| (tag.text.clone(), tag.badge.clone())),
        official: room.official,
        wave: room.direct && room.empty && !room.request,
        voice_spot: room
            .person
            .as_deref()
            .filter(|_| room.network == Network::Discord)
            .and_then(|person| spots.get(person))
            .map(|(room, channel, server)| {
                (
                    (*room).to_owned(),
                    (*channel).to_owned(),
                    (*server).to_owned(),
                )
            }),
        call: room.direct && !room.people.is_empty(),
        pinned: room.direct && state.pinned.contains(&room.id),
        typing: room.direct && state.typing_dms.contains(&room.id),
        thread: room.parent.is_some(),
        thread_continues: false,
        has_threads: false,
        people: if room.voice && !room.direct {
            // The channel this account is connected to lists the call's
            // participants while the server lists no one there yet, as
            // Slint's (the preview's "You").
            if room.people.is_empty()
                && state.voice.active()
                && state.voice.room.as_deref() == Some(room.id.as_str())
            {
                state
                    .voice
                    .participants
                    .iter()
                    .map(|person| yapfast_core::chat::VoicePerson {
                        id: person.person.clone(),
                        name: person.user.clone(),
                        avatar: person.avatar.clone(),
                        muted: person.muted,
                        deafened: person.deafened,
                        server_muted: person.server_muted,
                        speaking_blocked: person.speaking_blocked,
                        server_deafened: person.server_deafened,
                        streaming: person.streaming,
                        video: person.video.is_some(),
                        elsewhere: false,
                        ..Default::default()
                    })
                    .collect()
            } else {
                room.people.clone()
            }
        } else {
            Vec::new()
        },
        started: room.voice_started.filter(|_| room.voice && !room.direct),
        chat: !room.direct && room.voice_chat(),
        close: (room.direct && room.network == Network::Discord).then_some(
            if room.person.is_some() {
                tr("Close DM")
            } else {
                "Leave Group"
            },
        ),
    }
}
fn favorite_rows(
    state: &AppState,
    folded: Option<&BTreeSet<String>>,
    filter: &str,
    dark: bool,
) -> Vec<SideRow> {
    let query = filter.to_lowercase();
    let references: HashSet<&str> = state
        .channel_favorites
        .iter()
        .filter(|entry| entry.reference)
        .map(|entry| entry.id.as_str())
        .collect();
    let mut rooms: HashMap<&str, &ChatRoom> = HashMap::new();
    let mut posts = HashMap::new();
    for room in &state.rooms {
        if let Some((_, id)) = discord::parse_room(&room.id)
            && references.contains(id)
        {
            rooms.insert(id, room.as_ref());
        }
        if let Some(parent) = room.parent.as_deref()
            && discord::parse_room(parent).is_some_and(|(_, id)| references.contains(id))
            && (room.unread > 0 || room.mentions > 0)
        {
            let counts = posts
                .entry(parent)
                .or_insert((0_u64, MentionKinds::default()));
            counts.0 += u64::from(room.unread > 0);
            counts.1 += room.mention_kinds();
        }
    }
    let spots = crate::people::voice_spots(state);
    let categories: BTreeSet<&str> = state
        .channel_favorites
        .iter()
        .filter(|entry| entry.category)
        .map(|entry| entry.id.as_str())
        .collect();
    // As Discord's client lists them: the channels in no category first, then
    // each category in its order; in each, voice channels after the rest.
    let mut children: HashMap<&str, Vec<_>> = HashMap::new();
    let mut roots = Vec::new();
    let mut headings = Vec::new();
    for entry in &state.channel_favorites {
        if entry.category {
            headings.push(entry);
        } else if entry.reference && categories.contains(entry.parent.as_str()) {
            children
                .entry(entry.parent.as_str())
                .or_default()
                .push(entry);
        } else {
            roots.push(entry);
        }
    }
    let voice = |entry: &yapfast_core::application::ChannelFavorite| {
        rooms
            .get(entry.id.as_str())
            .is_some_and(|room| room.voice && !room.direct)
    };
    roots.sort_by_key(|entry| (voice(entry), entry.position, &entry.id));
    headings.sort_by_key(|entry| (entry.position, &entry.id));
    for group in children.values_mut() {
        group.sort_by_key(|entry| (voice(entry), entry.position, &entry.id));
    }
    let make_row = |entry: &yapfast_core::application::ChannelFavorite, collapsed: bool| {
        if !entry.reference {
            return None;
        }
        let room = rooms
            .get(entry.id.as_str())
            .copied()
            .filter(|room| !room.locked && !room.request)?;
        // Discord's client names a one-to-one DM by its person, whatever
        // its nickname in Favorites.
        let name = if entry.name.is_empty() || (room.direct && room.person.is_some()) {
            &room.name
        } else {
            &entry.name
        };
        if !name.to_lowercase().contains(&query) {
            return None;
        }
        if collapsed
            && state.selected.as_ref() != Some(&room.id)
            && room.unread == 0
            && room.people.is_empty()
        {
            return None;
        }
        let mut row = room_row(state, room, dark, &posts, &spots);
        row.name.clone_from(name);
        row.close = None;
        Some(SideRow::Room(Box::new(row)))
    };
    let mut rows: Vec<SideRow> = roots
        .into_iter()
        .filter_map(|entry| make_row(entry, false))
        .collect();
    for entry in headings {
        // Local toggles override the saved fold without rewriting categories.
        let collapsed = query.is_empty()
            && (entry.collapsed ^ folded.is_some_and(|set| set.contains(&entry.id)));
        rows.push(SideRow::Heading {
            name: entry.name.clone(),
            fold: entry.id.clone(),
            collapsed,
        });
        if let Some(group) = children.get(entry.id.as_str()) {
            rows.extend(group.iter().filter_map(|entry| make_row(entry, collapsed)));
        }
    }
    if rows.is_empty() {
        rows.push(SideRow::Empty(tr(
            "No Favorites yet. Right-click a Discord channel or DM to add one.",
        )));
    }
    rows
}
