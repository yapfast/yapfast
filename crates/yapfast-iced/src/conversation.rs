//! The conversation column: what takes the timeline's place (the friends
//! screens, browsing, the forum, a call) and what stands beside it
//! (search, the thread, the member list, the profile panel).

use iced::{
    Alignment, Element, Length,
    widget::{column, container, row},
};

use crate::{
    app::{App, Message},
    call::stage,
    controls::bar,
};
use yapfast_core::themes::layout::{ComposerSide, MembersSide, RailSide};

pub fn themed_navigation(
    layout: &crate::layout::Layout,
    theme: &crate::theme::Theme,
    package: Option<&yapfast_core::themes::layout::Layout>,
    chrome: Option<&yapfast_core::themes::chrome::Chrome>,
) -> f32 {
    let rail = if matches!(
        package.and_then(|layout| layout.rail),
        Some(RailSide::Hidden | RailSide::Top | RailSide::Tree)
    ) {
        0.0
    } else {
        crate::rail::resolved_width(package, chrome)
    };
    // A plugin's fold (`ui.fold_panes`) leaves its sliver, unless pinned or
    // unrolled into its room.
    let sidebar = crate::sidebar::width(layout, theme);
    let sidebar = layout
        .folds
        .sidebar
        .as_ref()
        .map_or(sidebar, |fold| fold.docked(sidebar));
    rail + layout.plugin_column_width + sidebar
}

/// Whether a theme puts the server rail on the window's right edge. The
/// sidebar stays on the left, as in the Slint build layout.
pub fn navigation_right(package: Option<&yapfast_core::themes::layout::Layout>) -> bool {
    package.and_then(|layout| layout.rail) == Some(RailSide::Right)
}

/// The width of a rail on the right edge, else 0.
pub fn right_rail(
    package: Option<&yapfast_core::themes::layout::Layout>,
    chrome: Option<&yapfast_core::themes::chrome::Chrome>,
) -> f32 {
    if navigation_right(package) {
        crate::rail::resolved_width(package, chrome)
    } else {
        0.0
    }
}

/// The left of the sidebar: right of a rail on the left.
pub fn sidebar_left(
    package: Option<&yapfast_core::themes::layout::Layout>,
    chrome: Option<&yapfast_core::themes::chrome::Chrome>,
) -> f32 {
    themed_navigation_rail(package, chrome) - right_rail(package, chrome)
}

fn themed_navigation_rail(
    package: Option<&yapfast_core::themes::layout::Layout>,
    chrome: Option<&yapfast_core::themes::chrome::Chrome>,
) -> f32 {
    if matches!(
        package.and_then(|layout| layout.rail),
        Some(RailSide::Hidden | RailSide::Top | RailSide::Tree)
    ) {
        0.0
    } else {
        crate::rail::resolved_width(package, chrome)
    }
}

pub fn navigation_ctx(ctx: crate::ctx::Ctx<'_>) -> f32 {
    themed_navigation(
        ctx.layout,
        ctx.look.theme,
        ctx.themes.package_layout(&ctx.look.theme.id),
        ctx.themes.chrome(&ctx.look.theme.id),
    )
}

/// The navigation's share of the conversation's left edge. A right-docked
/// rail/sidebar still consumes width, but does not move window coordinates
/// measured from the chat's left.
pub fn navigation_left_ctx(ctx: crate::ctx::Ctx<'_>) -> f32 {
    let package = ctx.themes.package_layout(&ctx.look.theme.id);
    let chrome = ctx.themes.chrome(&ctx.look.theme.id);
    let gap = ctx.themes.glass_gap(&ctx.look.theme.id);
    themed_navigation(ctx.layout, ctx.look.theme, package, chrome) - right_rail(package, chrome)
        + gap * 2.0
}

/// Centres the message lane and composer at an installed theme's maximum
/// chat width. The surrounding chat surface still fills the window, so its
/// ground and art do not acquire an artificial narrow edge.
fn bounded_chat<'a>(
    content: impl Into<Element<'a, Message>>,
    package: Option<&yapfast_core::themes::layout::Layout>,
) -> Element<'a, Message> {
    let content = content.into();
    let Some(width) = package.and_then(|layout| layout.chat_max_width) else {
        return content;
    };
    container(container(content).width(Length::Fill).max_width(width))
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .into()
}

/// The composer at a theme's widest chat: its box as wide as the cards
/// above it, as Slint's (the composer's side gutter lies outside the
/// lane, not inside it).
fn bounded_composer<'a>(
    content: Element<'a, Message>,
    app: &App,
    package: Option<&yapfast_core::themes::layout::Layout>,
) -> Element<'a, Message> {
    let Some(width) = package.and_then(|layout| layout.chat_max_width) else {
        return content;
    };
    let gutter = app
        .theme
        .spacing()
        .chat_padding
        .unwrap_or(crate::composer::GUTTER);
    container(
        container(content)
            .width(Length::Fill)
            .max_width(width + 2.0 * gutter),
    )
    .width(Length::Fill)
    .align_x(Alignment::Center)
    .into()
}

fn themed_composer(app: &App) -> Element<'_, Message> {
    // The typing strip lies on the conversation, over the composer's
    // own ground and art.
    let (strip, rest) = crate::composer::parts(app.ctx());
    let composer: Element<'_, Message> = column![
        strip,
        crate::theme_art::surface(
            rest,
            app.ctx(),
            yapfast_core::themes::package::art::ArtSurface::Composer,
        )
    ]
    .into();
    match status_line(app) {
        Some((line, true)) => column![line, composer].into(),
        Some((line, false)) => column![composer, line].into(),
        None => composer,
    }
}

/// A theme's status line across the conversation's foot, as a terminal's
/// (`[{time}] [{name}] [{server}/{channel}]`), and whether it goes over the
/// composer.
fn status_line(app: &App) -> Option<(Element<'_, Message>, bool)> {
    let line = app.themes.chrome(&app.theme.id)?.status_line.as_ref()?;
    let ctx = app.ctx();
    let time = yapfast_core::clock::time_on(
        yapfast_core::clock::now_ms() / 1000,
        app.layout.prefs.twelve_hour(),
    );
    let hide_names = ctx.privacy.covers(crate::privacy::Detail::DisplayNames);
    let hide_own = ctx
        .privacy
        .covers(ctx.name_detail(&ctx.account.name, Some(&ctx.account.username)));
    let unread = app
        .sidebar
        .rows
        .iter()
        .filter_map(|row| match row {
            crate::sidebar::SideRow::Room(room)
                if room.unread && !room.selected && !(room.direct && hide_names) =>
            {
                Some(room.name.as_str())
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(",");
    let words = yapfast_core::themes::chrome::fill(
        &line.text,
        &[
            ("time", time.as_str()),
            (
                "name",
                if hide_own {
                    ""
                } else {
                    ctx.account.name.as_str()
                },
            ),
            (
                "channel",
                if hide_names && ctx.header.direct {
                    ""
                } else {
                    ctx.header.name.as_str()
                },
            ),
            (
                "server",
                if ctx.privacy.covers(crate::privacy::Detail::Servers) {
                    ""
                } else {
                    app.sidebar.header.name.as_str()
                },
            ),
            ("typing", ""),
            ("unread_channels", unread.as_str()),
        ],
    );
    let shown = container(
        crate::elide::elide(words)
            .font(crate::theme_chrome::mono(ctx))
            .size(13.0)
            .color(app.theme.secondary),
    )
    .height(22)
    .align_y(Alignment::Center);
    Some((shown.into(), line.above))
}

/// The conversation column: the header, the timeline and the composer,
/// with a server's member list beside them; or a voice channel's call.
pub fn conversation(app: &App) -> Element<'_, Message> {
    if crate::call::stage::voice_panel(app) {
        // The stage alone takes the `call` surface (see `call_view`). A room
        // in split view stays beside the call, as the theme draws a pane
        // beside the chat.
        let call = crate::call::stage::call_view(app);
        return match split_aside(app) {
            Some(aside) => row![call, aside]
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
            None => call,
        };
    }
    let outline = app.theme.outline_chat;
    let line = bar(outline, Length::Fill, 1);
    if let Some(screen) = crate::friends::dm_screen(app) {
        let (header, page) = match screen {
            yapfast_core::application::DmScreen::Friends => (
                crate::friends::friends_header(app.ctx(), screen),
                crate::friends::friends_screen(app.ctx()),
            ),
            yapfast_core::application::DmScreen::Requests => (
                crate::friends::friends_header(app.ctx(), screen),
                crate::friends::requests::requests_screen(app.ctx()),
            ),
            yapfast_core::application::DmScreen::Nitro
            | yapfast_core::application::DmScreen::Shop
            | yapfast_core::application::DmScreen::Quests => (
                crate::sidebar::destinations::header(app.ctx(), screen),
                crate::sidebar::destinations::page(app.ctx(), screen),
            ),
            yapfast_core::application::DmScreen::Discover => (
                crate::friends::friends_header(app.ctx(), screen),
                crate::discover::view(app.ctx()),
            ),
        };
        // What plugins say (their notices and toasts) over the friends
        // list too, as over a conversation, and a plugin's tab strip.
        let mut screen_view = column![].width(Length::Fill).height(Length::Fill);
        if let Some(tabs) = plugin_tabs(app, true) {
            screen_view = screen_view.push(tabs);
        }
        screen_view = screen_view
            .push(header)
            .push(line)
            .push(crate::banners::discord_stopped(app.ctx()))
            .push(column(friends_strips(app.ctx())))
            .push(page);
        if let Some(tabs) = plugin_tabs(app, false) {
            screen_view = screen_view.push(tabs);
        }
        // A room in split view stays beside the friends list.
        if let Some(aside) = split_aside(app) {
            return row![screen_view, aside]
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
        }
        return screen_view.into();
    }
    if let Some(screen) = crate::onboarding::view(app.ctx()) {
        return screen;
    }
    if let Some(screen) = crate::browse_channels::view(app.ctx()) {
        return screen;
    }
    let mut chat = column(crate::forum::post_bar_view(app.ctx()))
        .extend(crate::banners::view(app.ctx()))
        .width(Length::Fill)
        .height(Length::Fill);
    // A plugin sending as an agent says so for as long as it does, with the
    // button that stops it; nothing a plugin draws can hide this.
    #[cfg(feature = "plugins")]
    if let Some(agent) = crate::plugin_slots::agent_strip(app.ctx()) {
        chat = chat.push(agent);
    }
    #[cfg(feature = "plugins")]
    if let Some(playing) = crate::plugin_slots::playing_strip(app.ctx()) {
        chat = chat.push(playing);
    }
    // A DM's call shows above its messages.
    if let Some(call) = crate::call::dm::dm_call_view(app) {
        chat = chat.push(call);
    }
    let stream_width = stream_stage_width(app);
    if stage::stream_chat(app.client.state(), &app.call) && stream_width.is_none() {
        // A narrow conversation still shows both, with the call above the chat.
        let height = crate::call::dm::dm_panel_height(app, crate::call::dm::below_header(app));
        chat = chat
            .push(
                container(stage::call_surface(app, stage::call_panel(app)))
                    .height(height)
                    .width(Length::Fill),
            )
            .push(bar(outline, Length::Fill, 1));
    }
    let package_layout = app.themes.package_layout(&app.theme.id);
    let chat = match crate::forum::view(app.ctx()) {
        Some(forum) => chat.push(forum),
        None if package_layout.and_then(|layout| layout.composer) == Some(ComposerSide::Top) => {
            chat.push(bounded_composer(themed_composer(app), app, package_layout))
                .push(bounded_chat(
                    crate::timeline::view::timeline(app.ctx()),
                    package_layout,
                ))
        }
        None => chat
            .push(bounded_chat(
                crate::timeline::view::timeline(app.ctx()),
                package_layout,
            ))
            .push(bounded_composer(themed_composer(app), app, package_layout)),
    };
    // The chat's ground, art and glass lie under the whole conversation
    // (see `app::view`), as in the Slint build.
    let chat = crate::theme_transition::chat(app, chat.into());
    let header = app.ctx().header;
    let box_name = if header.direct {
        header.name.clone()
    } else {
        format!("#{}", header.name)
    };
    let chat = crate::theme_chrome::boxed(
        chat,
        app.ctx(),
        yapfast_core::themes::chrome::Pane::Chat,
        &box_name,
        None,
    );
    let members_side = package_layout
        .and_then(|layout| layout.members)
        .unwrap_or(MembersSide::Right);
    let shown_width = crate::members::shown_width(app);
    let mut members: Option<Element<'_, Message>> =
        (shown_width > 0.0 && members_side != MembersSide::Hidden).then(|| {
            // A theme's box frame around the list keeps the list's width.
            let members = crate::theme_art::surface(
                container(crate::theme_chrome::boxed(
                    crate::members::view(&app.roster, app.ctx()),
                    app.ctx(),
                    yapfast_core::themes::chrome::Pane::Members,
                    "members",
                    Some(app.ctx().header.members_n as usize),
                ))
                .width(crate::members::content_width(app))
                .height(Length::Fill),
                app.ctx(),
                yapfast_core::themes::package::art::ArtSurface::Members,
            );
            let members = crate::theme_art::outlined(
                members,
                app.ctx(),
                yapfast_core::themes::layout::BorderPlace::Panes,
                "members",
                0.0,
                1.0,
                app.theme.outline,
            );
            let panel = crate::members::reveal(app, members);
            if members_side == MembersSide::Collapsed && app.layout.folds.members.is_none() {
                iced::widget::mouse_area(panel)
                    .on_enter(Message::Members(crate::members::Event::Collapsed(true)))
                    .on_exit(Message::Members(crate::members::Event::Collapsed(false)))
                    .into()
            } else {
                panel
            }
        });
    let members_left = members_side == MembersSide::Left;
    let dock = crate::header::members_fit(app);
    let floating = if dock { None } else { members.take() };
    let mut body = row![];
    if members_left && let Some(members) = members.take() {
        body = body.push(members);
    }
    if let Some(width) = stream_width {
        body = body
            .push(
                container(stage::call_surface(app, stage::call_panel(app)))
                    .width(width)
                    .height(Length::Fill)
                    .clip(true),
            )
            .push(bar(outline, 1, Length::Fill));
    }
    body = body.push(see_through_ground(app, chat));
    if let Some(search) = crate::search::view(&app.searching, app.ctx()) {
        let search = crate::theme_art::surface(
            search,
            app.ctx(),
            yapfast_core::themes::package::art::ArtSurface::Aside,
        );
        body = body.push(crate::theme_art::outlined(
            search,
            app.ctx(),
            yapfast_core::themes::layout::BorderPlace::Panes,
            "panel",
            0.0,
            1.0,
            app.theme.outline,
        ));
    } else if let Some(aside) = crate::thread::aside_view(app.ctx()) {
        let aside = crate::theme_art::surface(
            aside,
            app.ctx(),
            yapfast_core::themes::package::art::ArtSurface::Aside,
        );
        body = body.push(crate::theme_art::outlined(
            aside,
            app.ctx(),
            yapfast_core::themes::layout::BorderPlace::Panes,
            "panel",
            0.0,
            1.0,
            app.theme.outline,
        ));
    } else if let Some(panel) = plugin_aside(app) {
        let panel = crate::theme_art::surface(
            panel,
            app.ctx(),
            yapfast_core::themes::package::art::ArtSurface::Aside,
        );
        body = body.push(crate::theme_art::outlined(
            panel,
            app.ctx(),
            yapfast_core::themes::layout::BorderPlace::Panes,
            "panel",
            0.0,
            1.0,
            app.theme.outline,
        ));
    } else if !members_left && let Some(members) = members.take() {
        body = body.push(members);
    } else if crate::profile::panel_shown(app)
        && let Some(panel) = crate::profile::profile_panel_view(app.ctx())
    {
        let panel = crate::theme_art::surface(
            panel,
            app.ctx(),
            yapfast_core::themes::package::art::ArtSurface::ProfilePane,
        );
        body = body.push(crate::theme_art::outlined(
            panel,
            app.ctx(),
            yapfast_core::themes::layout::BorderPlace::Panes,
            "panel",
            0.0,
            1.0,
            app.theme.outline,
        ));
    }
    // A plugin's tab strip over the header, or under the composer
    // (`ui.set_tabs`), across the conversation and what stands beside it.
    let mut whole = column![].width(Length::Fill).height(Length::Fill);
    if let Some(tabs) = plugin_tabs(app, true) {
        whole = whole.push(tabs);
    }
    // A plugin may hide the header (`ui.hide_parts` `header`): the line
    // under it goes with it.
    if !app.plugin_hides_pane(crate::app::HiddenPane::Header) {
        let header = iced::widget::container(crate::theme_art::surface(
            crate::header::view(app.ctx()),
            app.ctx(),
            yapfast_core::themes::package::art::ArtSurface::Header,
        ))
        .height(crate::header::HEIGHT);
        let header = see_through_ground(app, header);
        whole = whole.push(header).push(line);
    }
    // Keep the chat's widget state when the list opens over it. The
    // header stays outside the stack so its toggle can close the list.
    let body = body.width(Length::Fill).height(Length::Fill);
    let body: Element<'_, Message> = if dock {
        body.into()
    } else {
        let mut layers = iced::widget::stack![body];
        if let Some(list) = floating {
            let edge = if members_left {
                Alignment::Start
            } else {
                Alignment::End
            };
            let panel = container(list).style(|_| crate::style::fill(app.theme.chat));
            layers = layers.push(
                container(iced::widget::opaque(panel))
                    .width(Length::Fill)
                    .align_x(edge),
            );
        }
        layers.into()
    };
    // A plugin's fold of the member list, unrolled over the chat from the
    // right edge, with the theme's shadow.
    let body: Element<'_, Message> = match app.layout.folds.members.as_ref() {
        Some(fold)
            if fold.overlays()
                && crate::header::members_shown(app)
                && members_side == MembersSide::Right =>
        {
            let list = crate::pane_fold::unrolled(
                app.ctx(),
                crate::members::unrolled_view(&app.roster, app.ctx()),
                crate::pane_fold::Pane::Members,
                crate::members::width(&app.layout, &app.theme),
            );
            iced::widget::stack![
                body,
                iced::widget::container(list)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::End)
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
        _ => body,
    };
    whole = whole.push(body);
    if let Some(tabs) = plugin_tabs(app, false) {
        whole = whole.push(tabs);
    }
    whole.into()
}

/// The room in split view (`Aside::split`) beside a screen that isn't a
/// conversation, the friends list or a call, as the theme draws its Aside
/// surface and outline; `None` while no split shows.
fn split_aside(app: &App) -> Option<Element<'_, Message>> {
    if !crate::thread::splits(app) || crate::search::search_shown(app) {
        return None;
    }
    let aside = crate::thread::aside_view(app.ctx())?;
    let aside = crate::theme_art::surface(
        aside,
        app.ctx(),
        yapfast_core::themes::package::art::ArtSurface::Aside,
    );
    Some(crate::theme_art::outlined(
        aside,
        app.ctx(),
        yapfast_core::themes::layout::BorderPlace::Panes,
        "panel",
        0.0,
        1.0,
        app.theme.outline,
    ))
}

/// A plugin's tab strip over the header (`top`) or under the composer,
/// while one draws.
#[cfg(feature = "plugins")]
fn plugin_tabs(app: &App, top: bool) -> Option<Element<'_, Message>> {
    use yapfast_core::plugins::prefs::StripPlace;
    let place = if top {
        StripPlace::Top
    } else {
        StripPlace::Bottom
    };
    crate::plugin_tabs::view(app.ctx(), &app.plugin_tabs, place)
}

#[cfg(not(feature = "plugins"))]
fn plugin_tabs(_: &App, _: bool) -> Option<Element<'_, Message>> {
    None
}

/// See-through, the window has no ground of its own (`window_style`), so
/// the conversation and its header lay the chat's under them; the panes
/// beside them have their own. Solid, the window's ground is the chat's.
fn see_through_ground<'a>(
    app: &App,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    if app.theme.clear <= 0.0 {
        return content.into();
    }
    let ground = app.theme.surface_paint("chat");
    iced::widget::container(content)
        .style(move |_| iced::widget::container::Style {
            background: Some(ground),
            ..Default::default()
        })
        .into()
}

/// The chat's left edge, after the stage when it is beside the messages.
pub fn chat_left(app: &App) -> f32 {
    conversation_left(app) + stream_stage_width(app).map_or(0.0, |width| width + 1.0)
}

/// The conversation's left edge before the call divides its space with chat.
pub fn conversation_left(app: &App) -> f32 {
    let package = app.themes.package_layout(&app.theme.id);
    let chrome = app.themes.chrome(&app.theme.id);
    let gap = app.themes.glass_gap(&app.theme.id);
    let navigation = themed_navigation(&app.layout, &app.theme, package, chrome)
        - right_rail(package, chrome)
        + gap * 2.0;
    navigation
        + if crate::header::members_fit(app)
            && app
                .themes
                .package_layout(&app.theme.id)
                .and_then(|layout| layout.members)
                == Some(MembersSide::Left)
        {
            crate::members::shown_width(app)
        } else {
            0.0
        }
}

/// The least the stage takes beside the chat: its row of controls.
pub const STAGE_LEAST: f32 = 480.0;
/// The chat beside the stage: at least what its composer needs to write in
/// beside its buttons, and at most the width Discord's opens at.
pub const SIDE_CHAT_LEAST: f32 = 340.0;
const SIDE_CHAT_MOST: f32 = 480.0;

/// The stage's width beside the chat, or `None` where the two don't fit
/// side by side and the call goes above the messages instead.
pub fn stream_stage_width(app: &App) -> Option<f32> {
    if !stage::stream_chat(app.client.state(), &app.call) {
        return None;
    }
    let available = chat_right(app) - conversation_left(app) - 1.0;
    (available >= STAGE_LEAST + SIDE_CHAT_LEAST)
        .then(|| available - (available * 0.35).clamp(SIDE_CHAT_LEAST, SIDE_CHAT_MOST))
}

/// The conversation column's right edge: the member list's left.
pub fn chat_right(app: &App) -> f32 {
    let package = app.themes.package_layout(&app.theme.id);
    let navigation =
        right_rail(package, app.themes.chrome(&app.theme.id)) + app.themes.glass_gap(&app.theme.id);
    app.window.width
        - navigation
        - if crate::search::search_shown(app) {
            crate::search::WIDTH
        } else if crate::thread::aside_shown(app) || plugin_aside_shown(app) {
            // A plugin's side panel is as wide as the thread's.
            crate::thread::aside_width(app)
        } else if crate::header::members_fit(app)
            && crate::members::shown_width(app) > 0.0
            && app
                .themes
                .package_layout(&app.theme.id)
                .and_then(|layout| layout.members)
                .unwrap_or(MembersSide::Right)
                != MembersSide::Left
            && app
                .themes
                .package_layout(&app.theme.id)
                .and_then(|layout| layout.members)
                .unwrap_or(MembersSide::Right)
                != MembersSide::Hidden
        {
            crate::members::shown_width(app)
        } else if crate::profile::panel_shown(app) {
            crate::profile::PANEL_WIDTH
        } else {
            0.0
        }
}

/// A plugin's side panel (`aside`), while one draws and nothing of
/// Yapfast's shows beside the conversation.
#[cfg(feature = "plugins")]
fn plugin_aside(app: &App) -> Option<Element<'_, Message>> {
    plugin_aside_shown(app)
        .then(|| crate::plugin_slots::aside_panel(app.ctx()))
        .flatten()
}

#[cfg(not(feature = "plugins"))]
fn plugin_aside(_: &App) -> Option<Element<'_, Message>> {
    None
}

#[cfg(feature = "plugins")]
fn plugin_aside_shown(app: &App) -> bool {
    crate::plugin_slots::aside_shown(app)
}

#[cfg(not(feature = "plugins"))]
fn plugin_aside_shown(_: &App) -> bool {
    false
}

#[cfg(feature = "plugins")]
fn friends_strips<'a>(ctx: crate::ctx::Ctx<'a>) -> Vec<Element<'a, Message>> {
    crate::plugin_slots::strips(ctx)
}

#[cfg(not(feature = "plugins"))]
fn friends_strips<'a>(_: crate::ctx::Ctx<'a>) -> Vec<Element<'a, Message>> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_right_rail_docks_on_the_right() {
        let mut layout = yapfast_core::themes::layout::Layout::default();
        assert!(!navigation_right(Some(&layout)));
        layout.rail = Some(RailSide::Hidden);
        assert!(!navigation_right(Some(&layout)));
        layout.rail = Some(RailSide::Right);
        assert!(navigation_right(Some(&layout)));
    }
}
