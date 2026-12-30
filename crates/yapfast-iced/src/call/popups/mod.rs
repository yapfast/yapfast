//! What opens from the call's controls, above the control: the device menus
//! (with the microphone's level and noise suppression), the share menu
//! (with a setting's choices beside it), the soundboard; and someone's
//! voice menu with its volume controls.

use std::borrow::Cow;
use yapfast_core::i18n::tr;

use iced::{
    Element, Point, Task,
    widget::{column, container, opaque, operation},
};
use yapfast_core::{meter::InputMeter, voice::Command};

use super::Popup;
use crate::{
    app::{App, Message, NOBODY},
    controls::{Check, Item, Light, menu_panel},
    pictures::Icon,
    widgets::{Anchor, Place},
};

pub mod device;
pub mod person;
pub mod share;
pub mod soundboard;
use device::DEVICE_WIDTH;
pub use device::device_rows;
#[cfg(test)]
pub use share::Listing;
use share::{SHARE_NARROW, SHARE_WIDE, list_sources};
pub use share::{Share, ShareEvent};
pub(crate) use soundboard::SOUNDBOARD_WIDTH;

/// Asks for the soundboard's emoji, as it's about to show.
pub(crate) fn load_sound_pictures(app: &mut App) {
    let pictures: Vec<String> = app
        .client
        .state()
        .voice
        .soundboard
        .iter()
        .flat_map(|groups| groups.iter())
        .flat_map(|group| &group.sounds)
        .filter_map(|sound| sound.picture.clone())
        .collect();
    if !pictures.is_empty() {
        app.client
            .dispatch(yapfast_core::application::Action::LoadPictures(pictures));
    }
}

pub(super) fn open_popup(app: &mut App, popup: Popup) -> Task<Message> {
    // A second click closes it, or cancels the share menu's listing.
    let listing = popup == Popup::Share && app.call.share_listing.is_some();
    if app.call.popup == Some(popup) || listing {
        close_popup(app);
        return Task::none();
    }
    close_popup(app);
    match popup {
        Popup::Input | Popup::Output | Popup::Camera => {
            app.client
                .dispatch(yapfast_core::application::Action::Voice(Command::Devices));
            if popup == Popup::Input {
                let microphone = app.client.state().voice.microphone.clone();
                app.call.meter = Some(InputMeter::start(microphone.as_deref()));
            }
            app.call.popup = Some(popup);
        }
        Popup::SoundboardVolume | Popup::MoreOptions => app.call.popup = Some(popup),
        Popup::Soundboard => {
            load_sound_pictures(app);
            app.call.popup = Some(popup);
        }
        // Shown once its sources are listed, so it opens at its height;
        // meanwhile it's as good as open (Escape or a click elsewhere
        // cancels it).
        Popup::Share => {
            app.call.listings += 1;
            app.call.share_listing = Some(app.call.listings);
            return Task::batch([list_sources(app.call.listings), operation::focus(NOBODY)]);
        }
        Popup::Link => {
            app.call.popup = Some(popup);
            crate::call::details::read_link(app);
            return Task::none();
        }
    }
    Task::batch([app.sync(), operation::focus(NOBODY)])
}

pub fn close_popup(app: &mut App) {
    let link = app.call.popup == Some(Popup::Link);
    app.call.popup = None;
    app.call.region_picker = None;
    if link {
        app.call.details.tab = super::LinkTab::Connection;
        crate::call::details::read_link(app);
    }
    app.call.share = None;
    app.call.share_listing = None;
    app.call.listing = false;
    app.call.soundboard_volume = None;
    app.call.meter = None;
}

/// The popup open from a control, above it.
pub fn call_popup_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    window_width: f32,
) -> Option<Element<'a, Message>> {
    let popup = ctx.call.popup?;
    // A setting's choices beside the share menu.
    let mut beside = None;
    let (panel, width) = match popup {
        Popup::Input => (
            crate::call::popups::device::device_menu(ctx, true),
            DEVICE_WIDTH,
        ),
        Popup::Output => (
            crate::call::popups::device::device_menu(ctx, false),
            DEVICE_WIDTH,
        ),
        Popup::Camera => (crate::call::popups::device::camera_menu(ctx), DEVICE_WIDTH),
        Popup::Share => {
            let share = ctx.call.share.as_ref()?;
            let width = if share.screens.is_empty() && share.windows.is_empty() {
                SHARE_NARROW
            } else {
                SHARE_WIDE
            }
            .min((window_width - 16.0).max(48.0));
            beside = crate::call::popups::share::side_list(ctx, share);
            (
                crate::call::popups::share::share_menu(ctx, share, width),
                width,
            )
        }
        Popup::MoreOptions => (more_options(ctx)?, 250.0),
        Popup::SoundboardVolume => (
            container(device::call_soundboard_slider(ctx))
                .padding([10, 14])
                .into(),
            DEVICE_WIDTH,
        ),
        Popup::Soundboard => (
            crate::call::popups::soundboard::soundboard(ctx),
            SOUNDBOARD_WIDTH,
        ),
        // Under its signal, or above it without room.
        Popup::Link => {
            let spot = ctx.call.spot.get();
            return Some(
                Place::new(
                    opaque(crate::call::details::link_card(ctx)),
                    spot.position(),
                    8.0,
                )
                .anchor(Anchor::Span(spot.height))
                .into(),
            );
        }
    };
    let spot = ctx.call.spot.get();
    let at = Point::new(spot.x - 6.0, spot.y - 6.0);
    let mut place =
        Place::new(opaque(popup_panel(ctx, panel, width)), at, 8.0).anchor(Anchor::Bottom);
    // They stand beside their row as a menu's submenu beside its: on the
    // right, or the left without room, and the menu doesn't move for them.
    if let Some((list, width, row)) = beside {
        // Through the outline, where the theme draws one, and the panel
        // to the menu's parts.
        let mut path = Vec::from_iter(ctx.look.theme.outline("menu").map(|_| 0));
        path.push(0);
        path.extend(row);
        place = place.beside(
            opaque(popup_panel(ctx, list, width)),
            path,
            crate::menus::PAD,
            crate::menus::SUB_GAP,
        );
    }
    Some(place.into())
}

/// A popup's panel, `width` wide.
fn popup_panel<'a>(
    ctx: crate::ctx::Ctx<'a>,
    content: Element<'a, Message>,
    width: f32,
) -> Element<'a, Message> {
    let panel = container(content)
        .width(width)
        .style(menu_panel(ctx.look.theme));
    crate::controls::themed_outline(
        panel,
        ctx.look.theme,
        "menu",
        ctx.look.theme.menu_line,
        1.0,
        8.0,
    )
}

/// A row of a popup, lit under the pointer.
fn popup_row<'a>(
    ctx: crate::ctx::Ctx<'a>,
    label: impl Into<Cow<'a, str>>,
    subtitle: Option<Cow<'a, str>>,
    icon: Option<Icon>,
    check: Check,
    press: Option<Message>,
) -> Element<'a, Message> {
    let item = Item {
        label: label.into(),
        icon,
        danger: false,
        slot: false,
        disabled: press.is_none(),
        subtitle,
        check,
    };
    ctx.look
        .menu_item(item, Light::Pointer, press.unwrap_or(Message::Nothing))
}

fn more_options(ctx: crate::ctx::Ctx<'_>) -> Option<Element<'_, Message>> {
    use super::Event;
    use yapfast_core::application::MenuChoice;

    let call = ctx.state.voice.room.as_deref()?;
    let toggle = |label, checked, event| {
        popup_row(
            ctx,
            label,
            None,
            None,
            Check::Box(checked),
            Some(Message::Call(event)),
        )
    };
    let mut rows = column![].padding(crate::menus::PAD);
    if ctx.app.menu_choices(call).contains(&MenuChoice::Invite) {
        rows = rows.push(popup_row(
            ctx,
            tr("Invite to Voice"),
            None,
            Some(Icon::UserPlus),
            Check::None,
            Some(Message::Call(Event::InviteToVoice)),
        ));
        rows = rows.push(crate::controls::separator(ctx.look.theme));
    }
    rows = rows
        .push(toggle(
            tr("Grid View"),
            ctx.call.focus.is_none(),
            Event::Focus(ctx.call.focus.is_none().then_some(0)),
        ))
        .push(toggle(
            tr("Show My Own Camera"),
            !ctx.call.hide_own_camera,
            Event::ToggleOwnCamera,
        ))
        .push(toggle(
            tr("Show Non-Video Participants"),
            !ctx.call.hide_non_video,
            Event::ToggleNonVideo,
        ))
        .push(crate::controls::separator(ctx.look.theme))
        .push(popup_row(
            ctx,
            tr("Voice & Video Settings"),
            None,
            Some(Icon::Settings),
            Check::None,
            Some(crate::app::settings(crate::settings::Event::Open(
                crate::settings::Section::Voice,
            ))),
        ));
    if let Some(room) = super::details::region_room(ctx) {
        rows = rows.push(container(super::details::region_picker(ctx, room)).padding([4, 8]));
    }
    Some(rows.into())
}
