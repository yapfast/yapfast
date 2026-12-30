//! The profile editor: this account's card, each part of it edited in place
//! as Discord's editors allow (the core's `ProfileEditor` says which), and
//! Discord's bar asking to save once something changed. The main profile
//! has what it wears down its left and its tabs on the right where there's
//! room; a server's profile is the card alone, with Nitro's offer over what
//! takes it.
//!
//! What the card shows is a profile view made of what's written, drawn
//! with the profile card's own parts; it's made again only when the editor
//! changes.

use std::{collections::HashSet, path::PathBuf, sync::Arc, time::Instant};

use iced::{
    Alignment, Color, Element, Length, Padding, Task,
    widget::{Id, Space, button, column, container, opaque, operation, row, stack, text},
};
use yapfast_core::{
    application::{Action, AppState, ProfileEditor, ProfileText, ProfileView},
    chat::{self, ProfilePicture},
    i18n::tr,
};

use crate::profile::{Event as ProfileEvent, Mode, Shown, look::Tab};
use crate::{
    app::Message,
    controls::{lights, placed},
    ctx::{Cx, Focus, Request},
    field::{self, Draft},
    fonts::{BOLD, MEDIUM, SEMIBOLD},
    pictures::Icon,
    slot::{Closes, Slot, Why},
    style::{faded, rounded},
    theme::rgb,
    widgets::{Hsv, hsv_rgb, rgb_hsv},
};

mod card;
mod colour;
mod menus;
mod page;
mod styles;

pub(crate) use page::{preview_card, profiles_form};

use colour::parse_colour;
use menus::item;

/// The text fields' ids.
const NAME: &str = "profile-edit-name";
const PRONOUNS: &str = "profile-edit-pronouns";
const BIO: &str = "profile-edit-bio";
const COLOUR: &str = "profile-edit-colour";
const THEME_COLOUR: &str = "profile-edit-theme";
const TAG_SEARCH: &str = "profile-edit-tag";
/// The styles column beside the main profile, and the avatar's size.
const SIDE: f32 = 241.0;
/// A tile's width, two to a row of the styles column.
const TILE: f32 = (SIDE - 32.0 - 8.0) / 2.0;
const AVATAR: f32 = 120.0;
const FRAME_RADIUS: f32 = 16.0;
const PREVIEW_INSET: f32 = 24.0;
const SHOW_STYLES_WIDTH: f32 = 30.0;
/// Where Discord's client sends someone for what only its shop sets.
const SHOP: &str = "https://discord.com/shop";
const CONNECTIONS: &str = "https://discord.com/settings/connections";
/// The banner colours offered without typing.
const SWATCHES: [u32; 9] = [
    0x5865f2, 0x3ba55d, 0xfaa61a, 0xed4245, 0xeb459e, 0x1abc9c, 0x9b59b6, 0x607d8b, 0x2c2f33,
];

/// A text being edited in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Text {
    Name,
    Pronouns,
    Bio,
}

/// What opens over the editor: a picture's menu, the server tags, the
/// card's More, a theme colour's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pop {
    Avatar,
    Banner,
    Tag,
    More,
    Top,
    Bottom,
    Profile,
}

/// What's done in the editor.
#[derive(Clone, Debug)]
pub enum Event {
    Edit(Option<Text>),
    /// A press on About Me's box below its text, which the field doesn't
    /// take: the keys go to it, as they would on its text.
    FocusBio,
    Write(ProfileText, String),
    Bio(field::Event),
    /// The avatar or banner clicked: its menu, the file dialog, or the
    /// banner colour's box.
    Picture(ProfilePicture),
    Pick(ProfilePicture),
    Picked(ProfilePicture, PathBuf, Option<String>),
    SwitchProfile(Option<String>),
    /// The bar's shake steps, after a switch refused for unsaved changes.
    Shake(crate::form::ShakeStep),
    Reset(ProfilePicture),
    Pop(Option<Pop>),
    /// A theme colour chosen on its pad.
    Hsv(Hsv),
    Tag(String),
    TagQuery(String),
    Tab(Tab),
    ToggleBoardWidget(usize),
    Side(bool),
    StylesFrame(Instant),
    Undo,
    Save,
    Nitro,
    CopyId,
    Status,
    Note,
    Close,
    /// In the Display Name Style window.
    Style(crate::profile::name_style::Event),
}

fn message(event: Event) -> Message {
    Message::Profile(ProfileEvent::Editor(event))
}

/// What the bar's Reset and Save Changes send, on Settings' page.
pub(crate) fn message_undo() -> Message {
    message(Event::Undo)
}

pub(crate) fn message_save() -> Message {
    message(Event::Save)
}

/// The editor on screen: its card, and what's open in it.
pub struct Editor {
    pub(super) shown: Shown,
    /// It shows in Settings' Profiles, not over the window.
    pub(crate) page: bool,
    server: Option<String>,
    editing: Option<Text>,
    colour_open: bool,
    pop: Option<Pop>,
    /// The open theme colour's, as its pad shows it.
    hsv: Hsv,
    tab: Option<Tab>,
    expanded_widgets: HashSet<usize>,
    side: bool,
    side_reveal: f32,
    side_slide: Option<(f32, Instant)>,
    tag_query: String,
    bio: Draft,
    /// The Display Name Style window, while it's open.
    pub(crate) style: Option<crate::profile::name_style::Window>,
    /// The core's editor and lists changes its card was made at.
    made: (u64, u64),
    /// Switches refused for unsaved changes, and the bar's shake.
    nudge: u32,
    pub(crate) shake: crate::form::Shake,
}

impl Editor {
    fn side_target(&self) -> f32 {
        if self.side { 1.0 } else { 0.0 }
    }

    fn styles_reveal(&self, reduced_motion: bool) -> f32 {
        if reduced_motion {
            self.side_target()
        } else {
            self.side_reveal
        }
    }

    fn slide_styles(&mut self, now: Instant, reduced_motion: bool) {
        let Some((from, started)) = self.side_slide else {
            return;
        };
        let duration = crate::widgets::motion::FADE;
        let elapsed = now.saturating_duration_since(started);
        let target = self.side_target();
        if reduced_motion || elapsed >= duration {
            self.side_reveal = target;
            self.side_slide = None;
        } else {
            let t = elapsed.as_secs_f32() / duration.as_secs_f32();
            let progress = yapfast_iced_kit::theme::Motion::default().ease(t);
            self.side_reveal = from + (target - from) * progress;
        }
    }
    fn current_tab(&self) -> Tab {
        let tabs = &self.shown.look.tabs;
        self.tab.filter(|tab| tabs.contains(tab)).unwrap_or(tabs[0])
    }

    fn new(shown: Shown, page: bool, server: Option<String>) -> Self {
        Self {
            shown,
            page,
            server,
            editing: None,
            colour_open: false,
            pop: None,
            hsv: [0.0; 3],
            tab: None,
            expanded_widgets: HashSet::new(),
            side: true,
            side_reveal: 1.0,
            side_slide: None,
            tag_query: String::new(),
            bio: Draft::default(),
            style: None,
            made: (0, 0),
            nudge: 0,
            shake: crate::form::Shake::default(),
        }
    }

    /// Ends what's being edited or open on the card.
    pub(super) fn stop_editing(&mut self) {
        self.editing = None;
        self.colour_open = false;
        self.pop = None;
    }
}

pub(crate) fn styles_subscription(app: &crate::app::App) -> Option<iced::Subscription<Message>> {
    app.profiles.editor.get()?.side_slide?;
    Some(iced::window::frames().map(|now| message(Event::StylesFrame(now))))
}

/// The card as it would show once saved: what's written over what Discord
/// has.
fn preview(state: &AppState, editor: &ProfileEditor) -> ProfileView {
    let fallback = editor.profile.as_ref().map(|profile| &profile.fallback);
    let text = |text: Option<&String>| text.cloned().unwrap_or_default();
    let written = |written: &str, fallback: Option<&String>| {
        let written = written.trim();
        if written.is_empty() {
            text(fallback)
        } else {
            written.to_owned()
        }
    };
    // A picture just chosen goes by a name of its own, which the card's
    // pictures take from the editor (`Shown::picked`).
    let picture = |kind: ProfilePicture, own: Option<&String>| match editor.picture(kind) {
        (_, Some(_)) => Some(picked_url(kind, editor.picture_edits)),
        (Some(kept), None) => Some(kept.to_owned()),
        (None, None) => own.cloned(),
    };
    let kept_accent = editor.profile.as_ref().and_then(|profile| profile.accent);
    let accent = if editor.may_write(ProfileText::Colour) {
        editor.accent().unwrap_or(kept_accent)
    } else {
        kept_accent
    };
    let tag = match &editor.chosen_tag {
        None => fallback.and_then(|own| own.tag.clone()),
        Some(None) => None,
        Some(Some(chosen)) => state
            .servers
            .iter()
            .find(|server| server_id(&server.id) == chosen)
            .and_then(|server| server.tag.clone()),
    };
    let profile = chat::Profile {
        // The account's own while Discord's answer is awaited, so the card
        // keeps its own tabs.
        id: fallback
            .map(|own| own.id.clone())
            .or_else(|| state.discord_user.clone())
            .unwrap_or_default(),
        name: written(&editor.name, fallback.map(|own| &own.name)),
        handle: text(fallback.map(|own| &own.handle)),
        avatar: picture(
            ProfilePicture::Avatar,
            fallback.and_then(|own| own.avatar.as_ref()),
        ),
        banner: picture(
            ProfilePicture::Banner,
            fallback.and_then(|own| own.banner.as_ref()),
        ),
        accent: accent.or_else(|| fallback.and_then(|own| own.accent)),
        pronouns: written(&editor.pronouns, fallback.map(|own| &own.pronouns)),
        // Its times as the profile shows them, as Discord's preview does.
        bio: yapfast_core::clock::render_timestamps(&written(
            &editor.bio,
            fallback.map(|own| &own.bio),
        )),
        created: fallback.and_then(|own| own.created.clone()),
        joined: fallback.and_then(|own| own.joined.clone()),
        server_name: text(fallback.map(|own| &own.server_name)),
        server_icon: fallback.and_then(|own| own.server_icon.clone()),
        theme: editor.theme().ok().flatten(),
        style: editor.name_style().map(Arc::new),
        widgets: fallback.map(|own| own.widgets.clone()).unwrap_or_default(),
        board_asked: fallback.is_some_and(|own| own.board_asked),
        board_named: fallback.is_some_and(|own| own.board_named),
        wishlist_place: fallback.and_then(|own| own.wishlist_place.clone()),
        wishlist: editor.wishlist.clone(),
        tag,
        // What the editor doesn't change comes from the profile it read.
        decoration: fallback.and_then(|own| own.decoration.clone()),
        effect: fallback.and_then(|own| own.effect.clone()),
        badges: fallback.map(|own| own.badges.clone()).unwrap_or_default(),
        connections: fallback
            .map(|own| own.connections.clone())
            .unwrap_or_default(),
        // The account's own, as the card at the window's foot shows it.
        presence: crate::account::account(state)
            .presence
            .filter(|_| editor.main()),
        activity: fallback.and_then(|own| own.activity.clone()),
        activities: fallback
            .map(|own| own.activities.clone())
            .unwrap_or_default(),
        ..Default::default()
    };
    ProfileView {
        profile,
        ..Default::default()
    }
}

/// The look of the card the editor shows of what's written.
fn preview_look(
    state: &AppState,
    view: &Arc<ProfileView>,
    link: u32,
) -> crate::profile::look::Look {
    let mut look = crate::profile::look::Look::new(state, view, None, &[], link);
    look.previewing = true;
    look
}

/// A chosen picture's name on the card, new with each choice.
fn picked_url(kind: ProfilePicture, edits: u32) -> String {
    let kind = match kind {
        ProfilePicture::Avatar => "avatar",
        ProfilePicture::Banner => "banner",
    };
    format!("picked:{kind}:{edits}")
}

/// A server's Discord id, from Yapfast's id for it.
fn server_id(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

impl Editor {
    /// A new editor on the core's, its card made of what's written.
    fn open(state: &AppState, link: u32) -> Self {
        let core = state
            .profile_editor
            .as_ref()
            .expect("the editor opens only while the core's is open");
        let view = Arc::new(preview(state, core));
        Self::new(
            Shown::new(preview_look(state, &view, link)),
            core.page,
            core.server.clone(),
        )
    }

    /// Takes in the core's editor: its card is made again only when what it
    /// would show changed.
    fn sync(&mut self, state: &AppState, core: &ProfileEditor, link: u32) {
        // The preview is made from the editor and the servers' tags alone.
        let made = (state.profile_editor_changes, state.list_changes);
        if self.made == made {
            return;
        }
        let view = Arc::new(preview(state, core));
        if *self.shown.look.view != *view {
            self.shown.look = preview_look(state, &view, link);
        }
        let mut picked = std::collections::HashMap::new();
        for kind in [ProfilePicture::Avatar, ProfilePicture::Banner] {
            if let (_, Some(preview)) = core.picture(kind) {
                picked.insert(picked_url(kind, core.picture_edits), preview.clone());
            }
        }
        *self.shown.picked.borrow_mut() = picked;
        self.made = made;
        // The bio's field follows the core while it isn't being written.
        if self.editing != Some(Text::Bio) && self.bio.text() != core.bio {
            self.bio.reset(&core.bio);
        }
    }

    /// What's done in the editor.
    pub fn update(&mut self, event: Event, cx: &mut Cx<'_>) -> Task<Message> {
        let editor = self;
        match event {
            Event::Style(event) => return crate::profile::name_style::update(editor, event, cx),
            Event::Edit(field) => {
                editor.editing = field;
                editor.colour_open = false;
                editor.pop = None;
                let id = match field {
                    Some(Text::Name) => NAME,
                    Some(Text::Pronouns) => PRONOUNS,
                    Some(Text::Bio) => BIO,
                    None => return operation::focus(crate::app::NOBODY),
                };
                return operation::focus(Id::new(id));
            }
            Event::FocusBio => return operation::focus(Id::new(BIO)),
            Event::Write(field, text) => {
                // A theme colour's code typed moves its pad there.
                if matches!(field, ProfileText::ThemeTop | ProfileText::ThemeBottom)
                    && let Some(rgb) = parse_colour(&text)
                {
                    editor.hsv = rgb_hsv(rgb);
                }
                cx.dispatch(Action::WriteProfile { field, text });
            }
            Event::Hsv(hsv) => {
                let field = match editor.pop {
                    Some(Pop::Top) => ProfileText::ThemeTop,
                    Some(Pop::Bottom) => ProfileText::ThemeBottom,
                    _ => return Task::none(),
                };
                editor.hsv = hsv;
                cx.dispatch(Action::WriteProfile {
                    field,
                    text: format!("#{:06x}", hsv_rgb(hsv)),
                });
            }
            Event::Bio(event) => match event {
                field::Event::Edited(text, _) => {
                    cx.dispatch(Action::WriteProfile {
                        field: ProfileText::Bio,
                        text,
                    });
                }
                // Enter breaks the line; Escape comes as a key, which
                // `editor_escape` takes.
                _ => return Task::none(),
            },
            Event::Picture(kind) => {
                editor.editing = None;
                let state = cx.state();
                let Some(core) = state.profile_editor.as_ref() else {
                    return Task::none();
                };
                if kind == ProfilePicture::Banner && core.may_write(ProfileText::Colour) {
                    editor.colour_open = !editor.colour_open;
                    editor.pop = None;
                    return if editor.colour_open {
                        operation::focus(Id::new(COLOUR))
                    } else {
                        Task::none()
                    };
                }
                if core.resettable(kind) {
                    editor.pop = Some(match kind {
                        ProfilePicture::Avatar => Pop::Avatar,
                        ProfilePicture::Banner => Pop::Banner,
                    });
                    return Task::none();
                }
                return editor.update(Event::Pick(kind), cx);
            }
            Event::Pick(kind) => {
                editor.pop = None;
                let title = match kind {
                    ProfilePicture::Avatar => tr("Change Avatar"),
                    ProfilePicture::Banner => tr("Change Banner"),
                };
                let server = editor.server.clone();
                return Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .set_title(title)
                            .add_filter(tr("Pictures"), &["png", "jpg", "jpeg", "gif", "webp"])
                            .pick_file()
                            .await
                            .map(|file| file.path().to_owned())
                    },
                    move |path| match path {
                        Some(path) => message(Event::Picked(kind, path, server)),
                        None => Message::Nothing,
                    },
                );
            }
            Event::Picked(kind, path, server) => {
                if editor.server == server {
                    cx.dispatch(Action::PickProfilePicture { kind, path });
                }
            }
            Event::SwitchProfile(server) => {
                editor.stop_editing();
                // With unsaved changes the profile isn't left: the bar
                // shakes instead, as Discord's does.
                if cx.state().profile_editor.as_ref().is_some_and(unsaved) {
                    editor.nudge = editor.nudge.wrapping_add(1);
                    return editor
                        .shake
                        .start(editor.nudge, |step| message(Event::Shake(step)));
                }
                cx.dispatch(Action::SwitchProfile(server));
            }
            Event::Shake(step) => {
                return editor.shake.step(step, |step| message(Event::Shake(step)));
            }
            Event::Reset(kind) => {
                editor.pop = None;
                cx.dispatch(Action::ResetProfilePicture(kind));
            }
            Event::Pop(pop) => {
                editor.pop = if editor.pop == pop { None } else { pop };
                editor.editing = None;
                editor.tag_query.clear();
                match editor.pop {
                    Some(Pop::Tag) => return operation::focus(Id::new(TAG_SEARCH)),
                    Some(pop @ (Pop::Top | Pop::Bottom)) => {
                        let core = cx.state().profile_editor.as_ref();
                        let code = core.map_or("", |core| match pop {
                            Pop::Top => core.theme_top.as_str(),
                            _ => core.theme_bottom.as_str(),
                        });
                        editor.hsv = rgb_hsv(parse_colour(code).unwrap_or(0x5865f2));
                        return operation::focus(Id::new(THEME_COLOUR));
                    }
                    _ => return Task::none(),
                }
            }
            Event::Tag(server) => {
                editor.pop = None;
                cx.dispatch(Action::ChooseServerTag(server));
            }
            Event::TagQuery(query) => {
                editor.tag_query = query;
                return Task::none();
            }
            Event::Tab(tab) => {
                editor.tab = Some(tab);
                if tab == Tab::Wishlist {
                    cx.dispatch(Action::OpenWishlist);
                }
            }
            Event::Side(side) => {
                if editor.side != side {
                    editor.side = side;
                    if cx.layout.reduced_motion() {
                        editor.side_reveal = editor.side_target();
                        editor.side_slide = None;
                    } else {
                        editor.side_slide = Some((editor.side_reveal, Instant::now()));
                    }
                }
            }
            Event::StylesFrame(now) => {
                editor.slide_styles(now, cx.layout.reduced_motion());
                return Task::none();
            }
            Event::ToggleBoardWidget(index) => {
                if !editor.expanded_widgets.remove(&index) {
                    editor.expanded_widgets.insert(index);
                }
            }
            Event::Undo => {
                editor.editing = None;
                editor.colour_open = false;
                cx.dispatch(Action::UndoProfileEdits);
            }
            Event::Save => {
                editor.editing = None;
                cx.dispatch(Action::SaveProfile);
            }
            Event::Nitro => cx.dispatch(Action::UnlockNitro),
            Event::CopyId => {
                editor.pop = None;
                let id = editor.shown.look.profile().id.clone();
                return iced::clipboard::write(id);
            }
            Event::Status => cx.dispatch(Action::OpenStatusEditor),
            Event::Note => {
                let Some(user) = cx.state().discord_user.clone() else {
                    return Task::none();
                };
                cx.dispatch(Action::AskPerson {
                    user,
                    ask: yapfast_core::application::PersonAsk::Note,
                    location: "ContextMenu",
                });
            }
            // The slot closes as the core's editor goes.
            Event::Close => cx.dispatch(Action::CloseProfileEditor),
        }
        cx.touch();
        Task::none()
    }

    /// Escape in the editor: what's being edited or open first, then the
    /// editor.
    pub fn escape(&mut self, cx: &mut Cx<'_>) -> Task<Message> {
        if crate::profile::name_style::escape(self) {
            return Task::none();
        }
        if let Some(closed) = self.close_open() {
            return closed;
        }
        self.update(Event::Close, cx)
    }

    /// Closes what's being edited or open in it, a theme colour's pad on
    /// Settings' page among them, if anything is.
    pub(crate) fn close_open(&mut self) -> Option<Task<Message>> {
        if self.editing.is_none() && !self.colour_open && self.pop.is_none() {
            return None;
        }
        self.editing = None;
        self.colour_open = false;
        self.pop = None;
        Some(operation::focus(crate::app::NOBODY))
    }
}

impl Closes for Editor {
    /// The keys go back to where they were, unless the window went.
    fn close(&mut self, cx: &mut Cx<'_>, why: Why) {
        // Settings' page leaves the keys with Settings.
        if why != Why::Window && !self.page {
            cx.request(Request::Focus(Focus::Default));
        }
    }
}

/// The editor follows the core's: made as it opens, closed as it closes,
/// its card made again as what it shows changes. Settings close as it
/// opens, so closing it goes back to the conversation.
pub fn follow(slot: &mut Slot<Editor>, cx: &mut Cx<'_>) {
    let link = rgb(cx.theme.link);
    // The card's editor and Settings' page are two screens: one goes as the
    // other comes.
    let open = cx
        .state()
        .profile_editor
        .as_ref()
        .map(|core| (core.page, core.server.clone()));
    let Some(editor) = slot.follow(
        open,
        cx,
        |editor, (page, server)| editor.page == *page && editor.server == *server,
        |(page, _), cx| {
            if page {
                cx.request(Request::OpenSettings(crate::settings::Section::Profiles));
            } else {
                cx.request(Request::Close(crate::ctx::Screen::Settings));
            }
            Editor::open(cx.state(), link)
        },
    ) else {
        return;
    };
    let state = cx.state();
    if let Some(core) = state.profile_editor.as_ref() {
        editor.sync(state, core, link);
    }
}

/// Whether the card has room for the tabs beside the middle.
fn editor_tabs_shown(card_width: f32, main: bool) -> bool {
    main && card_width >= 880.0
}

/// A section's heading on the card: the main profile's in its card's
/// words, a server's in capitals.
fn heading<'a>(
    main: bool,
    words: &'a str,
    inks: &crate::profile::look::Inks,
) -> Element<'a, Message> {
    if main {
        text(words).size(12).font(MEDIUM).color(inks.ink2).into()
    } else {
        text(words.to_uppercase())
            .size(12)
            .font(BOLD)
            .color(inks.ink3)
            .into()
    }
}

/// Words that do something when clicked.
pub(super) fn link_text<'a>(words: &'a str, ink: Color, pressed: Message) -> Element<'a, Message> {
    button(text(words).size(14).font(MEDIUM).color(ink))
        .padding(0)
        .on_press(pressed)
        .style(|_, _| button::Style::default())
        .into()
}

/// What says a text can be changed: an outline around it while pointed at,
/// as Discord's editor draws it (1 px of 17% white, 7 px round).
fn hover_edit<'a>(
    content: impl Into<Element<'a, Message>>,
    enabled: bool,
    pressed: Message,
) -> Element<'a, Message> {
    let outline = Color {
        a: 0.17,
        ..Color::WHITE
    };
    button(content)
        .padding([4, 7])
        .on_press_maybe(enabled.then_some(pressed))
        .style(move |_, status| button::Style {
            background: None,
            border: crate::style::edge(
                if enabled && lights(status) {
                    outline
                } else {
                    Color::TRANSPARENT
                },
                7.0,
            ),
            ..Default::default()
        })
        .into()
}

/// The pictures the editor's card shows.
pub(super) fn editor_pictures(ctx: crate::ctx::Ctx<'_>) -> Vec<String> {
    let Some(editor) = ctx.profiles.editor.get() else {
        return Vec::new();
    };
    let profile = editor.shown.look.profile();
    let cosmetics = ctx.state.cosmetics;
    let banner = cosmetics.background(profile.banner.as_deref());
    let mut urls: Vec<String> = [
        profile.avatar.clone(),
        banner.map(str::to_owned),
        banner.and_then(chat::moving_banner),
    ]
    .into_iter()
    .flatten()
    .filter(|url| !url.starts_with("picked:"))
    .collect();
    urls.extend(
        cosmetics
            .decoration(profile.decoration.as_deref())
            .map(str::to_owned),
    );
    let badges = cosmetics.badges(&profile.badges).into_iter().flatten();
    urls.extend(badges.map(|badge| badge.icon.clone()));
    urls.extend(profile.server_icon.clone());
    urls.extend(editor.shown.look.thought.emoji.clone());
    urls.extend(
        cosmetics
            .tag(profile.tag.as_ref())
            .and_then(|tag| tag.badge.as_deref())
            .map(str::to_owned),
    );
    // The effect's still, on its tile.
    urls.extend(crate::profile::cosmetic::effect_pictures(
        ctx.state,
        &editor.shown,
        false,
    ));
    if let Some(core) = ctx.state.profile_editor.as_ref()
        && editor_tabs_shown(
            editor_card_width(ctx, editor.side_target(), core.main()),
            core.main(),
        )
        && editor.current_tab() == Tab::Board
    {
        urls.extend(super::full::board_picture_urls(
            &profile.widgets,
            &editor.expanded_widgets,
        ));
    }
    urls
}

/// The editor over the window dimmed by 60%; a click outside the card
/// closes it.
/// The editor's card's width: the main profile's with the styles
/// column or without, a server profile's.
fn editor_card_width(ctx: crate::ctx::Ctx<'_>, reveal: f32, main: bool) -> f32 {
    let width = ctx.look.window.width;
    if main {
        let closed = (width - 96.0).clamp(1.0, 958.0);
        let open = (width - 8.0).clamp(1.0, 1199.0);
        closed + (open - closed) * reveal
    } else {
        (width - 48.0).min(600.0)
    }
}

/// The middle column's width: what the styles column (and its line)
/// leave of the card, halved with the tabs, which fill as it does.
fn editor_middle_width(ctx: crate::ctx::Ctx<'_>, reveal: f32, main: bool) -> f32 {
    let card = editor_card_width(ctx, reveal, main);
    let rest = card - 2.0 - if main { (SIDE + 1.0) * reveal } else { 0.0 };
    let column = if editor_tabs_shown(card, main) {
        rest / 2.0
    } else {
        rest
    };
    (column - if main { 2.0 * PREVIEW_INSET } else { 0.0 }).max(1.0)
}

/// Whether leaving the profile would lose what was written, or what's
/// being saved.
fn unsaved(core: &ProfileEditor) -> bool {
    core.change().is_some() || core.saving
}

/// The profile picker stays available even when the styles panel is hidden.
fn profile_choice<'a>(
    ctx: crate::ctx::Ctx<'a>,
    editor: &Editor,
    core: &ProfileEditor,
) -> Element<'a, Message> {
    let mut names = vec![tr("Main Profile").to_owned()];
    let mut ids = vec![None];
    let mut pictures = vec![None];
    let open = editor.pop == Some(Pop::Profile);
    for server in ctx.state.servers.iter().filter(|server| server.discord) {
        names.push(server.name.clone());
        ids.push(Some(server.id.clone()));
        pictures.push(if open || core.server.as_ref() == Some(&server.id) {
            server
                .icon
                .as_deref()
                .and_then(|url| ctx.picture(url, 20, 20, true))
        } else {
            None
        });
    }
    let chosen = ids.iter().position(|id| *id == core.server);
    crate::form::dropdown(
        names,
        chosen,
        open,
        message(Event::Pop(Some(Pop::Profile))),
        move |index| message(Event::SwitchProfile(ids[index].clone())),
    )
    .width(Length::Fill)
    .height(32.0)
    .enabled(core.can_switch() || unsaved(core))
    .pictures(pictures)
    .view(ctx.look)
}

pub fn profile_editor_view<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let editor = ctx.profiles.editor.get()?;
    let core = ctx
        .state
        .profile_editor
        .as_ref()
        .filter(|core| !core.page)?;
    let theme = ctx.look.theme;
    let main = core.main();
    let height = ctx.look.window.height;
    let inks = crate::profile::inks(ctx, &editor.shown.look, Mode::Side);
    let reveal = editor.styles_reveal(ctx.layout.reduced_motion());
    let card_width = editor_card_width(ctx, reveal, main);
    let card_height = (height - 48.0).min(if main { 798.0 } else { 620.0 });
    let middle = crate::profile::editor::card::editor_middle(ctx, editor, core, &inks);
    let mut parts = row![];
    if main && reveal > 0.0 {
        parts = parts.push(styles::sliding_panel(ctx, editor, core, reveal));
    }
    let middle = container(middle).width(Length::Fill).height(Length::Fill);
    let middle = if main {
        container(middle.style(super::preview_style(inks, theme))).padding(Padding {
            top: 32.0,
            right: PREVIEW_INSET,
            bottom: 16.0,
            left: PREVIEW_INSET,
        })
    } else {
        middle
    };
    parts = parts.push(middle.width(Length::Fill).height(Length::Fill));
    if editor_tabs_shown(card_width, main) {
        parts = parts.push(editor_tabs(ctx, editor, &inks));
    }
    let frame = crate::profile::frame_style(
        if main {
            crate::profile::look::Inks::new(theme, None, inks.ground)
        } else {
            inks
        },
        theme,
        theme.edge,
        FRAME_RADIUS,
        true,
    );
    let edge = theme.edge;
    let mut content = column![];
    if !main || reveal == 0.0 {
        content = content.push(
            container(profile_choice(ctx, editor, core))
                .max_width(234.0)
                .padding([8, 12]),
        );
    }
    let mut card = stack![
        container(content.push(parts.height(Length::Fill)))
            .width(card_width)
            .height(card_height)
            .padding(1)
            .clip(true)
            .style(move |iced| frame(iced).border(crate::style::edge(edge, FRAME_RADIUS)))
    ];
    if main {
        card = card.push(
            container(
                ctx.look
                    .icon_button(Icon::X, tr("Close"), message(Event::Close))
                    .size(36.0, 18)
                    .below(),
            )
            .width(card_width)
            .align_x(Alignment::End)
            .padding(12),
        );
    }
    let card = if main && !editor.side && reveal == 0.0 {
        stack![
            container(opaque(card)).padding([0.0, SHOW_STYLES_WIDTH]),
            placed(crate::profile::editor::styles::show_styles(ctx), 0.0, 60.0),
        ]
        .into()
    } else {
        opaque(card)
    };
    // Over the window dimmed as under a dialog.
    let mut layers = stack![
        crate::controls::dimmed(message(Event::Close), crate::controls::DIM),
        container(crate::widgets::motion::grow(card)).center(Length::Fill)
    ];
    if let Some(window) = &editor.style {
        layers = layers.push(crate::profile::name_style::name_style_view(
            ctx,
            window,
            &editor.shown,
        ));
    }
    Some(opaque(layers))
}

/// The board's note while the profile being edited loads, or after it
/// failed to.
fn board_note(ctx: crate::ctx::Ctx<'_>) -> Option<&'static str> {
    let core = ctx.state.profile_editor.as_ref()?;
    if core.loading() {
        Some(tr("Loading the board..."))
    } else if core.profile.is_none() {
        Some(tr("Couldn't load the board."))
    } else {
        None
    }
}

/// The tabs beside the main profile: its Board, Activity and Wishlist,
/// as the profile will show them, in the editor's words.
fn editor_tabs<'a>(
    ctx: crate::ctx::Ctx<'a>,
    editor: &'a Editor,
    inks: &crate::profile::look::Inks,
) -> Element<'a, Message> {
    let look = &editor.shown.look;
    let tab = editor.current_tab();
    let mut heads = row![].spacing(24);
    for entry in &look.tabs {
        let label = match entry {
            Tab::Board => tr("Board"),
            Tab::Activity => tr("Activity"),
            Tab::Wishlist => tr("Wishlist"),
            Tab::Friends | Tab::Servers => continue,
        };
        heads = heads.push(crate::controls::tab(
            crate::controls::Tab {
                label,
                chosen: *entry == tab,
                ink: inks.ink,
                rest: inks.ink2,
                bar: iced::Color::TRANSPARENT,
                height: 26.0,
                rest_font: SEMIBOLD,
                reduced_motion: ctx.layout.reduced_motion(),
            },
            message(Event::Tab(*entry)),
        ));
    }
    let rule_ink = if inks.themed {
        faded(inks.ink, 0.12)
    } else {
        ctx.look.theme.line
    };
    column![
        crate::widgets::motion::tabs(
            heads,
            look.tabs
                .iter()
                .filter(|t| !matches!(t, Tab::Friends | Tab::Servers))
                .position(|t| *t == tab)
                .unwrap_or_default(),
            inks.ink,
            ctx.layout.reduced_motion()
        ),
        container(Space::new())
            .width(Length::Fill)
            .height(1)
            .style(move |_| rounded(rule_ink, 0)),
        crate::profile::full::editor_tab_page(
            ctx,
            &editor.shown,
            tab,
            inks,
            board_note(ctx),
            &editor.expanded_widgets,
        ),
    ]
    .spacing(16)
    .padding(Padding {
        top: 58.0,
        right: 32.0,
        bottom: 22.0,
        left: 8.0,
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
