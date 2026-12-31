//! The layers the view stacks: the window itself, then whatever is open
//! over it (the profile card, mention suggestions, the emoji picker, a
//! menu, the modal), each with a backdrop that takes a click outside; and
//! the theme it's drawn in.

use iced::{
    Element, Length, Point,
    widget::{Space, button, column, container, row, stack, text},
};

use crate::{
    controls::{outside, outside_menu},
    fonts,
    picker::{self, Target},
    theme::Theme,
    widgets::{Anchor, Place},
};

use super::{
    App, Message,
    layers::{Layer, Popup, Popup::Layer as L},
};

/// The zoom level's note, this far below the window's top or its bar.
const ZOOM_NOTE_TOP: f32 = 12.0;

impl App {
    pub fn view(&self) -> Element<'_, Message> {
        crate::widgets::flick::set_scroll_speed(
            f32::from(self.layout.prefs.scroll_speed()) / 100.0,
        );
        crate::widgets::flick::set_smooth(self.layout.smooth_scroll());
        crate::widgets::flick::set_kinetic(self.layout.kinetic_scroll);
        crate::widgets::flick::set_reduced_motion(self.layout.reduced_motion());
        // Whatever this returns, what it no longer shows goes at its end.
        let _viewing = self.win.pictures.view();
        if !crate::signin::workspace(self) {
            return self.frame_layers(crate::signin::view(self.ctx()));
        }
        // The window's own background is the theme's chat (`window_style`).
        // The rail and the sidebar on the rail's ground, the account's card
        // across the foot of both.
        let rail = self.theme.rail;
        let mut foot = column![];
        if let Some(dock) = crate::call::dock::view(self.ctx()) {
            foot = foot.push(dock);
        }
        // What plugins keep over the account, in or out of a call.
        #[cfg(feature = "plugins")]
        if self.client.state().plugin_slots.is_some() {
            let subject = self
                .client
                .state()
                .selected_room()
                .map_or("", |room| room.id.as_str());
            if let Some(panel) = crate::plugin_slots::account_panel(self.ctx(), subject) {
                foot = foot.push(panel);
            }
        }
        let rail_side = self
            .themes
            .package_layout(&self.theme.id)
            .and_then(|layout| layout.rail);
        // A plugin may fold the window down to the conversation
        // (`ui.hide_parts`: `rail`, `sidebar`, `account.panel`; the header
        // is the conversation's own).
        let rail_hidden = matches!(
            rail_side,
            Some(
                yapfast_core::themes::layout::RailSide::Hidden
                    | yapfast_core::themes::layout::RailSide::Top
                    | yapfast_core::themes::layout::RailSide::Tree
            )
        ) || self.plugin_hides_pane(crate::app::HiddenPane::Rail);
        let sidebar_hidden = self.plugin_hides_pane(crate::app::HiddenPane::Sidebar);
        let account_hidden = self.plugin_hides_pane(crate::app::HiddenPane::Account);
        // A plugin's fold of the channel list (`ui.fold_panes`): its sliver
        // stands in the row while folded, and the whole list lies over the
        // chat while unrolled; pinned, or unrolled into its room, it is the
        // list as ever.
        let sidebar_fold = self
            .layout
            .folds
            .sidebar
            .as_ref()
            .filter(|_| !sidebar_hidden);
        let sidebar_full = crate::sidebar::width(&self.layout, &self.theme);
        let sliver = sidebar_fold.filter(|fold| fold.folded() || fold.overlays());
        let navigation_right =
            crate::conversation::navigation_right(self.themes.package_layout(&self.theme.id));
        // A theme whose glass has a gap floats its panes apart over the
        // window's art, as the Slint build does: the navigation and the
        // conversation `gap` from each other and the window's edge, and a
        // glass account card floating `gap` inside the navigation's foot.
        let gap = self.themes.glass_gap(&self.theme.id);
        let paned = gap > 0.0;
        let glass_account = paned
            && !account_hidden
            && self
                .themes
                .glass(
                    &self.theme.id,
                    yapfast_core::themes::package::art::ArtSurface::Account,
                )
                .is_some();
        let has_dock = crate::call::dock::view(self.ctx()).is_some();
        // Room at the foot of the rail and the sidebar for the floating card.
        let foot_room = if glass_account && !has_dock {
            crate::account::HEIGHT + gap * 2.0
        } else {
            0.0
        };
        let rail_view: Element<'_, Message> = if rail_hidden {
            Space::new().width(0).into()
        } else {
            let rail = crate::theme_art::surface(
                container(crate::rail::view(&self.rail, self.ctx()))
                    .padding(iced::Padding::ZERO.bottom(foot_room)),
                self.ctx(),
                yapfast_core::themes::package::art::ArtSurface::Rail,
            );
            let rail = crate::theme_art::outlined(
                rail,
                self.ctx(),
                yapfast_core::themes::layout::BorderPlace::Panes,
                "rail",
                0.0,
                1.0,
                self.theme.outline,
            );
            let width = crate::rail::resolved_width(
                self.themes.package_layout(&self.theme.id),
                self.themes.chrome(&self.theme.id),
            );
            let rail = container(rail).width(width);
            let rail: Element<'_, Message> = if self.theme.clear > 0.0 && !paned {
                let ground = self.theme.rail;
                rail.height(Length::Fill)
                    .style(move |_| crate::style::fill(ground))
                    .into()
            } else {
                rail.into()
            };
            // Where its theme names a slider for it, a text rail's inner
            // edge drags that slider, as the sidebar's edge drags it.
            let rail: Element<'_, Message> = if self.themes.rail_resize(&self.theme.id).is_some() {
                let edge = crate::widgets::Splitter::new(
                    iced::Color::TRANSPARENT,
                    self.theme.line,
                    self.theme.faint,
                    |by| Message::Rail(crate::rail::Event::Resize(by)),
                    Message::Rail(crate::rail::Event::Resized),
                    Message::Rail(crate::rail::Event::ResetWidth),
                );
                let side = if navigation_right {
                    iced::Alignment::Start
                } else {
                    iced::Alignment::End
                };
                let edge = container(edge)
                    .width(width)
                    .height(Length::Fill)
                    .align_x(side);
                stack![rail, edge].into()
            } else {
                rail
            };
            // While the channel list folds, the rail keeps it unrolled as
            // the pointer goes back over it.
            if sidebar_fold.is_some() {
                use crate::pane_fold::{Area, Event, Pane};
                iced::widget::mouse_area(rail)
                    .on_enter(Message::Fold(Event::Enter(Pane::Sidebar, Area::Keep)))
                    .on_exit(Message::Fold(Event::Exit(Pane::Sidebar, Area::Keep)))
                    .into()
            } else {
                rail
            }
        };
        let mut rail_view = Some(rail_view);
        // A plugin's column between the rail and the list, on the rail's
        // ground, as wide as the rail (`plugin_column`).
        #[cfg(feature = "plugins")]
        let column_view: Option<Element<'_, Message>> =
            crate::plugin_column::shown(self).then(|| {
                let column = crate::theme_art::surface(
                    container(crate::rail::column_view(&self.plugin_column, self.ctx()))
                        .padding(iced::Padding::ZERO.bottom(foot_room)),
                    self.ctx(),
                    yapfast_core::themes::package::art::ArtSurface::Rail,
                );
                container(column)
                    .width(crate::plugin_column::width(self))
                    .height(Length::Fill)
                    .into()
            });
        #[cfg(not(feature = "plugins"))]
        let column_view: Option<Element<'_, Message>> = None;
        let mut column_view = column_view;
        let sidebar_content: Element<'_, Message> =
            if rail_side == Some(yapfast_core::themes::layout::RailSide::Tree) {
                column![
                    crate::sidebar::header_view(&self.sidebar, self.ctx()),
                    crate::sidebar::tree_view(&self.sidebar, self.ctx()),
                ]
                .height(Length::Fill)
                .into()
            } else {
                crate::sidebar::view(&self.sidebar, self.ctx())
            };
        let sidebar_content = crate::theme_chrome::boxed(
            sidebar_content,
            self.ctx(),
            yapfast_core::themes::chrome::Pane::Sidebar,
            &self.sidebar.header.name,
            None,
        );
        let sidebar_content = crate::theme_art::surface(
            sidebar_content,
            self.ctx(),
            yapfast_core::themes::package::art::ArtSurface::Sidebar,
        );
        let sidebar_content = crate::theme_art::outlined(
            sidebar_content,
            self.ctx(),
            yapfast_core::themes::layout::BorderPlace::Panes,
            "sidebar",
            0.0,
            1.0,
            self.theme.outline,
        );
        let package = self.themes.package_layout(&self.theme.id);
        let sidebar_content = crate::theme_art::top_left_edges(
            sidebar_content,
            self.theme.outline,
            package
                .and_then(|layout| layout.outline_width)
                .unwrap_or(1.0),
            crate::sidebar::corner(&self.theme),
        );
        // The pin at the top of a folding list, while it's unrolled or
        // pinned.
        let sidebar_content = match sidebar_fold {
            Some(fold) if fold.pin_button && !fold.folded() => crate::pane_fold::with_pin(
                self.ctx(),
                sidebar_content,
                crate::pane_fold::Pane::Sidebar,
                fold.pinned,
            ),
            _ => sidebar_content,
        };
        let mut sidebar_content = Some(sidebar_content);
        let sidebar_view = if sidebar_hidden {
            container(Space::new().width(0)).width(0)
        } else if let Some(fold) = sliver {
            // The panel covers the sliver. Keep its space, but only the
            // panel should report a viewport, since its foot takes room.
            let strip = if fold.overlays() {
                Space::new().height(Length::Fill).into()
            } else {
                crate::sidebar::sliver_view(&self.sidebar, self.ctx(), fold)
            };
            container(strip).width(fold.width)
        } else {
            // Unrolling into its room, its rows keep their width as it moves.
            let docked = sidebar_fold.map_or(sidebar_full, |fold| fold.docked(sidebar_full));
            container(
                container(
                    sidebar_content
                        .take()
                        .unwrap_or_else(|| Space::new().into()),
                )
                .width(sidebar_full),
            )
            .width(docked)
            .clip(docked < sidebar_full)
        };
        let account: Element<'_, Message> = if account_hidden {
            Space::new().height(0).into()
        } else {
            crate::theme_art::surface(
                crate::account::view(self.ctx()),
                self.ctx(),
                yapfast_core::themes::package::art::ArtSurface::Account,
            )
        };
        // A glass card is bare and fills a pane of the card's height; any
        // other card is that tall itself, with its inset under it, as on
        // main.
        let account = if glass_account {
            let account: Element<'_, Message> =
                container(account).height(crate::account::HEIGHT).into();
            container(crate::theme_art::pane(account, self.ctx(), None))
                .padding(iced::Padding {
                    top: gap,
                    right: gap,
                    bottom: gap,
                    left: gap,
                })
                .into()
        } else {
            account
        };
        // Folded to its sliver, the list's foot (the account, the call's
        // dock) goes with it: over the chat while it's unrolled.
        let mut unrolled_foot: Option<Element<'_, Message>> = None;
        let navigation_inner: Element<'_, Message> = if let Some(fold) = sliver {
            let navigation_body = if navigation_right {
                row![
                    column_view
                        .take()
                        .unwrap_or_else(|| Space::new().width(0).into()),
                    sidebar_view
                ]
            } else {
                row![
                    rail_view
                        .take()
                        .unwrap_or_else(|| Space::new().width(0).into()),
                    column_view
                        .take()
                        .unwrap_or_else(|| Space::new().width(0).into()),
                    sidebar_view
                ]
            }
            .height(Length::Fill);
            if fold.overlays() {
                unrolled_foot = Some(foot.push(account).into());
            }
            navigation_body.into()
        } else if foot_room > 0.0 {
            // The rail runs the navigation's full height and the card floats
            // over its foot, across the rail and the sidebar.
            let sidebar_view = column![sidebar_view, Space::new().height(foot_room)];
            let navigation_body = if navigation_right {
                row![
                    column_view
                        .take()
                        .unwrap_or_else(|| Space::new().width(0).into()),
                    sidebar_view
                ]
            } else {
                row![
                    rail_view
                        .take()
                        .unwrap_or_else(|| Space::new().width(0).into()),
                    column_view
                        .take()
                        .unwrap_or_else(|| Space::new().width(0).into()),
                    sidebar_view
                ]
            }
            .height(Length::Fill);
            stack![
                navigation_body,
                column![Space::new().height(Length::Fill), account]
            ]
            .into()
        } else {
            let navigation_body = if navigation_right {
                row![
                    column_view
                        .take()
                        .unwrap_or_else(|| Space::new().width(0).into()),
                    sidebar_view
                ]
            } else {
                row![
                    rail_view
                        .take()
                        .unwrap_or_else(|| Space::new().width(0).into()),
                    column_view
                        .take()
                        .unwrap_or_else(|| Space::new().width(0).into()),
                    sidebar_view
                ]
            }
            .height(Length::Fill);
            let foot = foot.push(account);
            // See-through, the navigation has no ground of its own (below),
            // so the foot takes the rail's, as it has while solid.
            let foot: Element<'_, Message> = if self.theme.clear > 0.0 && !paned {
                container(foot)
                    .style(move |_| crate::style::fill(rail))
                    .into()
            } else {
                foot.into()
            };
            column![navigation_body, foot].into()
        };
        let navigation_inner = if paned {
            crate::theme_art::pane(navigation_inner, self.ctx(), None)
        } else {
            navigation_inner
        };
        let rail_ground = if paned
            && self
                .themes
                .glass(
                    &self.theme.id,
                    yapfast_core::themes::package::art::ArtSurface::Rail,
                )
                .is_some()
        {
            iced::Color::TRANSPARENT
        } else {
            rail
        };
        let navigation_width = if sidebar_hidden {
            // The rail alone, or nothing: the conversation takes the rest.
            self.layout.plugin_column_width
                + if rail_hidden || navigation_right {
                    0.0
                } else {
                    crate::rail::resolved_width(
                        self.themes.package_layout(&self.theme.id),
                        self.themes.chrome(&self.theme.id),
                    )
                }
        } else {
            crate::conversation::themed_navigation(
                &self.layout,
                &self.theme,
                self.themes.package_layout(&self.theme.id),
                self.themes.chrome(&self.theme.id),
            ) - crate::conversation::right_rail(
                self.themes.package_layout(&self.theme.id),
                self.themes.chrome(&self.theme.id),
            )
        };
        // A floating navigation pane's ground rounds the pane's corners, and
        // without the rail in it (on the right, hidden, on top or in the
        // tree), it's the sidebar's: the account card under the list then
        // shows the list's ground round its own corners, not a square of
        // the rail's.
        let navigation_style = if paned {
            let radius = self
                .themes
                .glass_style(&self.theme.id)
                .map_or(0.0, |style| style.radius);
            let sidebar_glass = self
                .themes
                .glass(
                    &self.theme.id,
                    yapfast_core::themes::package::art::ArtSurface::Sidebar,
                )
                .is_some();
            let ground = navigation_ground(
                !navigation_right && !rail_hidden,
                rail_ground,
                sidebar_glass,
                self.theme.surface_paint("sidebar"),
            );
            iced::widget::container::Style {
                background: Some(ground),
                border: iced::Border::default().rounded(radius),
                ..Default::default()
            }
        } else if self.theme.clear > 0.0 {
            // See-through, the rail's ground lies under the rail alone
            // (below): under the sidebar too, the two would add up.
            iced::widget::container::Style::default()
        } else {
            crate::style::fill(rail_ground)
        };
        let navigation = container(navigation_inner)
            .width(navigation_width)
            .height(Length::Fill)
            .style(move |_| navigation_style);
        // The sidebar's edge drags it wider or narrower.
        let splitter = crate::widgets::Splitter::new(
            iced::Color::TRANSPARENT,
            self.theme.line,
            self.theme.faint,
            move |by| Message::Side(crate::sidebar::Event::Resize(by)),
            Message::Side(crate::sidebar::Event::Resized),
            Message::Side(crate::sidebar::Event::ResetWidth),
        );
        let splitter = container(splitter)
            .width(navigation_width)
            .align_x(iced::Alignment::End);
        // Nothing to drag without the list, or with its sliver alone.
        let navigation: Element<'_, Message> = if sidebar_hidden || sliver.is_some() {
            navigation.into()
        } else {
            stack![navigation, splitter].into()
        };
        // See-through and frosted, each pane its own sheet of glass, or
        // the whole window one (below).
        let see = self.see_through();
        let (pane_frost, window_frost) = (
            see.frosted() && see.each_pane,
            see.frosted() && !see.each_pane,
        );
        let navigation: Element<'_, Message> = if pane_frost {
            crate::see_through::frost(navigation, &see, &self.theme)
        } else {
            navigation
        };
        // The chat's ground, art and glass under the whole conversation,
        // header and member list included, as in the Slint build.
        let conversation = crate::theme_art::outlined(
            crate::theme_art::surface(
                crate::conversation::conversation(self),
                self.ctx(),
                yapfast_core::themes::package::art::ArtSurface::Chat,
            ),
            self.ctx(),
            yapfast_core::themes::layout::BorderPlace::Panes,
            "chat",
            0.0,
            1.0,
            self.theme.outline_chat,
        );
        // Continue the sidebar's top edge without moving the chat header.
        let conversation = if package.is_none() && !paned {
            stack![
                conversation,
                crate::controls::bar(self.theme.outline_chat, Length::Fill, 1)
            ]
            .into()
        } else {
            conversation
        };
        let conversation = if paned {
            crate::theme_art::pane(conversation, self.ctx(), None)
        } else {
            conversation
        };
        let conversation = if pane_frost {
            crate::see_through::frost(conversation, &see, &self.theme)
        } else {
            conversation
        };
        let main: Element<'_, Message> = row![navigation, conversation]
            .spacing(gap)
            .padding(gap)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
        // The folded list unrolled over the chat, from the sliver's left
        // edge, its foot under it, with the theme's shadow.
        let main: Element<'_, Message> = match (sliver, sidebar_content.take()) {
            (Some(fold), Some(content)) if fold.overlays() => {
                let left = gap
                    + self.layout.plugin_column_width
                    + if rail_hidden || navigation_right {
                        0.0
                    } else {
                        crate::rail::resolved_width(
                            self.themes.package_layout(&self.theme.id),
                            self.themes.chrome(&self.theme.id),
                        )
                    };
                let mut panel = column![content].height(Length::Fill);
                if let Some(foot) = unrolled_foot.take() {
                    panel = panel.push(foot);
                }
                let panel = crate::pane_fold::unrolled(
                    self.ctx(),
                    panel.into(),
                    crate::pane_fold::Pane::Sidebar,
                    sidebar_full,
                );
                stack![
                    main,
                    row![Space::new().width(left), panel].height(Length::Fill)
                ]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
            }
            _ => main,
        };
        // A theme's rail on the right runs down the window's right edge,
        // beside the floating panes; the sidebar stays on the left.
        let main: Element<'_, Message> = match rail_view.take() {
            // In a theme whose panes float, the rail is a pane of its own
            // `gap` from the window's edge, as Slint lays it.
            Some(rail) if navigation_right && paned => row![
                main,
                container(crate::theme_art::pane(rail, self.ctx(), None)).padding(iced::Padding {
                    top: gap,
                    right: gap,
                    bottom: gap,
                    left: 0.0,
                })
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
            Some(rail) if navigation_right => row![main, rail]
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
            _ => main,
        };
        let base: Element<'_, Message> = if rail_side
            == Some(yapfast_core::themes::layout::RailSide::Top)
        {
            let top = crate::theme_art::surface(
                crate::rail::top_view(&self.rail, self.ctx()),
                self.ctx(),
                yapfast_core::themes::package::art::ArtSurface::Rail,
            );
            let top = crate::theme_art::outlined(
                top,
                self.ctx(),
                yapfast_core::themes::layout::BorderPlace::Panes,
                "rail",
                0.0,
                1.0,
                self.theme.outline,
            );
            let top = container(top)
                .width(Length::Fill)
                .height(crate::rail::themed_top_height(
                    self.themes.package_layout(&self.theme.id),
                ));
            column![top, main]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            main
        };
        let base: Element<'_, Message> = match theme_topbar(self) {
            Some(bar) => column![bar, base]
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
            None => base,
        };
        let base = crate::theme_art::surface(
            base,
            self.ctx(),
            yapfast_core::themes::package::art::ArtSurface::Window,
        );
        let base = if window_frost {
            crate::see_through::frost(base, &see, &self.theme)
        } else {
            base
        };
        // Always a stack, so the window's widget state stays as overlays
        // come and go: the card, the suggestions, the picker, a menu, the
        // modal, each over the last.
        let mut layers = stack![base];
        // A peek beside the sidebar, under everything that opens.
        if let Some(peek) = crate::peek::view(self, self.ctx()) {
            layers = layers.push(peek);
        }
        if let Some(face) = crate::rail::drag_face(self) {
            layers = layers.push(face);
        }
        // A row dragged toward the conversation for a plugin: the drop zone
        // and its copy.
        if let Some(zone) = crate::row_drag::view(self) {
            layers = layers.push(zone);
        }
        // A role's card, under the card of someone on it.
        if let Some(role) = crate::info_cards::role_layers(&self.cards, &self.profiles, self.ctx())
        {
            layers = layers.extend(
                role.into_iter()
                    .map(|layer| self.popup(L(Layer::RoleCard), layer)),
            );
        }
        if let Some(card) = crate::profile::card_view(self.ctx()) {
            layers = layers
                .push(outside(
                    Message::Profile(crate::profile::Event::Close),
                    false,
                ))
                .push(self.popup(L(Layer::Card), card));
        }
        // The picker for a dialog's emoji opens over the dialog.
        let mut over_dialogs = None;
        // One opened on the Game Overlay shows there.
        if !self.overlay.open
            && let Some(picker) = self.win.picker.get()
        {
            let shown = picker::view(picker, self.ctx());
            let size = picker.size();
            let place = match &picker.target {
                // Over the emoji button, its right edge level with the button's.
                Target::Composer => {
                    let right = crate::conversation::chat_right(self) - 8.0 - 4.0;
                    let bottom = crate::composer::composer_buttons_top(self) - 8.0;
                    Place::new(shown, Point::new(right - size.width, bottom), 8.0)
                        .anchor(Anchor::Bottom)
                }
                // Over the edit's field, at the timeline's right.
                Target::Edit => {
                    let right = crate::conversation::chat_right(self) - 16.0;
                    let bottom = crate::edit::edit_top(self)
                        .unwrap_or(crate::composer::composer_top(self))
                        - 8.0;
                    Place::new(shown, Point::new(right - size.width, bottom), 8.0)
                        .anchor(Anchor::Bottom)
                }
                Target::React(_, at) | Target::Status(at) | Target::Poll(_, at) => {
                    Place::new(shown, *at, 8.0).anchor(Anchor::Pointer)
                }
            };
            if matches!(picker.target, Target::Status(_) | Target::Poll(..)) {
                over_dialogs = Some(place);
            } else {
                layers = layers
                    .push(outside(Message::Picker(picker::Event::Close), false))
                    .push(place);
            }
        }
        for layer in crate::call::dm::call_layers(self) {
            layers = layers.push(layer);
        }
        if let Some(viewer) = crate::call::corner::clip_viewer(self) {
            layers = layers.push(viewer);
        }
        // One opened on the Game Overlay shows there.
        if !self.overlay.open
            && let Some(popup) =
                crate::call::popups::call_popup_view(self.ctx(), self.shell.frame.width)
        {
            layers = layers
                .push(outside(Message::Call(crate::call::Event::Close), false))
                .push(popup);
        }
        // Open, or closed and drawn going, as the tag's card below.
        if let Some(settings) = self.win.settings.get().or(self.win.settings.leaving()) {
            layers = layers.push(self.popup(
                L(Layer::Settings),
                crate::settings::view(settings, self.ctx()),
            ));
        }
        if let Some(settings) = self
            .server_screen
            .get()
            .and_then(|screen| crate::server_settings::view(screen, self.ctx()))
        {
            layers = layers.push(self.popup(L(Layer::ServerSettings), settings));
        }
        if let Some(settings) = self
            .channel_screen
            .get()
            .and_then(|screen| crate::channel_settings::view(screen, self.ctx()))
        {
            layers = layers.push(self.popup(L(Layer::ChannelSettings), settings));
        }
        // Over the settings, as a member's from Members.
        if let Some(full) = crate::profile::full_profile_view(self.ctx()) {
            layers = layers.push(self.popup(Popup::FullProfile, full));
        }
        if let Some(editor) = crate::profile::editor::profile_editor_view(self.ctx()) {
            layers = layers.push(self.popup(L(Layer::ProfileEditor), editor));
        }
        // A mutual server's, over the profile that lists it.
        if let Some(server) =
            crate::info_cards::server_layers(&self.cards, &self.profiles, self.ctx())
        {
            layers = layers.extend(
                server
                    .into_iter()
                    .map(|layer| self.popup(L(Layer::ServerCard), layer)),
            );
        }
        if let Some(expression) =
            crate::info_cards::expression_layers(&self.cards, &self.profiles, self.ctx())
        {
            layers = layers.extend(
                expression
                    .into_iter()
                    .map(|layer| self.popup(L(Layer::ExpressionCard), layer)),
            );
        }
        // A server tag's, over the profile or the messages it's on.
        if let Some(card) = self.win.tag_card.get().or(self.win.tag_card.leaving()) {
            layers = layers.extend(
                crate::tag_card::layers(card, self.ctx())
                    .into_iter()
                    .map(|layer| self.popup(L(Layer::TagCard), layer)),
            );
        }
        if let Some(popover) = crate::status::popover_view(&self.status, self.ctx()) {
            layers = layers
                .push(outside(Message::Status(crate::status::Event::Close), false))
                .push(popover);
        }
        if let Some(dialog) = crate::status::dialog_view(&self.status, self.ctx()) {
            layers = layers.push(self.popup(L(Layer::StatusEditor), dialog));
        }
        for (layer, dialog) in [
            (
                Layer::NewDm,
                crate::switcher::new_dm_view(&self.quick, self.ctx()),
            ),
            (
                Layer::Poll,
                crate::switcher::poll_view(&self.quick, self.ctx()),
            ),
            (
                Layer::Switcher,
                crate::switcher::switcher_view(&self.quick, self.ctx()),
            ),
            (
                Layer::ServerDialog,
                crate::server_dialogs::view(&self.server_dialogs, self.ctx()),
            ),
            (
                Layer::LinkDialog,
                crate::link_dialogs::view(&self.link_dialogs, self.ctx()),
            ),
            (
                Layer::Boosts,
                crate::sidebar::boosts::view(&self.sidebar, self.ctx()),
            ),
        ] {
            if let Some(dialog) = dialog {
                layers = layers.push(self.popup(L(layer), dialog));
            }
        }
        if let Some(place) = over_dialogs {
            layers = layers
                .push(outside(Message::Picker(picker::Event::Close), false))
                .push(place);
        }
        if let Some(popout) = crate::search_popout::view(self.ctx()) {
            layers = layers.push(popout);
        }
        if let Some(dialog) = crate::search_filters::view(self.ctx()) {
            layers = layers.push(self.popup(L(Layer::SearchFilters), dialog));
        }
        if let Some(popover) =
            crate::header_popovers::view(&self.popovers, &self.header.name, self.ctx())
        {
            layers = layers.push(self.popup(L(Layer::HeaderPopover), popover));
        }
        if let Some(modal) = crate::bot_modal::view(&self.modal, self.ctx()) {
            layers = layers.push(modal);
        }
        if let Some(viewer) = crate::image_viewer::view(&self.viewer, self.ctx()) {
            layers = layers.push(viewer);
        }
        // A menu opened from the inbox shows over it (`frame_layers`).
        if let Some(menu) = self
            .win
            .menu
            .as_ref()
            .filter(|menu| menu.window.is_none())
            .filter(|_| !crate::window_bar::inbox_shown(self))
            .and_then(|menu| crate::menus::view(menu, self.ctx()))
        {
            layers = layers
                .push(outside_menu(Message::Menu(crate::menus::Event::Close)))
                .push(menu);
        }
        if let Some(window) = crate::reactions::view(&self.reactions, self.ctx()) {
            layers = layers.push(self.popup(L(Layer::Reactions), window));
        }
        if let Some(modal) = self.delete_preview.view(self.confirm_focus, self.ctx()) {
            layers = layers.push(modal);
        }
        if let Some(dialog) = crate::person_menu::view(&self.person, self.ctx()) {
            layers = layers.push(self.popup(L(Layer::PersonDialog), dialog));
        }
        if let Some(dialog) = crate::friends::add_friend_view(self.ctx()) {
            layers = layers.push(self.popup(L(Layer::AddFriend), dialog));
        }
        if let Some(forward) = crate::forward::view(&self.forward, self.ctx()) {
            layers = layers.push(self.popup(L(Layer::Forwarding), forward));
        }
        // Plugins' toasts float in a corner over the window, under the
        // dialogs plugins ask and Yapfast's own questions.
        // Streamer mode's own card stands in their stack, or alone.
        #[cfg(feature = "plugins")]
        let toasts = crate::plugin_toasts::layer(self.ctx());
        #[cfg(not(feature = "plugins"))]
        let toasts: Option<Element<'_, Message>> = None;
        if let Some(toasts) = toasts.or_else(|| crate::privacy_notice::layer(self.ctx())) {
            layers = layers.push(toasts);
        }
        // The dialogs plugins ask, over the window, under Yapfast's own
        // questions (the leaving dialog, MFA, a plugin's site question), so
        // a plugin's drawing can never cover one.
        #[cfg(feature = "plugins")]
        if self.client.state().plugin_slots.is_some() {
            let subject = self
                .client
                .state()
                .selected_room()
                .map_or("", |room| room.id.as_str());
            if let Some(dialog) = crate::plugin_slots::dialog(self.ctx(), subject) {
                layers = layers.push(self.popup(L(Layer::PluginDialog), dialog));
            }
        }
        // Plugins' overlays, over everything a plugin draws and under
        // Yapfast's own questions; a click goes through them.
        #[cfg(feature = "plugins")]
        if let Some(overlay) = crate::plugin_overlay::layer(self) {
            layers = layers.push(overlay);
        }
        // A plugin recording the microphone is named at the top, over all a
        // plugin draws, for as long as it records.
        #[cfg(feature = "plugins")]
        if let Some(bar) = crate::plugin_slots::recording_bar(self.ctx()) {
            layers = layers.push(bar);
        }
        #[cfg(feature = "plugins")]
        if let Some(consent) = crate::plugin_safe::view(self.crash_later, self.ctx())
            .or_else(|| crate::dialogs::consent_view(self.ctx()))
            .or_else(|| crate::dialogs::powerful_view(self.ctx()))
            .or_else(|| crate::dialogs::sign_in_view(&self.sign_in_paste, self.ctx()))
        {
            layers = layers.push(self.popup(L(Layer::PluginConsent), consent));
        }
        if let Some(leaving) = crate::dialogs::leaving_view(
            self.leaving.as_deref(),
            self.leaving_from.as_deref(),
            self.ctx(),
        ) {
            layers = layers.push(self.popup(L(Layer::Leaving), leaving));
        }
        if let Some(asking) = crate::dialogs::suppress_view(self.suppressing.as_deref(), self.ctx())
        {
            layers = layers.push(self.popup(L(Layer::Suppress), asking));
        }
        if let Some(drop) = crate::uploads::drop_view(self.ctx()) {
            layers = layers.push(drop);
        }
        if let Some(dialog) = crate::accounts::view(&self.accounts, self.ctx()) {
            layers = layers.push(self.popup(L(Layer::ManageAccounts), dialog));
        }
        if let Some(prompt) = crate::mfa::view(&self.mfa, self.ctx()) {
            layers = layers.push(self.popup(L(Layer::Mfa), prompt));
        }
        // A theme on trial's banner, over everything as Slint's is.
        if let Some(banner) = crate::settings::trial_banner(self.ctx()) {
            layers = layers.push(banner);
        }
        // While the keys are on the messages a press says so, for one off
        // the list to take them (`timeline::keys::follow_press`).
        let layers: Element<'_, Message> = layers.width(Length::Fill).height(Length::Fill).into();
        let layers = crate::theme_effects::window_tint(
            crate::theme_art::overlays(layers, self.ctx()),
            self.ctx(),
        );
        let content = crate::widgets::RightPress::spot(layers, &self.pressed).telling(
            (self.keyed.is_some() || self.sidebar.tree_cursor.is_some())
                .then_some(Message::Nothing),
        );
        // A middle click scrolls the list under it towards the pointer.
        let theme = &self.theme;
        let arrow = |icon| {
            self.look()
                .icon(icon, 10, crate::theme::rgb(theme.secondary))
        };
        let content = crate::widgets::Autoscroll::new(
            content,
            &[crate::timeline::TIMELINE, crate::thread::LIST],
            crate::widgets::AutoscrollLook {
                ground: theme.raised,
                edge: theme.line,
                dot: theme.secondary,
                up: arrow(crate::pictures::Icon::ChevronUp),
                down: arrow(crate::pictures::Icon::ChevronDown),
            },
        );
        self.frame_layers(content)
    }

    /// The window's content under the title bar, when Yapfast draws one,
    /// where it takes the window's place (`self.window` is its size), and
    /// over it the zoom level's note, the inbox, the bar and the edges that
    /// resize the window. Ctrl and the wheel zoom over all of it.
    fn frame_layers<'a>(
        &'a self,
        content: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let mut layers = stack![crate::widgets::Below::new(
            content,
            crate::window_bar::bar_height(self)
        )];
        if let Some(note) = self.zoom_note_view() {
            layers = layers.push(note);
        }
        if let Some(inbox) = crate::window_bar::inbox_view(self) {
            layers = layers.push(inbox);
            // Its filter menu, over it.
            if let Some(menu) = self
                .win
                .menu
                .as_ref()
                .filter(|menu| menu.window.is_none())
                .and_then(|menu| crate::menus::view(menu, self.ctx()))
            {
                layers = layers
                    .push(outside_menu(Message::Menu(crate::menus::Event::Close)))
                    .push(menu);
            }
        }
        if let Some(bar) = crate::window_bar::window_bar(self) {
            layers = layers.push(column![bar, Space::new().height(Length::Fill)]);
        }
        if let Some(edges) = crate::window_bar::resize_edges(self) {
            layers = layers.push(edges);
        }
        if let Some(fade) = self.theme_fade.view() {
            layers = layers.push(fade);
        }
        let frame =
            crate::widgets::CtrlWheel::new(layers, zoom_turn, yapfast_core::zoom::Wheel::reset);
        // A display change can alter the logical layout independently of
        // a window resize event. Fit the overlays to the room iced lays out.
        iced::widget::sensor(frame)
            .on_resize(|size| Message::Shell(crate::shell::Event::Resized(size)))
            .into()
    }

    /// The zoom level, a moment after it changes.
    fn zoom_note_view(&self) -> Option<Element<'_, Message>> {
        self.shell.zoom_note?;
        let theme = &self.theme;
        let surface = yapfast_core::themes::package::art::ArtSurface::Toast;
        let decorated =
            self.themes.decorates(&theme.id, surface) || theme.package_paint("raised").is_some();
        let tip = if decorated {
            iced::Color::TRANSPARENT
        } else {
            theme.tooltip
        };
        let note = container(
            iced::widget::text(format!("{:.0}%", self.shell.zoom * 100.0))
                .size(15)
                .font(fonts::BOLD)
                .color(theme.text),
        )
        .padding([0, 14])
        .height(36)
        .align_y(iced::Alignment::Center)
        .style(move |_| iced::widget::container::Style {
            border: theme.surface_border("toast", 18.0, 0.0, iced::Color::TRANSPARENT),
            shadow: theme.surface_shadow("toast", crate::style::raised_shadow()),
            ..crate::style::rounded(tip, theme.surface_radius("toast", 18.0))
        });
        let note = crate::theme_art::surface(note, self.ctx(), surface);
        Some(
            column![
                Space::new().height(crate::window_bar::bar_height(self) + ZOOM_NOTE_TOP),
                container(note).center_x(Length::Fill)
            ]
            .into(),
        )
    }

    pub fn window_style(&self, theme: &iced::Theme) -> iced::theme::Style {
        iced::theme::Style {
            // See-through, the panes' own grounds are all the window has,
            // and the overlay's widgets all it has.
            background_color: if self.theme.clear > 0.0 || crate::overlay::is_theme(theme) {
                iced::Color::TRANSPARENT
            } else {
                self.theme.chat
            },
            text_color: self.theme.text,
        }
    }

    pub fn theme(&self) -> iced::Theme {
        self.theme.iced()
    }

    /// A window's theme: the overlay's is told apart, as the style of a
    /// window's ground hears of its theme alone.
    pub fn theme_of(&self, id: iced::window::Id) -> iced::Theme {
        if crate::overlay::is(self, id) {
            crate::overlay::theme()
        } else {
            self.theme()
        }
    }

    /// Shows the window in another theme, built in or the person's own, and
    /// keeps the choice, as Appearance and Themes do. Returns whether there's such a
    /// theme. Pictures are rebuilt because an installed theme may opt into
    /// recolouring or dithering them; what the client drew in the old colours
    /// (icons, dots and styled names) is drawn again too.
    pub fn choose_theme(&mut self, id: &str) -> bool {
        let Some(theme) = self.themes.find(id) else {
            return false;
        };
        self.themes.choose(self.client.root(), &theme.id);
        self.show_theme(theme);
        if self.theme_icon_changed() {
            self.requests
                .push(crate::ctx::Request::Changed(crate::ctx::Pref::DesktopIcon(
                    crate::desktop::IconTarget::Application,
                )));
        }
        self.theme_applied();
        true
    }

    /// Feedback for deliberately applying a theme. Live previews, option
    /// sliders, readability changes and cache refreshes use
    /// [`Self::show_theme`] without replaying this cue or particle burst.
    pub(crate) fn theme_applied(&self) {
        self.cue(yapfast_core::themes::media::SoundSlot::ThemeApplied);
        self.themes.particle_event(
            &self.theme.id,
            yapfast_core::themes::package::art::Trigger::ThemeApplied,
            None,
        );
    }

    /// Whether a protected screen is up: sign-in, a link's confirmation
    /// (leaving, OAuth, a gift) or a theme's review. While one is, the window
    /// shows the stock look with no theme's palette, faces, icons, art,
    /// overlays, tint or particles, so a theme can't dress up or paint over
    /// what it asks the person to judge.
    pub fn protected(&self) -> bool {
        let state = self.client.state();
        !crate::signin::workspace(self)
            || self.leaving.is_some()
            || state.oauth.is_some()
            || state.gift.is_some()
            || self
                .win
                .settings
                .get()
                .is_some_and(crate::settings::Settings::protected)
    }

    /// The theme the window should show now: the stock look on a protected
    /// screen, else what Settings previews, else the theme chosen or tried.
    pub fn wanted_theme(&self) -> Theme {
        if self.protected() {
            return crate::themes::stock_theme();
        }
        let mut theme = self
            .win
            .settings
            .get()
            .and_then(crate::settings::Settings::preview)
            .cloned()
            .unwrap_or_else(|| self.themes.shown());
        // A preview kept since may have older metrics than its package.
        self.themes.refresh_metrics(&mut theme);
        theme
    }

    /// Ctrl+Shift+T: the way back from a theme package that made the
    /// window hard to use. A trial ends as Revert ends it, `--theme-dev`'s
    /// theme stops, a draft Settings previews goes, and a package chosen
    /// is turned off and kept off, so no package shows. A palette theme
    /// chosen stays as it is.
    pub(crate) fn turn_package_off(&mut self) {
        let chosen = self.themes.chosen_package();
        let tried = self.themes.trial().is_some();
        let dev = self.themes.dev_shown();
        let previewed = self
            .win
            .settings
            .get()
            .and_then(crate::settings::Settings::preview)
            .is_some_and(Theme::packaged);
        if !chosen && !tried && !dev && !previewed {
            return;
        }
        if let Some(settings) = self.win.settings.get_mut() {
            settings.drop_preview();
        }
        self.themes.clear_creator_preview();
        crate::settings::theme_marketplace::revert_trial(&mut self.themes, &mut self.layout);
        self.themes.turn_dev_off();
        if chosen {
            self.themes.turn_off(self.client.root());
            self.layout.theme = None;
            self.layout.previous_theme = self.themes.previous().map(|(id, _)| id.to_owned());
        }
        self.requests
            .push(crate::ctx::Request::Changed(crate::ctx::Pref::Theme));
    }

    /// Shows [`Self::wanted_theme`].
    pub fn show_wanted_theme(&mut self) {
        self.show_theme(self.wanted_theme());
    }

    /// Shows the stock look when a protected screen comes up and the
    /// theme again when it goes. Whether the look changed.
    pub(crate) fn follow_protected(&mut self) -> bool {
        let protected = self.protected();
        if protected == self.shown_protected {
            return false;
        }
        self.shown_protected = protected;
        self.show_wanted_theme();
        true
    }

    /// Shows the window in `theme` without keeping it, as the theme
    /// editor shows what's edited.
    /// Shows `theme`, the one the person chose or a screen previews: with the
    /// plugins' colours over it while any sets one and no protected screen
    /// shows (`plugins_ui::dress`).
    /// Whether a plugin hides one of the window's panes (`ui.hide_parts`).
    pub(crate) fn plugin_hides_pane(&self, pane: crate::app::HiddenPane) -> bool {
        #[cfg(feature = "plugins")]
        {
            use yapfast_core::plugins::ui::Part;
            let part = match pane {
                crate::app::HiddenPane::Rail => Part::Rail,
                crate::app::HiddenPane::Sidebar => Part::Sidebar,
                crate::app::HiddenPane::Header => Part::Header,
                crate::app::HiddenPane::Account => Part::AccountPanel,
                crate::app::HiddenPane::Members => Part::Members,
            };
            crate::plugins_ui::hides(self.plugin_ui.as_deref(), part)
        }
        #[cfg(not(feature = "plugins"))]
        {
            let _ = pane;
            false
        }
    }

    pub fn show_theme(&mut self, theme: Theme) {
        self.theme_fade = Default::default();
        #[cfg(feature = "plugins")]
        {
            // Plugins read the person's own colours (`ui.colors`), never
            // another plugin's over them.
            let colours = crate::plugins_ui::stock_colours(&theme);
            if self.client.state().theme_colours != colours {
                self.client
                    .dispatch(yapfast_core::application::Action::ThemeColours(colours));
            }
            let overrides = self.plugin_ui.clone();
            self.looks.dress(theme, overrides.as_deref());
            crate::plugins_ui::dress(self);
        }
        #[cfg(not(feature = "plugins"))]
        self.put_theme(theme);
    }

    /// Paints with `theme` from now on, laying out again what was laid out in
    /// the old one's inks.
    pub fn put_theme(&mut self, theme: Theme) {
        // The desktop shows through its grounds as See-through has it.
        let see = self
            .layout
            .see_through
            .with_theme(self.themes.window(&theme.id));
        let theme = theme.see_through(see.clear());
        // The same theme again changes nothing. It is told from the one put
        // last, not from the one drawn with, which the window has touched
        // since (settle's reduced motion and refreshed metrics, the accent's
        // steps): put after every message, that laid every row out again.
        #[cfg(feature = "plugins")]
        {
            if self.looks.put.as_ref() == Some(&theme) {
                return;
            }
            self.looks.put = Some(theme.clone());
        }
        #[cfg(not(feature = "plugins"))]
        if theme == self.theme {
            return;
        }

        self.win.icons.replace(self.themes.icons(&theme.id));
        self.themes.apply_sounds(&theme.id);
        // The CPU renderer keeps what lies under a changing layer only under art or glass (patch 32).
        iced_tiny_skia::set_keep_backdrop(
            yapfast_core::themes::package::art::ArtSurface::ALL
                .iter()
                .any(|&surface| self.themes.decorates(&theme.id, surface)),
        );
        self.accent_started = std::time::Instant::now();
        // A reinstalled package keeps its id: take its cues afresh.
        crate::themes::forget_synced_cues();
        self.sync_cues();
        // Content media and Performance can change without changing the
        // palette-valued Theme. Converted stills, fitter jobs and animation
        // players must all restart under the newly resolved content look.
        self.win.pictures.forget();
        // Two resolutions of a package can share every colour while
        // their fonts, spacing, shapes, layout or art differ, so what's
        // laid out or cached always goes after a theme is shown.
        crate::fonts::set_default_family(body_family(&theme));
        // What the theme before made for its art goes with it.
        if theme.id != self.theme.id {
            crate::theme_art::forget_pictures();
            crate::theme_chrome::forget_letters();
        }
        let _old = std::mem::replace(&mut self.theme, theme);
        #[cfg(feature = "plugins")]
        self.plugin_kept.forget_cards();
        self.show_roster(false);
        // A companion can change faces, type sizes, row spacing, avatar
        // geometry or message layout while every palette field stays the
        // same. Re-measure both conversations instead of merely recolouring
        // the cached text from `old`.
        let none = super::Messages::default();
        self.measure(&none, true);
        crate::thread::theme_changed(self);
        self.dirty = true;
        self.header.topic = None;
        self.popovers.forget_laid();
        crate::search::forget_found(self);
        crate::forum::forget_guidelines(self);
        self.drafts.starter = None;
    }
}

/// A floating navigation pane's ground: the rail's when the rail is in it,
/// else the sidebar's paint, clear under the sidebar's glass, as
/// `theme_art::surface` lays no solid ground under glass.
fn navigation_ground(
    rail_inside: bool,
    rail_ground: iced::Color,
    sidebar_glass: bool,
    sidebar_paint: iced::Background,
) -> iced::Background {
    if rail_inside {
        rail_ground.into()
    } else if sidebar_glass {
        iced::Color::TRANSPARENT.into()
    } else {
        sidebar_paint
    }
}

/// A package's tiling-window-manager-style bar. It uses the existing rail
/// navigation messages, so its numbered workspaces are fully usable even
/// when the rest of Wired's layout remains stock.
fn theme_topbar(app: &App) -> Option<Element<'_, Message>> {
    use yapfast_core::{application::Navigation, themes::chrome};

    let chrome = app.themes.chrome(&app.theme.id)?;
    let bar = chrome.topbar.as_ref()?;
    let state = app.client.state();
    let current_server = match &state.navigation {
        Navigation::Server(id) => Some(id.as_str()),
        _ => None,
    };
    let server_name = current_server
        .and_then(|id| state.servers.iter().find(|server| server.id == id))
        .map_or("", |server| server.name.as_str());
    let now_playing = state
        .discord_playing
        .as_ref()
        .map_or("", |playing| playing.name.as_str());
    let time = yapfast_core::clock::time_on(
        yapfast_core::clock::now_ms() / 1000,
        app.layout.prefs.twelve_hour(),
    );
    let values = [
        ("name", app.account.name.as_str()),
        ("server", server_name),
        ("channel", app.header.name.as_str()),
        ("now_playing", now_playing),
        ("time", time.as_str()),
    ];
    let centre = chrome::fill(&bar.centre, &values);
    let right = chrome::fill(&bar.right, &values);
    let ground = bar.ground.map_or(app.theme.rail, crate::themes::argb);
    let muted = bar.text.map_or(app.theme.muted, crate::themes::argb);
    let current = bar.current.map_or(app.theme.text, crate::themes::argb);
    let underline = bar.underline.map_or(app.theme.accent, crate::themes::argb);
    let line = bar.line.map_or(app.theme.line, crate::themes::argb);
    let mut workspaces = row![].spacing(2).align_y(iced::Alignment::Center);
    if let Some(home) = bar.home.as_deref() {
        let selected = matches!(state.navigation, Navigation::DirectMessages);
        workspaces = workspaces.push(topbar_workspace(
            home.to_owned(),
            bar.size,
            if selected { current } else { muted },
            underline,
            selected,
            Message::Rail(crate::rail::Event::Home),
            muted,
            current,
        ));
    }
    let spaces = topbar_server_workspaces(&state.servers, current_server, bar.from);
    for (index, (server, selected)) in spaces.into_iter().take(bar.workspaces as usize).enumerate()
    {
        workspaces = workspaces.push(topbar_workspace(
            (index + 1).to_string(),
            bar.size,
            if selected { current } else { muted },
            underline,
            selected,
            Message::Rail(crate::rail::Event::Server(server)),
            muted,
            current,
        ));
    }
    // As in Slint: the workspaces at the left, the centre label in the
    // window's middle, the right label at its right.
    let font = crate::theme_chrome::mono(app.ctx());
    Some(
        container(stack![
            row![
                workspaces,
                Space::new().width(Length::Fill),
                text(right).size(bar.size).font(font).color(muted)
            ]
            .spacing(10)
            .height(Length::Fill)
            .align_y(iced::Alignment::Center),
            container(text(centre).size(bar.size).font(font).color(muted))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(iced::Alignment::Center)
                .align_y(iced::Alignment::Center),
        ])
        .height(bar.height)
        .padding([0, 8])
        .style(move |_| iced::widget::container::Style {
            background: Some(ground.into()),
            border: iced::Border {
                color: line,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .into(),
    )
}

/// Server ids represented by the top bar, in the rail's order. Folder
/// workspaces collapse each contiguous folder to the selected server in it,
/// or its first server when none is selected.
fn topbar_server_workspaces(
    servers: &[std::sync::Arc<yapfast_core::chat::ChatServer>],
    current: Option<&str>,
    from: yapfast_core::themes::chrome::Workspaces,
) -> Vec<(String, bool)> {
    let mut spaces = Vec::new();
    match from {
        yapfast_core::themes::chrome::Workspaces::Servers => {
            spaces.extend(
                servers
                    .iter()
                    .map(|server| (server.id.clone(), current == Some(server.id.as_str()))),
            );
        }
        yapfast_core::themes::chrome::Workspaces::Folders => {
            let mut servers = servers.iter().peekable();
            while let Some(server) = servers.next() {
                let Some(folder) = &server.folder else {
                    spaces.push((server.id.clone(), current == Some(server.id.as_str())));
                    continue;
                };
                let mut target = server;
                let mut selected = current == Some(server.id.as_str());
                while let Some(next) = servers.next_if(|next| next.folder.as_ref() == Some(folder))
                {
                    if current == Some(next.id.as_str()) {
                        target = next;
                        selected = true;
                    }
                }
                spaces.push((target.id.clone(), selected));
            }
        }
    }
    spaces
}

/// One top-bar workspace, with the current workspace's checked underline
/// colour. The action remains the rail's ordinary navigation message.
#[allow(
    clippy::too_many_arguments,
    reason = "each part it draws is its own input"
)]
fn topbar_workspace<'a>(
    words: String,
    size: f32,
    ink: iced::Color,
    underline: iced::Color,
    selected: bool,
    message: Message,
    rest: iced::Color,
    lit: iced::Color,
) -> Element<'a, Message> {
    // The underline as wide as the words (a Fill bar would widen the
    // workspace to the whole bar).
    let rule: Element<'a, Message> = if selected {
        crate::controls::bar(
            underline,
            Length::Fixed(words.chars().count() as f32 * size * 0.62 + 2.0),
            2,
        )
        .into()
    } else {
        Space::new().height(2).into()
    };
    button(
        column![text(words).size(size).color(ink), rule]
            .spacing(1)
            .align_x(iced::Alignment::Center),
    )
    .padding([1, 6])
    .on_press(message)
    .style(crate::controls::ink_style(rest, lit))
    .into()
}

/// What a turn of the wheel with Ctrl held comes to: the zoom's step,
/// as `zoom::Wheel` makes it of a notch or 60 px of a touchpad.
fn zoom_turn(
    wheel: &mut yapfast_core::zoom::Wheel,
    delta: iced::mouse::ScrollDelta,
) -> Option<Message> {
    let step = match delta {
        iced::mouse::ScrollDelta::Lines { y, .. } => wheel.lines(f64::from(y)),
        iced::mouse::ScrollDelta::Pixels { y, .. } => wheel.pixels(f64::from(y)),
    };
    step.map(|step| Message::Shell(crate::shell::Event::ZoomStep(step)))
}

/// A theme's body face, which Slint makes the default face of every text
/// that names none (`default-font-family`); `None` for the app's own.
pub fn body_family(theme: &crate::theme::Theme) -> Option<&'static str> {
    match theme.font("body", crate::fonts::REGULAR).family {
        iced::font::Family::Name(name) => Some(name),
        _ => None,
    }
}

#[cfg(test)]
mod chrome_tests {
    use super::*;
    use yapfast_core::{
        chat::{ChatServer, ServerFolder},
        themes::chrome::Workspaces,
    };

    #[test]
    fn a_floating_navigations_ground_is_what_fills_it() {
        let rail = iced::Color::from_rgb(0.1, 0.1, 0.1);
        let sidebar = iced::Background::Color(iced::Color::from_rgb(0.2, 0.2, 0.2));
        let clear = iced::Background::Color(iced::Color::TRANSPARENT);
        assert_eq!(navigation_ground(true, rail, true, sidebar), rail.into());
        // Without the rail: the sidebar's paint, clear under its glass.
        assert_eq!(navigation_ground(false, rail, false, sidebar), sidebar);
        assert_eq!(navigation_ground(false, rail, true, sidebar), clear);
    }

    fn server(id: &str, folder: Option<(&str, &str)>) -> ChatServer {
        ChatServer {
            id: id.into(),
            name: id.into(),
            folder: folder.map(|(id, name)| ServerFolder {
                id: id.into(),
                name: Some(name.into()),
                color: None,
            }),
            ..ChatServer::default()
        }
    }

    #[test]
    fn folder_workspaces_choose_the_open_server_and_keep_top_level_order() {
        let servers = [
            std::sync::Arc::new(server("a", Some(("folder", "Folder")))),
            std::sync::Arc::new(server("b", Some(("folder", "Folder")))),
            std::sync::Arc::new(server("c", None)),
        ];
        assert_eq!(
            topbar_server_workspaces(&servers, Some("b"), Workspaces::Folders),
            [("b".into(), true), ("c".into(), false)]
        );
        assert_eq!(
            topbar_server_workspaces(&servers, Some("b"), Workspaces::Servers),
            [("a".into(), false), ("b".into(), true), ("c".into(), false)]
        );
    }
}
