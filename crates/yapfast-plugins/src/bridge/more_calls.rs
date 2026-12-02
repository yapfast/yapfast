//! Round 14b's calls the application carries out, as one variant of
//! [`AppCall`](super::messages::AppCall): [`MoreCall`]. Each knows its method,
//! its capability, whether it needs a gesture and whether Discord answers it.

use yapfast_plugin_api::call::{self, HostCall, HostReturn};
use yapfast_plugin_api::capability::Capability;

/// A round 14b call, its payload checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoreCall {
    /// `messages.suppress_embeds`: hide a message's embeds for everyone, or
    /// show them again, as Discord's own X on an embed does.
    SuppressEmbeds {
        room: String,
        message: String,
        suppress: bool,
    },
    /// `discord.unfurl`: the embeds Discord would make for links, answered
    /// later.
    Unfurl {
        urls: Vec<String>,
    },
    /// `voice.set_person_volume`: how loud someone sounds, 0 to 400 percent.
    SetPersonVolume {
        person: String,
        stream: bool,
        percent: u16,
    },
    /// `voice.person_volume`: how loud someone sounds now.
    PersonVolume {
        person: String,
        stream: bool,
    },
    /// `discord.reaction_users`: who reacted with one emoji.
    ReactionUsers {
        room: String,
        message: String,
        emoji: String,
        burst: bool,
        after: Option<String>,
        limit: u32,
    },
    /// `rooms.overwrites`: a channel's overwrites and the account's access.
    Overwrites {
        room: String,
    },
    /// `rooms.hidden`: the channels of a server the account can't see.
    HiddenRooms {
        server: String,
    },
    /// `relationships.add`: befriend someone by id or username.
    Befriend {
        person: Option<String>,
        username: Option<String>,
    },
    /// `relationships.remove`: unfriend, or ignore or cancel a request.
    Unfriend {
        person: String,
    },
    /// `friends.invites`, `friends.invite_create`, `friends.invites_revoke`.
    FriendInvites,
    FriendInviteCreate,
    FriendInvitesRevoke,
    /// `channels.create`, with Discord's own body for it.
    ChannelCreate {
        server: String,
        body: serde_json::Value,
    },
    /// `channels.delete`.
    ChannelDelete {
        room: String,
    },
    /// `invites.create`.
    InviteCreate {
        room: String,
        max_age: u32,
        max_uses: u32,
        temporary: bool,
    },
    /// `invites.get`.
    InviteGet {
        code: String,
    },
    /// `servers.set_invites_disabled`.
    InvitesDisabled {
        server: String,
        disabled: bool,
    },
    /// `voice.set_camera`.
    Camera {
        on: bool,
    },
    /// `voice.go_live`: a resolution's name and frames a second, or the
    /// person's last; what to share and its sound, or the last picked.
    GoLive {
        resolution: Option<String>,
        fps: Option<u32>,
        source: Option<call::ShareSource>,
        audio: Option<String>,
    },
    /// `voice.stop_live`.
    StopLive,
    /// `messages.pin`: pin a message to its channel, or unpin it.
    Pin {
        room: String,
        message: String,
        pinned: bool,
    },
    /// `composer.reply_ping`: the reply bar's @ in a room.
    ComposerReplyPing(call::ComposerReplyPing),
    /// `people.platforms`: where people are signed in, the ids bare.
    PeoplePlatforms(call::PeoplePlatforms),
    /// `ui.link_options`: how links open while the plugin runs.
    UiLinkOptions(call::UiLinkOptions),
    /// `voice.decline`: the ringing room to decline.
    VoiceDecline(call::VoiceDecline),
    /// `voice.ignore_call`: a room whose calls stay quiet here, or not.
    VoiceIgnoreCall(call::VoiceIgnoreCall),
    /// `ui.open_page`: one of Yapfast's pages, checked to be one.
    UiOpenPage(call::UiOpenPage),
    /// `privacy.request`: the plugin's say in streamer mode, its reason cut
    /// to [`call::PrivacyRequest::REASON`] characters.
    PrivacyRequest(call::PrivacyRequest),
    /// `privacy.state`: streamer mode as it is.
    PrivacyState(call::PrivacyState),
    /// `ui.hide_parts`: the parts to hide, by id, at most 64; the
    /// application checks the ids.
    UiHideParts(call::UiHideParts),
    /// `ui.set_colors`: colours by token, at most 64; the application checks
    /// the tokens and values.
    UiSetColors(call::UiSetColors),
    /// `ui.colors`: the person's theme's colours.
    UiColors(call::UiColors),
    /// `presence.idle_options`: when idle shows and whether it stays, the
    /// minutes within a day.
    PresenceIdleOptions(call::PresenceIdleOptions),
    /// `presence.wake`: an idle the plugin kept lets go.
    PresenceWake(call::PresenceWake),
    /// `ui.set_tabs`: the plugin's tab strip, checked (ids, lengths, the
    /// closed lists); the application reads the rooms it names.
    UiSetTabs(call::UiSetTabs),
    /// `ui.clear_tabs`.
    UiClearTabs(call::UiClearTabs),
    /// `ui.set_column`: the plugin's column by the rail, checked.
    UiSetColumn(call::UiSetColumn),
    /// `ui.clear_column`.
    UiClearColumn(call::UiClearColumn),
    /// `ui.open_folder`: a folder of the rail to open or close.
    UiOpenFolder(call::UiOpenFolder),
    /// `voice.soundboard_play`: a soundboard sound into the call, its id and
    /// its server's bare.
    VoiceSoundboardPlay(call::VoiceSoundboardPlay),
    /// `audio.play_builtin`: one of the app's sounds, its `sound` already the
    /// event of `SOUND_EVENTS` it names.
    AudioPlayBuiltin(call::AudioPlayBuiltin),
    /// `ui.focus_beside`: where typing goes, checked to be one of three.
    UiFocusBeside(call::UiFocusBeside),
    /// `ui.mark_beside`: the split's dot, on or off.
    UiMarkBeside(call::UiMarkBeside),
    /// `ui.fold_panes`: each pane's fold, its widths and times in range.
    UiFoldPanes(call::UiFoldPanes),
    /// `ui.pin_pane`: a pane, checked to be one, pinned or not.
    UiPinPane(call::UiPinPane),
    /// `spotify.set_overrides`: the three switches.
    SpotifySetOverrides(call::SpotifySetOverrides),
}

/// The methods [`MoreCall`] carries.
const METHODS: &[&str] = &[
    call::method::MESSAGES_SUPPRESS_EMBEDS,
    call::method::DISCORD_UNFURL,
    call::method::MESSAGES_PIN,
    call::method::VOICE_SET_PERSON_VOLUME,
    call::method::VOICE_PERSON_VOLUME,
    call::method::DISCORD_REACTION_USERS,
    call::method::ROOMS_OVERWRITES,
    call::method::ROOMS_HIDDEN,
    call::method::RELATIONSHIPS_ADD,
    call::method::RELATIONSHIPS_REMOVE,
    call::method::FRIENDS_INVITES,
    call::method::FRIENDS_INVITE_CREATE,
    call::method::FRIENDS_INVITES_REVOKE,
    call::method::CHANNELS_CREATE,
    call::method::CHANNELS_DELETE,
    call::method::INVITES_CREATE,
    call::method::INVITES_GET,
    call::method::SERVERS_SET_INVITES_DISABLED,
    call::method::VOICE_SET_CAMERA,
    call::method::VOICE_GO_LIVE,
    call::method::VOICE_STOP_LIVE,
    call::method::COMPOSER_REPLY_PING,
    call::method::PEOPLE_PLATFORMS,
    call::method::UI_LINK_OPTIONS,
    call::method::VOICE_DECLINE,
    call::method::VOICE_IGNORE_CALL,
    call::method::UI_OPEN_PAGE,
    call::method::PRIVACY_REQUEST,
    call::method::PRIVACY_STATE,
    call::method::UI_HIDE_PARTS,
    call::method::UI_SET_COLORS,
    call::method::UI_COLORS,
    call::method::PRESENCE_IDLE_OPTIONS,
    call::method::PRESENCE_WAKE,
    call::method::UI_SET_TABS,
    call::method::UI_CLEAR_TABS,
    call::method::UI_SET_COLUMN,
    call::method::UI_CLEAR_COLUMN,
    call::method::UI_OPEN_FOLDER,
    call::method::VOICE_SOUNDBOARD_PLAY,
    call::method::AUDIO_PLAY_BUILTIN,
    call::method::UI_FOCUS_BESIDE,
    call::method::UI_MARK_BESIDE,
    call::method::UI_FOLD_PANES,
    call::method::UI_PIN_PANE,
    call::method::SPOTIFY_SET_OVERRIDES,
];

/// The host a link names, in lowercase, as a manifest's `network` list is
/// matched: `http` or `https`, no user name before it, no port after it.
/// `None` for a link whose host isn't plain (a user name, an address in
/// brackets), which no listed host matches.
fn link_host(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains(['@', '[', ']', '\\']) {
        return None;
    }
    let host = authority.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Why `discord.unfurl` may not ask about one of `urls` through the hosts the
/// manifest lists, or `None` when it may: `network` declared and every link's
/// host on the manifest's `network` list, as `http.fetch` reaches. Discord's
/// servers fetch each link as the account, so a link is a request out with
/// whatever its address carries.
pub fn unlisted_link(
    permissions: &yapfast_plugin_api::capability::Permissions,
    urls: &[String],
) -> Option<String> {
    if !permissions.allows(Capability::Network) {
        return Some(
            "`discord.unfurl` has Discord's servers open the links as you, so it needs \
             `network` and the links' hosts in the manifest's `network` list, as `http.fetch` \
             does, or `net.any`"
                .to_owned(),
        );
    }
    urls.iter().find_map(|url| {
        let listed = link_host(url).is_some_and(|host| {
            permissions
                .network
                .iter()
                .any(|pattern| pattern.matches(&host))
        });
        (!listed).then(|| {
            format!(
                "`{url}` isn't on a host this plugin's manifest lists in `network`; \
                 `discord.unfurl` reaches the listed hosts, as `http.fetch` does, or any \
                 host with `net.any`"
            )
        })
    })
}

/// Whether `method` is one of them.
pub fn is_method(method: &str) -> bool {
    METHODS.contains(&method)
}

/// One of a strip's tabs or bookmarks, checked: an id of its own, words on
/// one line, a known icon or picture address, a colour that is one.
fn check_tab(tab: &call::TabView, kind: &str, seen: &mut Vec<String>) -> Result<(), String> {
    if tab.id.is_empty() || tab.id.len() > call::TabView::ID_BYTES {
        return Err(format!(
            "a {kind}'s id is 1 to {} bytes",
            call::TabView::ID_BYTES
        ));
    }
    if seen.contains(&tab.id) {
        return Err(format!("two {kind}s share the id `{}`", tab.id));
    }
    seen.push(tab.id.clone());
    if tab.label.chars().count() > call::TabView::LABEL_CHARS {
        return Err(format!(
            "a {kind}'s label is at most {} characters",
            call::TabView::LABEL_CHARS
        ));
    }
    yapfast_plugin_api::text::check(&tab.label)
        .map_err(|why| format!("a {kind}'s label: {why}"))?;
    if let Some(tooltip) = &tab.tooltip {
        if tooltip.chars().count() > call::TabView::TOOLTIP_CHARS {
            return Err(format!(
                "a {kind}'s tooltip is at most {} characters",
                call::TabView::TOOLTIP_CHARS
            ));
        }
        yapfast_plugin_api::text::check(tooltip)
            .map_err(|why| format!("a {kind}'s tooltip: {why}"))?;
    }
    if let Some(icon) = &tab.icon
        && !icon.starts_with("https://")
        && !crate::ui::ICONS.contains(&icon.as_str())
    {
        return Err(format!(
            "a {kind}'s icon is one of the kit's icons or an https address, not `{icon}`"
        ));
    }
    yapfast_plugin_api::text::check_colour(&format!("a {kind}'s colour"), tab.colour.as_deref())?;
    if tab.label.trim().is_empty() && tab.room.is_none() && tab.icon.is_none() {
        return Err(format!("a {kind} needs a label, a room or an icon"));
    }
    Ok(())
}

/// A whole strip, checked.
fn check_tabs(asked: &call::UiSetTabs) -> Result<(), String> {
    if asked.tabs.len() > call::UiSetTabs::MOST {
        return Err(format!(
            "a strip holds at most {} tabs",
            call::UiSetTabs::MOST
        ));
    }
    if asked.bookmarks.len() > call::UiSetTabs::MOST {
        return Err(format!(
            "a strip holds at most {} bookmarks",
            call::UiSetTabs::MOST
        ));
    }
    let mut seen = Vec::new();
    for tab in &asked.tabs {
        check_tab(tab, "tab", &mut seen)?;
    }
    let mut seen = Vec::new();
    for bookmark in &asked.bookmarks {
        check_tab(bookmark, "bookmark", &mut seen)?;
    }
    if asked.tabs.iter().filter(|tab| tab.active).count() > 1 {
        return Err("one tab is active at a time".to_owned());
    }
    if let Some(position) = &asked.position
        && !call::UiSetTabs::POSITIONS.contains(&position.as_str())
    {
        return Err(format!(
            "the strip's position is one of {}, not `{position}`",
            call::UiSetTabs::POSITIONS.join(", ")
        ));
    }
    if let Some(numbers) = &asked.numbers
        && !call::UiSetTabs::NUMBERS.contains(&numbers.as_str())
    {
        return Err(format!(
            "the tab numbers go one of {}, not `{numbers}`",
            call::UiSetTabs::NUMBERS.join(", ")
        ));
    }
    if let Some(percent) = asked.width_percent
        && !call::UiSetTabs::WIDTH_PERCENT.contains(&percent)
    {
        return Err(format!(
            "a tab's width is {} to {} percent",
            call::UiSetTabs::WIDTH_PERCENT.start(),
            call::UiSetTabs::WIDTH_PERCENT.end()
        ));
    }
    Ok(())
}

/// A whole column, checked: known kinds, an id where the kind needs one,
/// short words, a known icon or picture address.
fn check_column(asked: &call::UiSetColumn) -> Result<(), String> {
    if asked.items.len() > call::UiSetColumn::MOST {
        return Err(format!(
            "a column holds at most {} entries",
            call::UiSetColumn::MOST
        ));
    }
    for item in &asked.items {
        if !call::ColumnItem::KINDS.contains(&item.kind.as_str()) {
            return Err(format!(
                "an entry's kind is one of {}, not `{}`",
                call::ColumnItem::KINDS.join(", "),
                item.kind
            ));
        }
        let id = item.id.as_deref().unwrap_or_default();
        if item.kind != "divider" && (id.is_empty() || id.len() > call::ColumnItem::ID_BYTES) {
            return Err(format!(
                "a {} entry's id is 1 to {} bytes",
                item.kind,
                call::ColumnItem::ID_BYTES
            ));
        }
        if let Some(label) = &item.label {
            if label.chars().count() > call::ColumnItem::LABEL_CHARS {
                return Err(format!(
                    "an entry's label is at most {} characters",
                    call::ColumnItem::LABEL_CHARS
                ));
            }
            yapfast_plugin_api::text::check(label)
                .map_err(|why| format!("an entry's label: {why}"))?;
        }
        if let Some(badge) = &item.badge
            && badge.chars().count() > call::ColumnItem::BADGE_CHARS
        {
            return Err(format!(
                "an entry's badge is at most {} characters",
                call::ColumnItem::BADGE_CHARS
            ));
        }
        if let Some(tooltip) = &item.tooltip {
            if tooltip.chars().count() > call::ColumnItem::TOOLTIP_CHARS {
                return Err(format!(
                    "an entry's tooltip is at most {} characters",
                    call::ColumnItem::TOOLTIP_CHARS
                ));
            }
            yapfast_plugin_api::text::check(tooltip)
                .map_err(|why| format!("an entry's tooltip: {why}"))?;
        }
        if let Some(icon) = &item.icon
            && !icon.starts_with("https://")
            && !crate::ui::ICONS.contains(&icon.as_str())
        {
            return Err(format!(
                "an entry's icon is one of the kit's icons or an https address, not `{icon}`"
            ));
        }
        yapfast_plugin_api::text::check_colour("an entry's colour", item.colour.as_deref())?;
        if item.kind == "item" && item.label.as_deref().unwrap_or_default().trim().is_empty() {
            return Err("an item entry needs a label".to_owned());
        }
    }
    Ok(())
}

fn wrong(method: &str, error: serde_json::Error) -> HostReturn {
    HostReturn::Error {
        message: format!("`{method}` was given a payload it can't read: {error}"),
    }
}

/// The call, or the answer that says why it isn't one.
pub fn parse(method: &str, request: &HostCall) -> Result<MoreCall, HostReturn> {
    match method {
        call::method::MESSAGES_SUPPRESS_EMBEDS => request
            .parse::<call::SuppressEmbeds>()
            .map(|asked| MoreCall::SuppressEmbeds {
                room: asked.room,
                message: asked.message,
                suppress: asked.suppress,
            })
            .map_err(|error| wrong(method, error)),
        call::method::DISCORD_UNFURL => {
            let asked = request
                .parse::<call::Unfurl>()
                .map_err(|error| wrong(method, error))?;
            if asked.urls.is_empty() || asked.urls.len() > call::Unfurl::URLS {
                return Err(HostReturn::Error {
                    message: format!("`discord.unfurl` takes 1 to {} links", call::Unfurl::URLS),
                });
            }
            if let Some(url) = asked.urls.iter().find(|url| {
                !(url.starts_with("https://") || url.starts_with("http://")) || url.len() > 2048
            }) {
                return Err(HostReturn::Error {
                    message: format!("`{url}` isn't a web link"),
                });
            }
            Ok(MoreCall::Unfurl { urls: asked.urls })
        }
        call::method::VOICE_SET_PERSON_VOLUME => {
            let asked = request
                .parse::<call::PersonVolume>()
                .map_err(|error| wrong(method, error))?;
            if asked.percent > 400 {
                return Err(HostReturn::Error {
                    message: "a person's volume is 0 to 400 percent, as Yapfast's slider goes"
                        .to_owned(),
                });
            }
            Ok(MoreCall::SetPersonVolume {
                person: asked.person,
                stream: asked.stream,
                percent: asked.percent,
            })
        }
        call::method::VOICE_PERSON_VOLUME => request
            .parse::<call::PersonVolumeGet>()
            .map(|asked| MoreCall::PersonVolume {
                person: asked.person,
                stream: asked.stream,
            })
            .map_err(|error| wrong(method, error)),
        call::method::DISCORD_REACTION_USERS => {
            let asked = request
                .parse::<call::ReactionUsers>()
                .map_err(|error| wrong(method, error))?;
            if asked.emoji.trim().is_empty() || asked.emoji.len() > 128 {
                return Err(HostReturn::Error {
                    message: "`discord.reaction_users` needs the emoji, as Discord writes it"
                        .to_owned(),
                });
            }
            Ok(MoreCall::ReactionUsers {
                room: asked.room,
                message: asked.message,
                emoji: asked.emoji,
                burst: asked.burst,
                after: asked.after,
                limit: asked.limit.unwrap_or(100).clamp(1, 100),
            })
        }
        call::method::ROOMS_OVERWRITES => request
            .parse::<call::RoomOverwrites>()
            .map(|asked| MoreCall::Overwrites { room: asked.room })
            .map_err(|error| wrong(method, error)),
        call::method::ROOMS_HIDDEN => request
            .parse::<call::HiddenRooms>()
            .map(|asked| MoreCall::HiddenRooms {
                server: asked.server,
            })
            .map_err(|error| wrong(method, error)),
        call::method::RELATIONSHIPS_ADD => {
            let asked = request
                .parse::<call::RelationshipAdd>()
                .map_err(|error| wrong(method, error))?;
            if asked.person.is_none() == asked.username.is_none() {
                return Err(HostReturn::Error {
                    message: "`relationships.add` takes a `person` or a `username`, one of them"
                        .to_owned(),
                });
            }
            Ok(MoreCall::Befriend {
                person: asked.person,
                username: asked.username,
            })
        }
        call::method::RELATIONSHIPS_REMOVE => request
            .parse::<call::RelationshipRemove>()
            .map(|asked| MoreCall::Unfriend {
                person: asked.person,
            })
            .map_err(|error| wrong(method, error)),
        call::method::FRIENDS_INVITES => Ok(MoreCall::FriendInvites),
        call::method::FRIENDS_INVITE_CREATE => Ok(MoreCall::FriendInviteCreate),
        call::method::FRIENDS_INVITES_REVOKE => Ok(MoreCall::FriendInvitesRevoke),
        call::method::CHANNELS_CREATE => {
            let asked = request
                .parse::<call::ChannelCreate>()
                .map_err(|error| wrong(method, error))?;
            channel_create(asked)
        }
        call::method::CHANNELS_DELETE => request
            .parse::<call::ChannelDelete>()
            .map(|asked| MoreCall::ChannelDelete { room: asked.room })
            .map_err(|error| wrong(method, error)),
        call::method::INVITES_CREATE => request
            .parse::<call::InviteCreate>()
            .map(|asked| MoreCall::InviteCreate {
                room: asked.room,
                max_age: asked.max_age,
                max_uses: asked.max_uses,
                temporary: asked.temporary,
            })
            .map_err(|error| wrong(method, error)),
        call::method::INVITES_GET => {
            let asked = request
                .parse::<call::InviteGet>()
                .map_err(|error| wrong(method, error))?;
            let code = asked
                .code
                .trim()
                .trim_start_matches("https://")
                .trim_start_matches("discord.gg/")
                .trim_start_matches("discord.com/invite/")
                .to_owned();
            if code.is_empty() || code.len() > 64 || code.contains(['/', '?', '#']) {
                return Err(HostReturn::Error {
                    message: format!("`{}` isn't an invite's code", asked.code),
                });
            }
            Ok(MoreCall::InviteGet { code })
        }
        call::method::SERVERS_SET_INVITES_DISABLED => request
            .parse::<call::InvitesDisabled>()
            .map(|asked| MoreCall::InvitesDisabled {
                server: asked.server,
                disabled: asked.disabled,
            })
            .map_err(|error| wrong(method, error)),
        call::method::VOICE_SET_CAMERA => request
            .parse::<call::SetCamera>()
            .map(|asked| MoreCall::Camera { on: asked.on })
            .map_err(|error| wrong(method, error)),
        call::method::VOICE_GO_LIVE => {
            let asked = request
                .parse::<call::GoLive>()
                .map_err(|error| wrong(method, error))?;
            if let Some(resolution) = &asked.resolution
                && !["480", "720", "1080", "1440", "source"].contains(&resolution.as_str())
            {
                return Err(HostReturn::Error {
                    message: format!(
                        "`{resolution}` isn't a resolution: 480, 720, 1080, 1440 or source"
                    ),
                });
            }
            if asked.fps.is_some_and(|fps| !(1..=120).contains(&fps)) {
                return Err(HostReturn::Error {
                    message: "a stream's fps is 1 to 120, as the encoder takes it".to_owned(),
                });
            }
            if let Some(source) = &asked.source
                && !call::ShareSource::KINDS.contains(&source.kind.as_str())
            {
                return Err(HostReturn::Error {
                    message: format!("`{}` isn't a source: screen, window or camera", source.kind),
                });
            }
            if let Some(audio) = &asked.audio
                && !call::ShareSource::AUDIO.contains(&audio.as_str())
            {
                return Err(HostReturn::Error {
                    message: format!("`{audio}` isn't a share's sound: all, off or window"),
                });
            }
            if asked.audio.as_deref() == Some("window")
                && asked
                    .source
                    .as_ref()
                    .is_none_or(|source| source.kind != "window")
            {
                return Err(HostReturn::Error {
                    message: "a window's sound goes with a window's share: give a window source"
                        .to_owned(),
                });
            }
            Ok(MoreCall::GoLive {
                resolution: asked.resolution,
                fps: asked.fps,
                source: asked.source,
                audio: asked.audio,
            })
        }
        call::method::VOICE_STOP_LIVE => Ok(MoreCall::StopLive),
        call::method::MESSAGES_PIN => request
            .parse::<call::PinMessage>()
            .map(|asked| MoreCall::Pin {
                room: asked.room,
                message: asked.message,
                pinned: asked.pinned,
            })
            .map_err(|error| wrong(method, error)),
        call::method::COMPOSER_REPLY_PING => request
            .parse::<call::ComposerReplyPing>()
            .map(MoreCall::ComposerReplyPing)
            .map_err(|error| wrong(method, error)),
        call::method::PEOPLE_PLATFORMS => {
            let mut asked = request
                .parse::<call::PeoplePlatforms>()
                .map_err(|error| wrong(method, error))?;
            if asked.people.len() > call::PeoplePlatforms::MOST {
                return Err(HostReturn::Error {
                    message: format!(
                        "`people.platforms` takes at most {} people at once",
                        call::PeoplePlatforms::MOST
                    ),
                });
            }
            for person in &mut asked.people {
                *person = person.strip_prefix("discord:").unwrap_or(person).to_owned();
            }
            Ok(MoreCall::PeoplePlatforms(asked))
        }
        call::method::UI_LINK_OPTIONS => request
            .parse::<call::UiLinkOptions>()
            .map(MoreCall::UiLinkOptions)
            .map_err(|error| wrong(method, error)),
        call::method::VOICE_DECLINE => {
            let asked = request
                .parse::<call::VoiceDecline>()
                .map_err(|error| wrong(method, error))?;
            if asked.room.is_empty() {
                return Err(HostReturn::Error {
                    message: "`voice.decline` names the ringing room".to_owned(),
                });
            }
            Ok(MoreCall::VoiceDecline(asked))
        }
        call::method::VOICE_IGNORE_CALL => {
            let asked = request
                .parse::<call::VoiceIgnoreCall>()
                .map_err(|error| wrong(method, error))?;
            if asked.room.is_empty() {
                return Err(HostReturn::Error {
                    message: "`voice.ignore_call` names the room whose calls stay quiet".to_owned(),
                });
            }
            Ok(MoreCall::VoiceIgnoreCall(asked))
        }
        call::method::UI_OPEN_PAGE => {
            let asked = request
                .parse::<call::UiOpenPage>()
                .map_err(|error| wrong(method, error))?;
            if !asked.known() {
                return Err(HostReturn::Error {
                    message: format!(
                        "`{}` isn't a page Yapfast has: one of {}, or settings/<section>",
                        asked.page,
                        call::UiOpenPage::PAGES.join(", ")
                    ),
                });
            }
            Ok(MoreCall::UiOpenPage(asked))
        }
        call::method::PRIVACY_REQUEST => {
            let mut asked = request
                .parse::<call::PrivacyRequest>()
                .map_err(|error| wrong(method, error))?;
            // A reason is a line in Settings: cut, not refused.
            if let Some(reason) = asked.reason.as_mut() {
                let trimmed = reason.trim();
                *reason = trimmed.chars().take(call::PrivacyRequest::REASON).collect();
            }
            asked.reason = asked.reason.filter(|reason| !reason.is_empty());
            Ok(MoreCall::PrivacyRequest(asked))
        }
        call::method::PRIVACY_STATE => request
            .parse::<call::PrivacyState>()
            .map(MoreCall::PrivacyState)
            .map_err(|error| wrong(method, error)),
        call::method::UI_HIDE_PARTS => {
            let asked: call::UiHideParts = request.parse().map_err(|error| wrong(method, error))?;
            if asked.parts.len() > call::UiHideParts::MAX_PARTS {
                return Err(HostReturn::Error {
                    message: format!(
                        "a plugin hides at most {} parts at once",
                        call::UiHideParts::MAX_PARTS
                    ),
                });
            }
            Ok(MoreCall::UiHideParts(asked))
        }
        call::method::UI_SET_COLORS => {
            let asked: call::UiSetColors = request.parse().map_err(|error| wrong(method, error))?;
            if asked.colors.len() > crate::ui::COLOURS.len() {
                return Err(HostReturn::Error {
                    message: format!(
                        "Yapfast has {} colours; a plugin sets at most those",
                        crate::ui::COLOURS.len()
                    ),
                });
            }
            Ok(MoreCall::UiSetColors(asked))
        }
        call::method::UI_COLORS => request
            .parse::<call::UiColors>()
            .map(MoreCall::UiColors)
            .map_err(|error| wrong(method, error)),
        call::method::PRESENCE_IDLE_OPTIONS => {
            let asked: call::PresenceIdleOptions =
                request.parse().map_err(|error| wrong(method, error))?;
            if asked
                .after_minutes
                .is_some_and(|minutes| minutes > call::PresenceIdleOptions::MAX_MINUTES)
            {
                return Err(HostReturn::Error {
                    message: format!(
                        "after_minutes is 0 (never idle) to {}",
                        call::PresenceIdleOptions::MAX_MINUTES
                    ),
                });
            }
            Ok(MoreCall::PresenceIdleOptions(asked))
        }
        call::method::PRESENCE_WAKE => request
            .parse::<call::PresenceWake>()
            .map(MoreCall::PresenceWake)
            .map_err(|error| wrong(method, error)),
        call::method::UI_SET_TABS => {
            let asked: call::UiSetTabs = request.parse().map_err(|error| wrong(method, error))?;
            check_tabs(&asked).map_err(|message| HostReturn::Error { message })?;
            Ok(MoreCall::UiSetTabs(asked))
        }
        call::method::UI_CLEAR_TABS => request
            .parse::<call::UiClearTabs>()
            .map(MoreCall::UiClearTabs)
            .map_err(|error| wrong(method, error)),
        call::method::UI_SET_COLUMN => {
            let asked: call::UiSetColumn = request.parse().map_err(|error| wrong(method, error))?;
            check_column(&asked).map_err(|message| HostReturn::Error { message })?;
            Ok(MoreCall::UiSetColumn(asked))
        }
        call::method::UI_CLEAR_COLUMN => request
            .parse::<call::UiClearColumn>()
            .map(MoreCall::UiClearColumn)
            .map_err(|error| wrong(method, error)),
        call::method::UI_OPEN_FOLDER => {
            let asked: call::UiOpenFolder =
                request.parse().map_err(|error| wrong(method, error))?;
            if asked.folder.is_empty() || asked.folder.len() > call::UiOpenFolder::ID_BYTES {
                return Err(HostReturn::Error {
                    message: format!(
                        "a folder's id is 1 to {} bytes",
                        call::UiOpenFolder::ID_BYTES
                    ),
                });
            }
            Ok(MoreCall::UiOpenFolder(asked))
        }
        call::method::VOICE_SOUNDBOARD_PLAY => {
            let mut asked = request
                .parse::<call::VoiceSoundboardPlay>()
                .map_err(|error| wrong(method, error))?;
            let snowflake = |id: &str| {
                !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())
            };
            if !snowflake(&asked.sound) {
                return Err(HostReturn::Error {
                    message: format!("`{}` isn't a soundboard sound's id", asked.sound),
                });
            }
            if let Some(server) = asked.server.as_mut() {
                // A plugin that kept `discord:<guild>` names the same server.
                if let Some(bare) = server.strip_prefix("discord:") {
                    *server = bare.to_owned();
                }
                if !snowflake(server) {
                    return Err(HostReturn::Error {
                        message: format!("`{server}` isn't a server's id"),
                    });
                }
            }
            Ok(MoreCall::VoiceSoundboardPlay(asked))
        }
        call::method::AUDIO_PLAY_BUILTIN => {
            let mut asked = request
                .parse::<call::AudioPlayBuiltin>()
                .map_err(|error| wrong(method, error))?;
            let Some(event) = yapfast_plugin_api::account::builtin_sound(&asked.sound) else {
                return Err(HostReturn::Error {
                    message: format!(
                        "`{}` isn't one of the sounds Yapfast plays: {}, or Discord's {}",
                        asked.sound,
                        yapfast_plugin_api::account::SOUND_EVENTS.join(", "),
                        yapfast_plugin_api::account::DISCORD_SOUNDS
                            .iter()
                            .map(|(name, _)| *name)
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                });
            };
            asked.sound = event.to_owned();
            Ok(MoreCall::AudioPlayBuiltin(asked))
        }
        call::method::UI_FOCUS_BESIDE => {
            let asked: call::UiFocusBeside =
                request.parse().map_err(|error| wrong(method, error))?;
            if !call::UiFocusBeside::TO.contains(&asked.to.as_str()) {
                return Err(HostReturn::Error {
                    message: format!(
                        "typing goes `beside`, to `main` or to the `other` side, not `{}`",
                        asked.to
                    ),
                });
            }
            Ok(MoreCall::UiFocusBeside(asked))
        }
        call::method::UI_MARK_BESIDE => request
            .parse::<call::UiMarkBeside>()
            .map(MoreCall::UiMarkBeside)
            .map_err(|error| wrong(method, error)),
        call::method::UI_FOLD_PANES => {
            let asked: call::UiFoldPanes = request.parse().map_err(|error| wrong(method, error))?;
            for (pane, fold) in [("sidebar", &asked.sidebar), ("members", &asked.members)] {
                if let Some(message) = fold.as_ref().and_then(|fold| fold.refusal(pane)) {
                    return Err(HostReturn::Error { message });
                }
            }
            Ok(MoreCall::UiFoldPanes(asked))
        }
        call::method::UI_PIN_PANE => {
            let asked: call::UiPinPane = request.parse().map_err(|error| wrong(method, error))?;
            if !matches!(asked.pane.as_str(), "sidebar" | "members") {
                return Err(HostReturn::Error {
                    message: format!(
                        "the panes are `sidebar` and `members`, not `{}`",
                        asked.pane
                    ),
                });
            }
            Ok(MoreCall::UiPinPane(asked))
        }
        call::method::SPOTIFY_SET_OVERRIDES => request
            .parse::<call::SpotifySetOverrides>()
            .map(MoreCall::SpotifySetOverrides)
            .map_err(|error| wrong(method, error)),
        _ => Err(HostReturn::Unsupported),
    }
}

/// `channels.create`'s body as Discord takes it, or why it isn't one.
fn channel_create(asked: call::ChannelCreate) -> Result<MoreCall, HostReturn> {
    let refuse = |message: String| Err(HostReturn::Error { message });
    let name = asked.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return refuse("a channel's name is 1 to 100 characters".to_owned());
    }
    let kind = match asked.kind.as_str() {
        "text" => 0,
        "voice" => 2,
        "category" => 4,
        "announcement" => 5,
        "stage" => 13,
        "forum" => 15,
        other => {
            return refuse(format!(
                "`{other}` isn't a channel kind: text, voice, category, announcement, stage or forum"
            ));
        }
    };
    let mut overwrites = Vec::new();
    for overwrite in &asked.overwrites {
        let kind = match overwrite.kind.as_str() {
            "role" => 0,
            "member" => 1,
            other => {
                return refuse(format!(
                    "an overwrite's kind is role or member, not `{other}`"
                ));
            }
        };
        if overwrite.allow.parse::<u64>().is_err() || overwrite.deny.parse::<u64>().is_err() {
            return refuse(
                "an overwrite's allow and deny are bit fields as decimal strings".to_owned(),
            );
        }
        overwrites.push(serde_json::json!({
            "id": overwrite.id, "type": kind, "allow": overwrite.allow, "deny": overwrite.deny,
        }));
    }
    let mut body = serde_json::json!({ "name": name, "type": kind });
    if let Some(parent) = asked.parent.filter(|_| kind != 4) {
        body["parent_id"] =
            serde_json::Value::String(parent.rsplit(':').next().unwrap_or(&parent).to_owned());
    }
    if let Some(topic) = asked.topic {
        body["topic"] = serde_json::Value::String(topic);
    }
    if !overwrites.is_empty() {
        body["permission_overwrites"] = serde_json::Value::Array(overwrites);
    }
    Ok(MoreCall::ChannelCreate {
        server: asked.server,
        body,
    })
}

impl MoreCall {
    /// The capability it needs.
    pub fn capability(&self) -> Option<Capability> {
        match self {
            // One of the app's sounds is a sound the plugin plays.
            MoreCall::AudioPlayBuiltin(_) => Some(Capability::AudioPlay),
            MoreCall::VoiceSoundboardPlay(_) => Some(Capability::VoiceSoundboard),
            // Folding and pinning panes change the window's layout, as
            // hiding a part does.
            MoreCall::UiPinPane(_) | MoreCall::UiFoldPanes(_) => Some(Capability::UiModify),
            // A dot by a room's name is a mark on it, as a row's are.
            MoreCall::UiMarkBeside(_) => Some(Capability::ChannelsDecorate),
            // Moving typing between two composers of the person's own is a
            // navigation, behind their gesture.
            MoreCall::UiFocusBeside(_) => None,
            MoreCall::SpotifySetOverrides(_) => Some(Capability::SpotifyOverrides),
            MoreCall::UiOpenFolder(_) => Some(Capability::UiModify),
            // A strip over the conversation and a column by the rail change
            // the window's layout, as hiding a part does.
            MoreCall::UiClearColumn(_)
            | MoreCall::UiSetColumn(_)
            | MoreCall::UiClearTabs(_)
            | MoreCall::UiSetTabs(_) => Some(Capability::UiModify),
            MoreCall::PresenceWake(_) | MoreCall::PresenceIdleOptions(_) => {
                Some(Capability::PresenceWrite)
            }
            // The theme's colours are on every screen: reading them costs
            // nobody anything.
            MoreCall::UiColors(_) => None,
            MoreCall::UiSetColors(_) | MoreCall::UiHideParts(_) => Some(Capability::UiModify),
            // Opening a page is a navigation: a click's, or startup.open's
            // once at start (`session_calls`), as `discord.open_room` is.
            MoreCall::UiOpenPage(_) => None,
            MoreCall::VoiceIgnoreCall(_) | MoreCall::VoiceDecline(_) => {
                Some(Capability::VoiceControl)
            }
            // Whether streamer mode is on is told to every plugin.
            MoreCall::PrivacyState(_) => None,
            // Keeping it off shows on stream what it hides: a capability of
            // its own. Holding it on, or taking the say back, changes only
            // how the window looks.
            MoreCall::PrivacyRequest(asked) if asked.on == Some(false) => {
                Some(Capability::PrivacyOverride)
            }
            MoreCall::PrivacyRequest(_) => Some(Capability::UiModify),
            MoreCall::UiLinkOptions(_) => Some(Capability::UiModify),
            MoreCall::PeoplePlatforms(_) => Some(Capability::PeopleRead),
            MoreCall::ComposerReplyPing(_) => Some(Capability::MessagesIntercept),
            // As an edit is: the person's own message, or one they may
            // manage, which Discord's permissions decide.
            MoreCall::SuppressEmbeds { .. } | MoreCall::Pin { .. } => {
                Some(Capability::MessagesSend)
            }
            MoreCall::ReactionUsers { .. } => Some(Capability::MessagesRead),
            // Discord's servers fetch each link, as the account: a request
            // out by another road, so it reaches what `http.fetch` reaches
            // (`network` and the listed hosts, or `net.any`), checked again
            // link by link in `session_calls`.
            MoreCall::Unfurl { .. } => Some(Capability::Network),
            MoreCall::SetPersonVolume { .. } => Some(Capability::VoiceControl),
            // The camera and the screen show what is around the person: each
            // a permission of its own. Turning them off and stopping takes
            // nothing, and `voice.control` still does it (`also_allowed_by`).
            MoreCall::Camera { .. } => Some(Capability::VoiceCamera),
            MoreCall::GoLive {
                source: Some(source),
                ..
            } if source.kind == "camera" => Some(Capability::VoiceCamera),
            MoreCall::GoLive { .. } | MoreCall::StopLive => Some(Capability::VoiceScreen),
            MoreCall::Overwrites { .. } | MoreCall::HiddenRooms { .. } => {
                Some(Capability::ServersRead)
            }
            MoreCall::Befriend { .. }
            | MoreCall::Unfriend { .. }
            | MoreCall::FriendInvites
            | MoreCall::FriendInviteCreate
            | MoreCall::FriendInvitesRevoke => Some(Capability::RelationshipsWrite),
            MoreCall::ChannelCreate { .. }
            | MoreCall::ChannelDelete { .. }
            | MoreCall::InviteCreate { .. }
            | MoreCall::InvitesDisabled { .. } => Some(Capability::ServersManage),
            MoreCall::InviteGet { .. } => Some(Capability::ServersRead),
            MoreCall::PersonVolume { .. } => Some(Capability::VoiceRead),
        }
    }

    /// Another capability that does as well as [`Self::capability`]:
    /// `voice.control` turns the camera off and stops a share, as it did
    /// before the camera and the screen were split from it, and `net.any`
    /// reaches any host an unfurl names.
    pub fn also_allowed_by(&self) -> Option<Capability> {
        match self {
            MoreCall::Camera { on: false } | MoreCall::StopLive => Some(Capability::VoiceControl),
            MoreCall::Unfurl { .. } => Some(Capability::NetAny),
            _ => None,
        }
    }

    /// The capability the person is asked about the first time this call
    /// uses it, before it does anything: the camera turned on, a share.
    pub fn asks_first(&self) -> Option<Capability> {
        match self {
            MoreCall::Camera { on: true } | MoreCall::GoLive { .. } => self.capability(),
            _ => None,
        }
    }

    /// Whether it needs a person's recent click, as an edit from a menu row
    /// does.
    pub fn needs_gesture(&self) -> bool {
        matches!(
            self,
            MoreCall::UiPinPane(_)
                | MoreCall::UiFocusBeside(_)
                | MoreCall::UiOpenPage(_)
                | MoreCall::SuppressEmbeds { .. }
                | MoreCall::Pin { .. }
                | MoreCall::Befriend { .. }
                | MoreCall::Unfriend { .. }
                | MoreCall::FriendInviteCreate
                | MoreCall::FriendInvitesRevoke
                | MoreCall::ChannelCreate { .. }
                | MoreCall::ChannelDelete { .. }
                | MoreCall::InviteCreate { .. }
                | MoreCall::InvitesDisabled { .. }
        )
    }

    /// Whether Discord answers it, later.
    pub fn answered_later(&self) -> bool {
        matches!(
            self,
            MoreCall::PeoplePlatforms(_)
                | MoreCall::SuppressEmbeds { .. }
                | MoreCall::Unfurl { .. }
                | MoreCall::Pin { .. }
                | MoreCall::ReactionUsers { .. }
                | MoreCall::Overwrites { .. }
                | MoreCall::HiddenRooms { .. }
                | MoreCall::Befriend { .. }
                | MoreCall::Unfriend { .. }
                | MoreCall::FriendInvites
                | MoreCall::FriendInviteCreate
                | MoreCall::FriendInvitesRevoke
                | MoreCall::ChannelCreate { .. }
                | MoreCall::ChannelDelete { .. }
                | MoreCall::InviteCreate { .. }
                | MoreCall::InviteGet { .. }
                | MoreCall::InvitesDisabled { .. }
        )
    }

    /// The message it is about, for the timeline's form of its id.
    pub fn message_mut(&mut self) -> Option<(&str, &mut String)> {
        match self {
            MoreCall::AudioPlayBuiltin(_) => None,
            MoreCall::VoiceSoundboardPlay(_) => None,
            MoreCall::UiPinPane(_) => None,
            MoreCall::UiFoldPanes(_) => None,
            MoreCall::UiMarkBeside(_) => None,
            MoreCall::UiFocusBeside(_) => None,
            MoreCall::SpotifySetOverrides(_) => None,
            MoreCall::UiOpenFolder(_) => None,
            MoreCall::UiClearColumn(_) => None,
            MoreCall::UiSetColumn(_) => None,
            MoreCall::UiClearTabs(_) => None,
            MoreCall::UiSetTabs(_) => None,
            MoreCall::PresenceWake(_) => None,
            MoreCall::PresenceIdleOptions(_) => None,
            MoreCall::UiColors(_) => None,
            MoreCall::UiSetColors(_) => None,
            MoreCall::UiHideParts(_) => None,
            MoreCall::UiOpenPage(_) => None,
            MoreCall::VoiceIgnoreCall(_) => None,
            MoreCall::VoiceDecline(_) => None,
            MoreCall::PrivacyState(_) => None,
            MoreCall::PrivacyRequest(_) => None,
            MoreCall::UiLinkOptions(_) => None,
            MoreCall::PeoplePlatforms(_) => None,
            MoreCall::ComposerReplyPing(_) => None,
            MoreCall::SuppressEmbeds { room, message, .. }
            | MoreCall::Pin { room, message, .. }
            | MoreCall::ReactionUsers { room, message, .. } => Some((room.as_str(), message)),
            MoreCall::Unfurl { .. }
            | MoreCall::SetPersonVolume { .. }
            | MoreCall::PersonVolume { .. }
            | MoreCall::Overwrites { .. }
            | MoreCall::HiddenRooms { .. }
            | MoreCall::Befriend { .. }
            | MoreCall::Unfriend { .. }
            | MoreCall::FriendInvites
            | MoreCall::FriendInviteCreate
            | MoreCall::FriendInvitesRevoke
            | MoreCall::ChannelCreate { .. }
            | MoreCall::ChannelDelete { .. }
            | MoreCall::InviteCreate { .. }
            | MoreCall::InviteGet { .. }
            | MoreCall::InvitesDisabled { .. }
            | MoreCall::Camera { .. }
            | MoreCall::GoLive { .. }
            | MoreCall::StopLive => None,
        }
    }
}

/// Round 14b's notices to the application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoreNotice {
    /// The `notification_pre_show` chain answered the notification held
    /// under `id`.
    Notification { id: u64, shown: Shown },
    /// The `activity_pre_publish` chain answered the activities held under
    /// `id`: those to publish, or `None` for them as they were.
    Activity {
        id: u64,
        activities: Option<serde_json::Value>,
    },
    /// The `toast_pre_show` chain answered a plugin's notification
    /// (`notify.send`) the application holds under `id`.
    Toast { id: u64, shown: ToastShown },
    /// The `voice_pre_leave` chain ended for the leave held under `id`: the
    /// call closes now.
    VoiceLeave { id: u64 },
}

/// What becomes of a held toast or plugin notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToastShown {
    /// As its plugin posted it.
    AsIs,
    /// As a plugin rewrote it, shown when its `show` says.
    Changed(Box<yapfast_plugin_api::hook::ToastPending>),
    /// Not at all.
    Dropped,
}

/// What becomes of a held notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// As Yapfast would show it, or not in Do Not Disturb.
    AsIs,
    /// As a plugin rewrote it, shown when its `show` says.
    Changed(Box<yapfast_plugin_api::hook::NotificationPending>),
    /// As a plugin rewrote it, with that plugin's buttons after Open, checked
    /// (id and words), whose presses reach that plugin.
    Buttons(
        Box<yapfast_plugin_api::hook::NotificationPending>,
        String,
        Vec<(String, String)>,
    ),
    /// Not at all.
    Dropped,
}
