//! A message's picture shown large over the window: the core's full picture
//! once it comes (its preview until then, at the size it opened at, so the
//! full one only sharpens it), fitted beside the bars, its name and place
//! among the message's pictures above, Zoom In, Save and Close, round
//! buttons either side and the arrow keys stepping through the message's
//! pictures, and a note while the full one loads or why it can't. A click
//! on the picture zooms it in about that point and another fits it back
//! (`media_zoom`). A right click offers what the message's menu does for
//! it. Escape, Close or a click outside closes it. An avatar or a server's
//! icon opens here too, at 512 px, let go of as it closes.
//!
//! Saving a file, from here, a file's card or a menu, asks where with the
//! system's dialog, suggesting only the file's own name.

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use iced::{
    Alignment, Color, Element, Length, Padding, Size, Task,
    widget::{Space, button, container, row, text},
};
use yapfast_core::{
    application::{Action, AppState},
    chat::{self, Attachment, Picture},
    i18n::tr,
    links,
};

use crate::{
    app::{App, Message},
    ctx::{Ctx, Cx, Focus, Request},
    media::{Fit, Shot},
    media_zoom::{self, PictureZoom},
    menus::{Menu, MenuAct, MenuRow},
    pictures::Icon,
    style::rounded,
    viewer::{GROUND, Viewer},
    widgets::RightPress,
};

/// Room kept beside and above and below a picture, with the bars.
const SIDES: f32 = 160.0;
const ENDS: f32 = 128.0;
/// The round buttons that step through pictures, and their gap from the
/// window's edge.
const STEP: f32 = 48.0;
const STEP_GAP: f32 = 20.0;
/// A step button's ground, and under the pointer.
const STEP_GROUND: Color = Color::from_rgba(1.0, 1.0, 1.0, 0x1a as f32 / 255.0);
const STEP_LIT: Color = Color::from_rgba(1.0, 1.0, 1.0, 0x33 as f32 / 255.0);
/// The note's ink, on its pill.
const NOTE_INK: Color = Color::from_rgba(1.0, 1.0, 1.0, 0xd9 as f32 / 255.0);

#[derive(Clone, Debug)]
pub enum Event {
    /// A message's picture clicked: the message's item, the attachment.
    Open(String, usize),
    OpenAvatar(String, String),
    AvatarWaited(Instant),
    Close,
    Step(isize),
    /// Zoom In or Out, by the bar's button or a click on the picture, or
    /// a drag or the wheel moving it while zoomed.
    Zoom(media_zoom::Picture, media_zoom::Room),
    /// The zoom that began then has finished moving.
    ZoomSettled(Instant),
    /// Save a message's attachment, or copy its picture.
    Save(String, usize),
    Copy(String, usize),
    /// A right click on a message's picture or video, in the timeline or
    /// here: its menu at the pointer.
    Menu(String, usize, bool),
    /// Where Save's dialog said to put the attachment.
    Saved(String, usize, Option<std::path::PathBuf>),
    /// A message's GIF's star: adds it to the favourite GIFs or takes it
    /// out.
    FavoriteGif(String, usize),
    /// The pointer came onto a GIF's star: the favourites are asked for,
    /// if they haven't come.
    WantFavorites,
}

/// What the window keeps of the viewer: the size it opened at, for its
/// message's item and attachment, which the full picture coming keeps.
#[derive(Default)]
pub struct Viewed {
    pub size: Option<(String, usize, Size)>,
    zoom: PictureZoom,
    avatar: Option<Avatar>,
}

struct Avatar {
    title: String,
    preview: String,
    url: String,
    opened: Instant,
    waited: bool,
}

fn avatar_url(url: &str) -> String {
    let Some((base, size)) = url.rsplit_once("?size=") else {
        return url.to_owned();
    };
    if size.parse::<u32>().is_err() || !(base.contains("/avatars/") || base.contains("/icons/")) {
        return url.to_owned();
    }
    let suffix = format!("?size={}", chat::VIEW_AVATAR_SIDE);
    let large = format!("{base}{suffix}");
    let image = chat::moving_banner(&large).unwrap_or(large);
    format!("{image}{}", chat::VIEW_AVATAR)
}

impl Viewed {
    pub fn is_open(&self, state: &AppState) -> bool {
        self.avatar.is_some() || state.viewer.is_some()
    }

    /// Whether the picture shown is zoomed in.
    #[cfg(test)]
    pub fn zoomed(&self) -> bool {
        self.zoom.zoomed()
    }

    pub fn avatar_urls(&self) -> impl Iterator<Item = &str> {
        self.avatar
            .iter()
            .flat_map(|avatar| [avatar.url.as_str(), avatar.preview.as_str()])
    }

    fn close_avatar(&mut self, cx: &mut Cx<'_>) {
        if let Some(avatar) = self.avatar.take()
            && avatar.url.ends_with(chat::VIEW_AVATAR)
        {
            cx.dispatch(Action::ReleaseAvatarPicture(avatar.url));
        }
    }

    /// What's done in the viewer; Save and a picture's menu are the
    /// root's (`App::image_event`).
    pub fn update(&mut self, event: Event, cx: &mut Cx<'_>) -> Task<Message> {
        match event {
            Event::Open(item, index) => {
                self.close_avatar(cx);
                self.zoom = PictureZoom::default();
                cx.dispatch(Action::ViewImage { item, index });
                return iced::widget::operation::focus(crate::app::NOBODY);
            }
            Event::OpenAvatar(title, preview) => {
                self.close_avatar(cx);
                if cx.state().viewer.is_some() {
                    cx.dispatch(Action::CloseImage);
                }
                self.zoom = PictureZoom::default();
                let url = avatar_url(&preview);
                let opened = Instant::now();
                let waited = cx.state().preview;
                cx.dispatch(Action::LoadPicturesFirst(vec![url.clone()]));
                self.avatar = Some(Avatar {
                    title,
                    preview,
                    url,
                    opened,
                    waited,
                });
                let focus = iced::widget::operation::focus(crate::app::NOBODY);
                if waited {
                    return focus;
                }
                return Task::batch([
                    focus,
                    crate::after(
                        Duration::from_secs(12),
                        Message::Image(Event::AvatarWaited(opened)),
                    ),
                ]);
            }
            Event::AvatarWaited(opened) => {
                if let Some(avatar) = self
                    .avatar
                    .as_mut()
                    .filter(|avatar| avatar.opened == opened)
                {
                    avatar.waited = true;
                }
            }
            Event::Close => {
                if self.avatar.is_some() {
                    self.close_avatar(cx);
                } else {
                    cx.dispatch(Action::CloseImage);
                }
                self.size = None;
                self.zoom = PictureZoom::default();
                cx.request(Request::Focus(Focus::Default));
            }
            Event::Step(step) => {
                if self.avatar.is_some() {
                    return Task::none();
                }
                let before = cx.state().viewer.as_ref().map(|viewer| viewer.index);
                cx.dispatch(Action::StepImage(step));
                if before != cx.state().viewer.as_ref().map(|viewer| viewer.index) {
                    self.zoom = PictureZoom::default();
                }
            }
            Event::Zoom(change, room) => {
                self.zoom.apply(change, room, !cx.layout.reduced_motion());
            }
            Event::ZoomSettled(start) => self.zoom.settle(start),
            Event::Saved(item, index, path) => {
                if let Some(path) = path {
                    cx.dispatch(Action::SaveAttachment { item, index, path });
                } else {
                    tracing::warn!(item = %item, index, "attachment save dialog returned no path (cancelled or dialog backend error)");
                }
            }
            Event::Copy(item, index) => cx.dispatch(Action::CopyAttachment { item, index }),
            Event::FavoriteGif(item, index) => {
                cx.dispatch(Action::FavoriteMessageGif { item, index });
            }
            Event::WantFavorites => cx.dispatch(Action::LoadFavoriteGifs),
            Event::Save(..) | Event::Menu(..) => {}
        }
        Task::none()
    }

    /// Keeps the size the viewer opened at, once its picture is known, so
    /// the full picture coming doesn't move it. A viewer whose message the
    /// core let go of (a busy channel lets the oldest go) closes, its full
    /// picture with it, and gives the keys back.
    pub fn sync(&mut self, cx: &mut Cx<'_>) -> Task<Message> {
        let state = cx.state();
        let Some(viewer) = state.viewer.as_ref() else {
            self.size = None;
            if self.avatar.is_none() {
                self.zoom = PictureZoom::default();
            }
            return Task::none();
        };
        if !state
            .message(&viewer.item)
            .is_some_and(|message| viewer.showing(message))
        {
            cx.dispatch(Action::CloseImage);
            self.size = None;
            self.zoom = PictureZoom::default();
            cx.request(Request::Focus(Focus::Default));
            return Task::none();
        }
        if self
            .size
            .as_ref()
            .is_some_and(|(item, index, _)| *item == viewer.item && *index == viewer.index)
        {
            return Task::none();
        }
        self.size = None;
        let Some(attachment) = state
            .message(&viewer.item)
            .and_then(|message| message.attachments.get(viewer.index))
        else {
            return Task::none();
        };
        let full = match viewer.pictures.get(&viewer.index) {
            Some(Some(Ok(picture))) => Some((picture.width, picture.height)),
            _ => None,
        };
        if full.is_none() && attachment.dimensions.is_none() && attachment.preview.is_none() {
            return Task::none();
        }
        self.size = Some((
            viewer.item.clone(),
            viewer.index,
            natural_size(full, attachment),
        ));
        Task::none()
    }

    /// The viewer's keys: Escape closes it, the arrows step.
    pub fn key(
        &mut self,
        named: Option<iced::keyboard::key::Named>,
        cx: &mut Cx<'_>,
    ) -> Task<Message> {
        use iced::keyboard::key::Named;
        match named {
            Some(Named::Escape) => self.update(Event::Close, cx),
            Some(Named::ArrowLeft) => self.update(Event::Step(-1), cx),
            Some(Named::ArrowRight) => self.update(Event::Step(1), cx),
            _ => Task::none(),
        }
    }
}

/// Asks where to save a message's attachment, suggesting its own name.
pub fn save(item: String, index: usize, state: &AppState) -> Task<Message> {
    if state.preview {
        return Task::none();
    }
    let name = state
        .message(&item)
        .and_then(|message| message.attachments.get(index))
        .map(|attachment| suggested_name(&attachment.name))
        .unwrap_or_else(|| "attachment".into());
    Task::perform(
        async move {
            rfd::AsyncFileDialog::new()
                .set_title(tr("Save attachment"))
                .set_file_name(name)
                .save_file()
                .await
                .map(|file| file.path().to_owned())
        },
        move |path| Message::Image(Event::Saved(item.clone(), index, path)),
    )
}

/// The picture being viewed, over everything.
pub fn view<'a>(viewed: &'a Viewed, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    View {
        s: &viewed.size,
        zoom: viewed.zoom,
        cx,
    }
    .view(viewed.avatar.as_ref())
}

/// The size kept and what the viewer reads, as its parts draw them.
#[derive(Clone, Copy)]
struct View<'a> {
    s: &'a Option<(String, usize, Size)>,
    zoom: PictureZoom,
    cx: Ctx<'a>,
}

impl<'a> View<'a> {
    /// The picture being viewed, over everything.
    fn view(self, avatar: Option<&Avatar>) -> Option<Element<'a, Message>> {
        let state = self.cx.state;
        if let Some(avatar) = avatar {
            let full = state.pictures.get(&avatar.url);
            let picture = full.or_else(|| state.pictures.get(&avatar.preview));
            let natural = if avatar.url.ends_with(chat::VIEW_AVATAR) {
                Size::new(chat::VIEW_AVATAR_SIDE as f32, chat::VIEW_AVATAR_SIDE as f32)
            } else {
                picture.map_or(Size::new(128.0, 128.0), |picture| {
                    Size::new(picture.width as f32, picture.height as f32)
                })
            };
            let (picture_view, size, room) =
                self.picture(picture, natural, crate::layout::AnimationKind::Other);
            let note = match (picture.is_some(), full.is_some(), avatar.waited) {
                (false, _, true) => "Avatar unavailable",
                (_, false, false) => "Loading avatar...",
                _ => "",
            };
            let viewer = self.viewer(
                self.cx
                    .private_shape(crate::privacy::Detail::Avatars, picture_view, 0.0),
                size,
                room,
                if self.cx.privacy.covers(crate::privacy::Detail::DisplayNames) {
                    String::new()
                } else {
                    avatar.title.clone()
                },
                vec![],
            );
            return Some(self.finish(viewer, note));
        }
        let viewer = state.viewer.as_ref()?;
        let message = state.message(&viewer.item)?;
        let attachment = message.attachments.get(viewer.index)?;
        let loaded = viewer.pictures.get(&viewer.index);
        let full = match loaded {
            Some(Some(Ok(picture))) => Some(picture),
            _ => None,
        };
        let note = match loaded {
            Some(Some(Err(error))) => *error,
            Some(None) => tr("Loading the full image..."),
            _ => "",
        };
        let natural = self
            .s
            .as_ref()
            .filter(|(item, index, _)| *item == viewer.item && *index == viewer.index)
            .map(|(_, _, size)| *size)
            .unwrap_or_else(|| {
                natural_size(full.map(|full| (full.width, full.height)), attachment)
            });
        let shown = full.or(attachment.preview.as_ref());
        let kind = if attachment.placement == chat::Placement::Sticker {
            crate::layout::AnimationKind::Sticker
        } else {
            crate::layout::AnimationKind::Gif
        };
        let (picture, viewport, room) = self.picture(shown, natural, kind);
        let (item, index) = (viewer.item.clone(), viewer.index);
        let picture = RightPress::new(picture, move |_| {
            Message::Image(Event::Menu(item.clone(), index, false))
        });
        let images: Vec<usize> = message
            .attachments
            .iter()
            .enumerate()
            .filter(|(_, attachment)| attachment.image)
            .map(|(index, _)| index)
            .collect();
        let place = images.iter().position(|index| *index == viewer.index);
        let mut buttons = Vec::new();
        if !state.preview {
            buttons.push(
                self.cx
                    .look
                    .face_button(
                        self.cx.look.glyph(Icon::Download, 20, Color::WHITE),
                        32.0,
                        tr("Save"),
                        Message::Image(Event::Save(viewer.item.clone(), viewer.index)),
                    )
                    .below()
                    .into(),
            );
        }
        let mut shown = self.viewer(
            self.cx
                .private_shape(crate::privacy::Detail::Messages, picture, 0.0),
            viewport,
            room,
            if self.cx.privacy.covers(crate::privacy::Detail::Messages) {
                String::new()
            } else {
                attachment.name.clone()
            },
            buttons,
        );
        if images.len() > 1
            && let Some(place) = place
        {
            shown = shown
                .subtitle(format!("{} / {}", place + 1, images.len()))
                .over(self.step_buttons());
        }
        Some(self.finish(shown, note))
    }

    /// The picture fitted in the room, in the box its zoom shows it in,
    /// and that box and room.
    fn picture(
        self,
        shown: Option<&'a Arc<Picture>>,
        natural: Size,
        kind: crate::layout::AnimationKind,
    ) -> (Element<'a, Message>, Size, media_zoom::Room) {
        let room = Size::new(
            (self.cx.look.window.width - SIDES).max(1.0),
            (self.cx.look.window.height - ENDS).max(1.0),
        );
        let scale = 1f32
            .min(room.width / natural.width.max(1.0))
            .min(room.height / natural.height.max(1.0));
        let fitted = Size::new(
            (natural.width * scale).round().max(1.0),
            (natural.height * scale).round().max(1.0),
        );
        let room = media_zoom::Room { fitted, room };
        let viewport = self.zoom.viewport(room);
        let shot = Shot::new(shown, fitted)
            .animation_kind(kind)
            .fit(Fit::Contain)
            .bare();
        // Fitted, a copy at its size; zoomed, the core's pixels, which
        // the zoom scales as it draws.
        let picture = if self.zoom.active() {
            self.cx.shot_centered(shot, viewport)
        } else {
            self.cx.shot(shot)
        };
        let picture = self.zoom.view(
            picture,
            room,
            |change, room| Message::Image(Event::Zoom(change, room)),
            |start| Message::Image(Event::ZoomSettled(start)),
        );
        (picture, viewport, room)
    }

    fn viewer(
        self,
        picture: Element<'a, Message>,
        size: Size,
        room: media_zoom::Room,
        title: String,
        mut buttons: Vec<Element<'a, Message>>,
    ) -> Viewer<'a, Message> {
        // Discord's one toggle, first in the bar.
        let (icon, label) = if self.zoom.zoomed() {
            (Icon::ZoomOut, "Zoom Out")
        } else {
            (Icon::ZoomIn, "Zoom In")
        };
        buttons.insert(
            0,
            self.cx
                .look
                .face_button(
                    self.cx.look.glyph(icon, 20, Color::WHITE),
                    32.0,
                    label,
                    Message::Image(Event::Zoom(media_zoom::Picture::Toggle, room)),
                )
                .below()
                .into(),
        );
        buttons.push(
            self.cx
                .look
                .face_button(
                    self.cx.look.glyph(Icon::X, 20, Color::WHITE),
                    32.0,
                    tr("Close"),
                    Message::Image(Event::Close),
                )
                .below()
                .into(),
        );
        let scrim = self.cx.look.theme.token_colour("scrim", GROUND);
        Viewer::new(scrim, picture, size, Message::Image(Event::Close)).title(title, buttons)
    }

    fn finish(self, mut shown: Viewer<'a, Message>, note: &'a str) -> Element<'a, Message> {
        if !note.is_empty() {
            shown = shown.over(
                container(
                    container(text(note).size(13).color(NOTE_INK))
                        .padding([0, 12])
                        .height(32)
                        .align_y(Alignment::Center)
                        .style(|_| rounded(crate::style::SMOKE, 6)),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(Padding::ZERO.bottom(20))
                .align_x(Alignment::Center)
                .align_y(Alignment::End),
            );
        }
        let shown = shown.view(self.cx.look);
        crate::theme_art::surface(
            shown,
            self.cx,
            yapfast_core::themes::package::art::ArtSurface::Lightbox,
        )
    }

    /// The round buttons either side that step to the previous and next
    /// picture.
    fn step_buttons(self) -> Element<'a, Message> {
        let step = |icon: Icon, by: isize| {
            button(self.cx.look.glyph(icon, 28, Color::WHITE).boxed(STEP))
                .padding(0)
                .width(STEP)
                .height(STEP)
                .on_press(Message::Image(Event::Step(by)))
                .style(crate::controls::lit_style(
                    Some(STEP_GROUND),
                    STEP_LIT,
                    STEP / 2.0,
                ))
        };
        container(
            row![
                step(Icon::ChevronLeft, -1),
                Space::new().width(Length::Fill),
                step(Icon::ChevronRight, 1)
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([0.0, STEP_GAP])
        .align_y(Alignment::Center)
        .into()
    }
}

/// A message's menu for one of its pictures or videos, at the pointer:
/// in the timeline, its rows and then these; in the viewer or a video
/// full screen, these.
pub(crate) fn media_menu(app: &mut App, item: String, index: usize, video: bool) -> Task<Message> {
    let at = app.pressed.get();
    let preview = app.client.state().preview;
    let link = app
        .client
        .state()
        .message(&item)
        .and_then(|message| message.attachments.get(index))
        .and_then(|attachment| attachment.url.clone())
        .unwrap_or_default();
    #[cfg_attr(
        not(feature = "plugins"),
        allow(unused_mut, reason = "a build without the plugin system adds no row")
    )]
    let mut rows = media_rows(index, video, preview, !link.is_empty());
    // What plugins add to a picture's or a sticker's menu: a picture is named
    // as its attachment (`<message>:<index>`), a sticker by its id.
    #[cfg(feature = "plugins")]
    {
        // The picture as `<message>:<index>`, the message by the id every
        // surface names it with (`d:<id>`), not an own message's row nonce.
        let attachment = app.client.state().message(&item).and_then(|message| {
            Some((
                message.item.clone(),
                message.attachments.get(index)?.clone(),
            ))
        });
        if let Some((message, attachment)) = attachment {
            let sticker = (attachment.placement == yapfast_core::chat::Placement::Sticker)
                .then(|| {
                    attachment.url.as_deref().and_then(|url| {
                        yapfast_plugin_api::event::StickerView::id_of(url).map(str::to_owned)
                    })
                })
                .flatten();
            let added = match sticker {
                Some(id) => crate::plugins_ui::rows_here(
                    app,
                    yapfast_core::plugins::ui::Target::Sticker,
                    &id,
                ),
                None if !video => crate::plugins_ui::rows_here(
                    app,
                    yapfast_core::plugins::ui::Target::Image,
                    &format!("{message}:{index}"),
                ),
                None => Vec::new(),
            };
            rows.extend(added);
        }
    }
    if app.client.state().viewer.is_some() || app.playback.clip_full {
        if rows.is_empty() {
            return Task::none();
        }
        app.win.menu = Some(Menu {
            item: Some(item),
            ..Menu::new(at, rows)
        });
        return iced::widget::operation::focus(crate::app::NOBODY);
    }
    // In the timeline, or the thread beside, the message's own rows
    // come first.
    let Some(row) = crate::timeline::row_of(app, &item) else {
        return Task::none();
    };
    let task = crate::menus::open_menu(app, row, at);
    // A message with no rows of its own still offers the picture's.
    if app.win.menu.is_none() && !rows.is_empty() {
        app.win.menu = Some(Menu {
            item: Some(item),
            ..Menu::new(at, rows)
        });
        return iced::widget::operation::focus(crate::app::NOBODY);
    }
    if let Some(menu) = &mut app.win.menu {
        // A plugin's rows about the picture sit with the picture's own rows
        // (Save, Copy, Open), not at the menu's end with the message's
        // plugins' rows after Copy Message ID: they are about the picture.
        let mut extra = rows.into_iter();
        if let Some(first) = extra.next() {
            // Before Delete and Copy Message ID.
            let at = menu
                .rows
                .iter()
                .position(|row| row.separated)
                .unwrap_or(menu.rows.len());
            let mut inserted = vec![MenuRow {
                separated: true,
                ..first
            }];
            inserted.extend(extra);
            menu.rows.splice(at..at, inserted);
        }
        #[cfg(feature = "plugins")]
        {
            menu.rows = crate::menus::plugin_rows_tidied(std::mem::take(&mut menu.rows));
        }
    }
    task
}

/// What a media row of a menu does to the message `item`'s attachment
/// `index`.
pub fn media_act(app: &mut App, act: MenuAct, item: String, index: usize) -> Task<Message> {
    let link = app
        .client
        .state()
        .message(&item)
        .and_then(|message| message.attachments.get(index))
        .and_then(|attachment| attachment.url.clone())
        .unwrap_or_default();
    let focus = crate::composer::refocus(app);
    match act {
        MenuAct::CopyImage => Task::batch([focus, app.image_event(Event::Copy(item, index))]),
        MenuAct::SaveMedia => Task::batch([focus, save(item, index, app.client.state())]),
        MenuAct::CopyMediaLink => Task::batch([focus, iced::clipboard::write(link.to_string())]),
        MenuAct::OpenMediaLink => {
            crate::browser::open(&link);
            focus
        }
        _ => focus,
    }
}

/// The rows a picture's or video's menu adds: Copy Image (a picture with an
/// address), Save, Copy Link and Open Link (with one), each carrying the
/// attachment's place.
pub fn media_rows(index: usize, video: bool, preview: bool, link: bool) -> Vec<MenuRow> {
    let key = index.to_string();
    let mut rows = Vec::new();
    let row = |act, label, icon| MenuRow::new(act, label, icon).key(key.clone());
    if link && !video && !preview {
        rows.push(row(MenuAct::CopyImage, tr("Copy Image"), Icon::Image));
    }
    if !preview {
        rows.push(row(
            MenuAct::SaveMedia,
            if video {
                tr("Save Video")
            } else {
                tr("Save Image")
            },
            Icon::Download,
        ));
    }
    if link {
        rows.push(row(MenuAct::CopyMediaLink, tr("Copy Link"), Icon::Chain));
        rows.push(row(MenuAct::OpenMediaLink, tr("Open Link"), Icon::Link));
    }
    rows
}

/// A picture's full size where it's known, else the size its full picture
/// is fetched at, else its preview's.
fn natural_size(full: Option<(u32, u32)>, attachment: &Attachment) -> Size {
    let (width, height) = full
        .or_else(|| {
            attachment
                .dimensions
                .map(|(width, height)| fit(width, height))
        })
        .or_else(|| {
            attachment
                .preview
                .as_ref()
                .map(|preview| (preview.width, preview.height))
        })
        .unwrap_or((1, 1));
    Size::new(width.max(1) as f32, height.max(1) as f32)
}

/// The size the core fetches a picture at for viewing: shrunk to fit the
/// core's viewing size.
fn fit(width: u32, height: u32) -> (u32, u32) {
    use yapfast_core::chat::{VIEW_HEIGHT, VIEW_WIDTH};
    let scale = f64::min(
        1.0,
        f64::min(
            f64::from(VIEW_WIDTH) / f64::from(width.max(1)),
            f64::from(VIEW_HEIGHT) / f64::from(height.max(1)),
        ),
    );
    let side = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    (side(width), side(height))
}

/// The name a saved file is offered under: the file's own name, without a
/// folder, control or hidden characters, or a leading dot, so a sender
/// can't choose the folder, hide the file or reverse how its extension
/// reads.
pub fn suggested_name(name: &str) -> String {
    let name = Path::new(name)
        .file_name()
        .map(|name| {
            name.to_string_lossy()
                .chars()
                .filter(|&c| !c.is_control() && !links::hidden(c))
                .collect::<String>()
                .trim_start_matches(['.', ' '])
                .to_owned()
        })
        .unwrap_or_default();
    if name.is_empty() {
        "attachment".into()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_files_name_keeps_only_its_own_safe_name() {
        assert_eq!(suggested_name("../../etc/passwd"), "passwd");
        assert_eq!(suggested_name(".hidden"), "hidden");
        assert_eq!(suggested_name("cat\u{202e}gnp.exe"), "catgnp.exe");
        assert_eq!(suggested_name(""), "attachment");
    }

    #[test]
    fn a_picture_menu_offers_what_its_address_allows() {
        let labels = |rows: Vec<MenuRow>| -> Vec<String> {
            rows.into_iter().map(|row| row.label.into_owned()).collect()
        };
        assert_eq!(
            labels(media_rows(0, false, false, true)),
            ["Copy Image", "Save Image", "Copy Link", "Open Link"]
        );
        assert_eq!(
            labels(media_rows(0, true, false, true)),
            ["Save Video", "Copy Link", "Open Link"]
        );
        assert_eq!(labels(media_rows(0, false, false, false)), ["Save Image"]);
        assert_eq!(
            labels(media_rows(0, false, true, true)),
            ["Copy Link", "Open Link"]
        );
    }
}
