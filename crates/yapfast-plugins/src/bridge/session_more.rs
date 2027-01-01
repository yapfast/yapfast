//! Round 14b's calls the bridge answers itself: marks on the rail's places
//! and the friends page's rows.

use super::*;
use crate::places::{PlaceKind, PlaceMark};

/// A place's id as the rail and the friends page hold it, from the id every
/// surface sends a plugin: a server's bare guild is the rail's
/// `discord:<guild>`, a folder's bare number its `discord-folder:<n>`, and a
/// friend is the bare snowflake whatever shape the plugin kept.
fn place_id(kind: PlaceKind, id: &str) -> String {
    use yapfast_plugin_api::shapes;
    match kind {
        PlaceKind::Server if shapes::snowflake(id) => format!("discord:{id}"),
        PlaceKind::Folder if shapes::snowflake(id) => format!("discord-folder:{id}"),
        PlaceKind::Friend => shapes::person(id).to_owned(),
        _ => id.to_owned(),
    }
}

/// What `ui.mark_place` asked, checked, or the sentence saying why not.
pub(super) fn place_mark(
    permissions: &yapfast_plugin_api::capability::Permissions,
    rail_actions: &[String],
    request: call::MarkPlace,
) -> Result<(PlaceKind, String, Option<PlaceMark>), String> {
    let Some(kind) = PlaceKind::from_id(&request.place) else {
        let named: Vec<&str> = PlaceKind::ALL.into_iter().map(PlaceKind::id).collect();
        return Err(format!(
            "Yapfast has no place called `{}`; the places are {}",
            request.place,
            named.join(", ")
        ));
    };
    let id = place_id(kind, request.id.trim());
    match kind {
        PlaceKind::Home if !id.is_empty() => {
            return Err("the DM home is one place: `home` takes no `id`".to_owned());
        }
        PlaceKind::Home => {}
        _ if id.is_empty() || id.len() > call::MarkPlace::ID_BYTES => {
            return Err(format!(
                "a `{}` place needs its `id`, at most {} bytes",
                kind.id(),
                call::MarkPlace::ID_BYTES
            ));
        }
        PlaceKind::RailItem if !rail_actions.contains(&id) => {
            return Err(format!(
                "`{id}` isn't one of this plugin's `rail_items`: a plugin marks its own rail \
                 buttons, by their action"
            ));
        }
        _ => {}
    }
    if request.badges.len() > call::MarkPlace::BADGES {
        return Err(format!(
            "a place takes at most {} badges from one plugin",
            call::MarkPlace::BADGES
        ));
    }
    let badges = request
        .badges
        .iter()
        .map(|badge| slots::Badge::parse(badge).map_err(|why| format!("a badge: {why}")))
        .collect::<Result<Vec<_>, _>>()?;
    let tooltip = request.tooltip.unwrap_or_default();
    let tooltip = tooltip.trim();
    if tooltip.chars().count() > call::MarkPlace::TOOLTIP_CHARS
        || tooltip.lines().count() > call::MarkPlace::TOOLTIP_LINES
    {
        return Err(format!(
            "a tooltip is at most {} characters on {} lines",
            call::MarkPlace::TOOLTIP_CHARS,
            call::MarkPlace::TOOLTIP_LINES
        ));
    }
    for line in tooltip.lines() {
        yapfast_plugin_api::text::check(line).map_err(|why| format!("its tooltip: {why}"))?;
    }
    let name = match request.name.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(name) if name.chars().count() > call::MarkPlace::NAME_CHARS => {
            return Err(format!(
                "a name is at most {} characters",
                call::MarkPlace::NAME_CHARS
            ));
        }
        Some(name) => {
            yapfast_plugin_api::text::check(name).map_err(|why| format!("its name: {why}"))?;
            Some(name.to_owned())
        }
    };
    let icon = match request.icon.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(icon) if icon.len() > call::MarkPlace::ID_BYTES => {
            return Err(format!(
                "an icon's address is at most {} bytes",
                call::MarkPlace::ID_BYTES
            ));
        }
        Some(icon) if crate::ui::ICONS.contains(&icon) => Some(icon.to_owned()),
        // A picture from the web: Discord's CDN, which Yapfast shows as it
        // shows avatars, or a host the manifest lists with `images.web`, as
        // an image cell's is.
        Some(icon) if icon.starts_with("https://") => {
            if !crate::ui::source(icon).is_some_and(|source| source.discord_cdn()) {
                crate::web_picture::allowed(permissions, icon)
                    .map_err(|why| format!("its icon: {why}"))?;
            }
            Some(icon.to_owned())
        }
        Some(icon) => {
            return Err(format!(
                "`{icon}` is neither an https:// picture nor one of Yapfast's icons"
            ));
        }
    };
    yapfast_plugin_api::text::check_colour("its colour", request.colour.as_deref())?;
    let mark = PlaceMark {
        badges,
        tooltip: tooltip.to_owned(),
        hidden: request.hidden,
        name,
        icon,
        unread: request.unread,
        colour: request
            .colour
            .as_deref()
            .and_then(yapfast_plugin_api::text::colour),
        order: request.order,
    };
    // Badges and a tooltip are the plugin's own marks; anything that changes
    // the list Yapfast draws is a change of its interface, which the review
    // named.
    let changes_the_list = mark.hidden
        || mark.name.is_some()
        || mark.icon.is_some()
        || mark.unread.is_some()
        || mark.colour.is_some()
        || mark.order.is_some();
    if changes_the_list {
        crate::permissions::check(permissions, Capability::UiModify).map_err(|_| {
            "hiding, renaming, a picture, the unread dot, a colour or an order changes \
             Yapfast's own list, which needs `ui.modify`"
                .to_owned()
        })?;
    }
    Ok((kind, id, Some(mark)))
}

impl Session {
    /// `ui.mark_place`: queued as a slot's drawing is, so a plugin marking on
    /// every event still costs one update per frame.
    pub(super) fn mark_place(
        &mut self,
        plugin: &PluginId,
        permissions: &yapfast_plugin_api::capability::Permissions,
        rail_actions: &[String],
        request: call::MarkPlace,
    ) -> HostReturn {
        match place_mark(permissions, rail_actions, request) {
            Ok((kind, id, mark)) => {
                self.painting.queue(
                    Instant::now(),
                    slots::Output::MarkPlace {
                        plugin: plugin.to_string(),
                        kind,
                        id,
                        mark,
                    },
                );
                HostReturn::Ok(serde_json::Value::Bool(true))
            }
            Err(message) => HostReturn::Error { message },
        }
    }

    /// `ui.clear_places`.
    pub(super) fn clear_places(
        &mut self,
        plugin: &PluginId,
        request: call::ClearPlaces,
    ) -> HostReturn {
        let kind = match request.place.as_deref() {
            None => None,
            Some(place) => match PlaceKind::from_id(place) {
                Some(kind) => Some(kind),
                None => {
                    return HostReturn::Error {
                        message: format!("Yapfast has no place called `{place}`"),
                    };
                }
            },
        };
        self.painting.queue(
            Instant::now(),
            slots::Output::ClearPlaces {
                plugin: plugin.to_string(),
                id: request
                    .id
                    .as_deref()
                    .map(|id| kind.map_or_else(|| id.to_owned(), |kind| place_id(kind, id))),
                kind,
            },
        );
        HostReturn::Ok(serde_json::Value::Bool(true))
    }
}

/// `ui.picker_options`, checked.
pub(super) fn picker_options(
    request: call::PickerOptions,
) -> Result<crate::prefs::PickerOptions, String> {
    let pick = |field: &str, value: Option<&str>| match value {
        None => Ok(None),
        Some("send") => Ok(Some(false)),
        Some("insert") => Ok(Some(true)),
        Some(other) => Err(format!("`{field}` is `send` or `insert`, not `{other}`")),
    };
    if request.hide_servers.len() > call::PickerOptions::SERVERS
        || request.hide_servers.iter().any(|server| server.len() > 128)
    {
        return Err(format!(
            "`hide_servers` names at most {} servers by their ids",
            call::PickerOptions::SERVERS
        ));
    }
    let suggest = match request.suggest.as_deref() {
        None => None,
        Some(mode) => Some(
            crate::prefs::Suggest::from_id(mode)
                .ok_or_else(|| format!("`suggest` is `all`, `unicode` or `here`, not `{mode}`"))?,
        ),
    };
    let gifs_favourites = match request.gif_tab.as_deref() {
        None => None,
        Some("trending") => Some(false),
        Some("favourites") => Some(true),
        Some(other) => {
            return Err(format!(
                "`gif_tab` is `trending` or `favourites`, not `{other}`"
            ));
        }
    };
    Ok(crate::prefs::PickerOptions {
        gif_insert: pick("gif_pick", request.gif_pick.as_deref())?,
        sticker_insert: pick("sticker_pick", request.sticker_pick.as_deref())?,
        hide_unavailable: request.hide_unavailable,
        hide_servers: request.hide_servers,
        suggest,
        favourites_first: request.favourites_first,
        gifs_favourites,
        locked_emoji: request.locked_emoji,
        locked_stickers: request.locked_stickers,
    })
}

/// `ui.set_suggestions`, checked.
pub(super) fn suggestions(
    request: call::SetSuggestions,
) -> Result<Vec<crate::prefs::Suggestion>, String> {
    if request.items.len() > crate::prefs::SUGGESTIONS {
        return Err(format!(
            "a plugin offers at most {} suggestions",
            crate::prefs::SUGGESTIONS
        ));
    }
    request
        .items
        .into_iter()
        .map(|item| {
            let name = item.name.trim().trim_matches(':').to_owned();
            if name.chars().count() < 2
                || name.chars().count() > call::SuggestionItem::NAME_CHARS
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_+-".contains(c))
            {
                return Err(format!(
                    "`{name}` isn't a suggestion's name: 2 to {} letters, digits, `_`, `-` or `+`",
                    call::SuggestionItem::NAME_CHARS
                ));
            }
            if item.insert.is_empty()
                || item.insert.chars().count() > call::SuggestionItem::INSERT_CHARS
            {
                return Err(format!(
                    "`{name}` writes 1 to {} characters",
                    call::SuggestionItem::INSERT_CHARS
                ));
            }
            let detail = item.detail.trim().to_owned();
            if detail.chars().count() > call::SuggestionItem::DETAIL_CHARS {
                return Err(format!(
                    "`{name}`'s detail is at most {} characters",
                    call::SuggestionItem::DETAIL_CHARS
                ));
            }
            yapfast_plugin_api::text::check(&detail)
                .map_err(|why| format!("`{name}`'s detail: {why}"))?;
            Ok(crate::prefs::Suggestion {
                name,
                insert: item.insert,
                detail,
            })
        })
        .collect()
}

impl Session {
    /// Queues what a plugin asks of Yapfast's surfaces, as a drawing is.
    pub(super) fn ask_pref(&mut self, plugin: &PluginId, pref: crate::prefs::Pref) -> HostReturn {
        self.painting.queue(
            Instant::now(),
            slots::Output::Pref {
                plugin: plugin.to_string(),
                pref,
            },
        );
        HostReturn::Ok(serde_json::Value::Bool(true))
    }
}

/// `ui.time_options`, checked: short patterns on one line each.
pub(super) fn time_options(
    request: call::TimeOptions,
) -> Result<Option<crate::prefs::TimeOptions>, String> {
    let checked = |field: &str, pattern: Option<String>| -> Result<Option<String>, String> {
        match pattern {
            None => Ok(None),
            Some(pattern) if pattern.trim().is_empty() => Ok(None),
            Some(pattern) => {
                if pattern.chars().count() > call::TimeOptions::PATTERN_CHARS {
                    return Err(format!(
                        "`{field}` is at most {} characters",
                        call::TimeOptions::PATTERN_CHARS
                    ));
                }
                yapfast_plugin_api::text::check(&pattern)
                    .map_err(|why| format!("`{field}`: {why}"))?;
                Ok(Some(pattern))
            }
        }
    };
    let options = crate::prefs::TimeOptions {
        same_day: checked("same_day", request.same_day)?,
        last_day: checked("last_day", request.last_day)?,
        last_week: checked("last_week", request.last_week)?,
        other: checked("other", request.other)?,
    };
    Ok((options != crate::prefs::TimeOptions::default()).then_some(options))
}

/// `voice.hide_video`, checked: a person by their id, bare or `discord:`,
/// at most [`call::VoiceHideVideo::MAX_PEOPLE`]; nothing hidden is `None`.
pub(super) fn hidden_video(
    request: call::VoiceHideVideo,
) -> Result<Option<crate::prefs::HiddenVideo>, String> {
    if request.people.len() > call::VoiceHideVideo::MAX_PEOPLE {
        return Err(format!(
            "`people` names at most {} people",
            call::VoiceHideVideo::MAX_PEOPLE
        ));
    }
    let mut people: Vec<String> = Vec::with_capacity(request.people.len());
    for person in request.people {
        let bare = person.strip_prefix("discord:").unwrap_or(&person).trim();
        if bare.is_empty() || bare.len() > 128 || bare.contains(char::is_whitespace) {
            return Err(format!("`{person}` isn't a person's id"));
        }
        if !people.iter().any(|kept| kept == bare) {
            people.push(bare.to_owned());
        }
    }
    Ok(
        (request.all || !people.is_empty()).then_some(crate::prefs::HiddenVideo {
            all: request.all,
            people,
        }),
    )
}

/// `ui.media_options`, checked.
pub(super) fn media_options(
    request: call::MediaOptions,
) -> Result<crate::prefs::MediaOptions, String> {
    let within = |field: &str, value: Option<f32>, low: f32, high: f32| match value {
        Some(value) if !(low..=high).contains(&value) => {
            Err(format!("`{field}` is from {low} to {high}"))
        }
        _ => Ok(value),
    };
    Ok(crate::prefs::MediaOptions {
        viewer_zoom: request.viewer_zoom,
        zoom_speed: within("zoom_speed", request.zoom_speed, 0.1, 5.0)?,
        max_zoom: within("max_zoom", request.max_zoom, 1.0, 50.0)?,
        invert_scroll: request.invert_scroll,
        video_loop: request.video_loop,
        voice_loop: request.voice_loop,
        voice_speed: within("voice_speed", request.voice_speed, 0.5, 2.0)?,
    })
}
