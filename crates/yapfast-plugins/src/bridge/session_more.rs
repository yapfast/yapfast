//! Round 14b's calls the bridge answers itself: marks on the rail's places
//! and the friends page's rows.

use super::*;
use crate::places::{PlaceKind, PlaceMark};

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
    let id = request.id.trim().to_owned();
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
        Some(icon) if icon.starts_with("https://") || crate::ui::ICONS.contains(&icon) => {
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
                kind,
                id: request.id,
            },
        );
        HostReturn::Ok(serde_json::Value::Bool(true))
    }
}
