//! The places a plugin puts something in the window: a notice and a toast
//! over the conversation, as Yapfast's own notices, a dialog over everything, buttons beside
//! the composer, on a message's hover bar, in the voice panel and in a call,
//! rows in a message's and a person's menu, a section on a person's profile,
//! a tab in the emoji picker, and badges on a person.
//!
//! What is drawn comes from `yapfast_core::plugins::slots` (`AppState::
//! plugin_slots`), and what the person does with it goes back as
//! [`Message::PluginAct`], which keeps what only the window keeps (a draft, a
//! tab) in [`Kept`] and hands the rest to the runtime that owns the plugin.
//!
//! Every surface names the plugin whose drawing it is, and each slot shows so
//! many plugins and so many of their buttons (`Slot::most_plugins`,
//! `Slot::buttons_each`). A window with no plugin pays one `Option` test per
//! surface: `plugin_slots` is `None` until one is enabled.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::{
    Alignment, Element, Length, Padding,
    widget::{column, container, row, scrollable, text, tooltip},
};
use yapfast_core::plugins::slots::{Drawn, Slot, Slots};
use yapfast_core::plugins::ui::{self, Cell, Kind, PluginName, Source, Tree};

use crate::{
    app::{App, Message},
    controls::{self, Kind as ActionKind},
    ctx::Ctx,
    fonts::{BOLD, MEDIUM},
    plugin_tree::{self, Act, Images, Local, Paint},
    style,
    theme::Theme,
};

/// Whose drawing an act was in, and about what: the plugin, its slot and
/// the subject (the message a button is on, the open conversation, the
/// person a profile is).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub plugin: String,
    pub slot: Slot,
    pub subject: String,
}

impl Scope {
    fn key(&self) -> String {
        key(&self.plugin, self.slot)
    }
}

/// What the window keeps of a slot's drawing, by plugin and slot.
fn key(plugin: &str, slot: Slot) -> String {
    format!("{plugin}\u{1f}{}", slot.id())
}

/// What the window keeps of what plugins draw, between their draws: each
/// drawing's [`Local`] and the pictures their image cells show.
#[derive(Debug, Default)]
pub struct Kept {
    locals: BTreeMap<String, Local>,
    /// What a drawing nothing is kept for borrows.
    empty: Local,
    pub images: Images,
    /// The tree each [`Local`] was last made for, to tell a plugin drawing
    /// again from the same drawing.
    seen: BTreeMap<String, Arc<Tree>>,
    /// The slots' counts of changes when they were last looked at.
    stamp: u64,
    /// The folders `YAPFAST_PLUGINS_DIR`'s plugins are read from, by id.
    pub folders: BTreeMap<String, PathBuf>,
    /// Only a plugin section on a custom-coloured profile needs these.
    cards: [std::cell::OnceCell<Box<Theme>>; 2],
    /// The toasts showing, their clocks and those going
    /// (`plugin_toasts`).
    pub toasts: crate::plugin_toasts::Toasts,
}

impl Kept {
    pub fn forget_cards(&mut self) {
        self.cards = Default::default();
    }

    /// The theme a drawing on a card painted in `inks` takes: the shown one
    /// on a plain card, the card's own inks on a person's colours.
    pub fn card<'a>(&'a self, theme: &'a Theme, inks: &crate::profile::look::Inks) -> &'a Theme {
        if !inks.themed {
            return theme;
        }
        self.cards[usize::from(inks.light)]
            .get_or_init(|| Box::new(crate::profile::look::on_card(theme, inks.light)))
    }

    /// Brings the pictures from the web the drawings show up to what the core
    /// holds of them, and answers the ones nobody has asked for yet.
    fn web_pictures<'a>(
        &'a mut self,
        slots: &'a Slots,
        mut live: std::collections::HashSet<(&'a str, &'a str)>,
        plugins: Option<&yapfast_core::plugins::PluginState>,
        store: &std::collections::HashMap<String, Arc<yapfast_core::chat::Picture>>,
    ) -> Vec<(String, String)> {
        use yapfast_core::plugins::state::WebPictureState;
        let mut wanted = Vec::new();
        for (plugin, src) in web_sources(slots) {
            live.insert((&plugin.id, src));
            // A folder preview has local assets even without a plugin store.
            let Some(plugins) = plugins else {
                continue;
            };
            let Some(source @ Source::Web { url, .. }) = ui::source(src) else {
                continue;
            };
            let at = plugin_tree::image_key(&plugin.id, src);
            // A Discord CDN picture is Yapfast's own: the window asks the
            // core's picture store for it, as it does avatars
            // ([`cdn_pictures`]), and shows it while the store holds it.
            if source.discord_cdn() {
                match store.get(url) {
                    Some(picture) => {
                        if !matches!(self.images.get(&at), Some(Some(_))) {
                            self.images
                                .insert(at, Some(crate::pictures::shared(picture)));
                        }
                    }
                    None => {
                        self.images.remove(&at);
                    }
                }
                continue;
            }
            match plugins.web_pictures.get(&plugin.id, url) {
                None => wanted.push((plugin.id.clone(), url.to_owned())),
                Some(WebPictureState::Loading) => {}
                Some(WebPictureState::Failed) => {
                    self.images.entry(at).or_insert(None);
                    // A failure may have been the network not being up yet:
                    // it is asked for again after a wait, a few times.
                    if plugins
                        .web_pictures
                        .retry_due(&plugin.id, url, std::time::Instant::now())
                    {
                        wanted.push((plugin.id.clone(), url.to_owned()));
                    }
                }
                Some(WebPictureState::Ready(picture)) => {
                    if !matches!(self.images.get(&at), Some(Some(_))) {
                        // The decode is straight RGBA; an `Rgba` handle
                        // is the renderer's format, as every other
                        // picture's is: on the CPU premultiplied BGRA.
                        let mut pixels = picture.rgba.clone();
                        crate::paint::to_native(&mut pixels);
                        self.images.insert(
                            at,
                            Some(iced::widget::image::Handle::from_rgba(
                                picture.width,
                                picture.height,
                                pixels,
                            )),
                        );
                    }
                }
            }
        }
        live.extend(self.toasts.leaving_pictures());
        self.images.retain(|key, _| {
            key.split_once('\u{1f}')
                .is_some_and(|source| live.contains(&source))
        });
        wanted.sort();
        wanted.dedup();
        wanted
    }

    pub fn local(&self, plugin: &str, slot: Slot) -> &Local {
        self.locals.get(&key(plugin, slot)).unwrap_or(&self.empty)
    }

    /// What a drawing of `plugin`'s reads besides its tree.
    pub fn paint<'a>(&'a self, ctx: Ctx<'a>, plugin: &'a PluginName, slot: Slot) -> Paint<'a> {
        Paint {
            look: ctx.look,
            local: self.local(&plugin.id, slot),
            images: &self.images,
            plugin: &plugin.id,
            slot,
            // A button's tooltip names its plugin only with the credits on:
            // Yapfast's own buttons say what they do and nothing more.
            owner: if ctx.layout.plugin_credits {
                &plugin.name
            } else {
                ""
            },
        }
    }

    /// Keeps what `act` changes in `scope`'s drawing; true when the plugin
    /// is to hear of it.
    pub fn apply(&mut self, scope: &Scope, act: &Act) -> bool {
        self.locals.entry(scope.key()).or_default().apply(act)
    }

    /// Follows what the plugins drew since the last look: a drawing a plugin
    /// made again lets go of the drafts it now answers, its text areas get
    /// their editors, its pictures are read, and a drawing that went takes
    /// what was kept for it.
    fn follow(
        &mut self,
        slots: &Slots,
        picture: impl Fn(&str, &str) -> Option<iced::widget::image::Handle>,
    ) {
        let stamp = Slot::ALL
            .into_iter()
            .fold(0u64, |sum, slot| sum.wrapping_add(slots.changes(slot)));
        if stamp == self.stamp {
            return;
        }
        self.stamp = stamp;
        let names = slots.names();
        let mut live = Vec::new();
        for drawn in slots.all_drawn() {
            let Some(plugin) = names.get(drawn.plugin) else {
                continue;
            };
            // Each toast is kept by its own name; a tree a plugin drew in the
            // toast slot itself, as the slot's.
            let at = match (drawn.slot, drawn.tree.subject.as_deref()) {
                (Slot::Toast, Some(subject)) => {
                    crate::plugin_toasts::key(&plugin.id, Some(subject))
                }
                _ => key(&plugin.id, drawn.slot),
            };
            live.push(at.clone());
            let before = self.seen.get(&at);
            if before.is_some_and(|before| Arc::ptr_eq(before, &drawn.tree)) {
                continue;
            }
            let local = self.locals.entry(at.clone()).or_default();
            redrawn(local, before.map(Arc::as_ref), &drawn.tree);
            local.prepare(&drawn.tree);
            self.seen.insert(at, Arc::clone(&drawn.tree));
            read_pictures(&mut self.images, &plugin.id, &drawn.tree, &picture);
        }
        // A card under a message may show the plugin's pictures too.
        for decoration in slots.all_decorations() {
            if let (Some(plugin), Some(tree)) =
                (names.get(decoration.plugin), decoration.tree.as_deref())
            {
                read_pictures(&mut self.images, &plugin.id, tree, &picture);
            }
        }
        self.locals.retain(|at, _| live.contains(at));
        self.seen.retain(|at, _| live.contains(at));
        self.toasts.follow(slots, std::time::Instant::now());
    }
}

/// A plugin drew `tree` again over `before`: a field it now gives the text
/// typed into it, or gives a text of its own, shows the plugin's from now on.
fn redrawn(local: &mut Local, before: Option<&Tree>, tree: &Tree) {
    let value = |tree: &Tree, id: &str| {
        tree.cells()
            .into_iter()
            .find(|cell| cell.id == id)
            .map(|cell| cell.value.clone())
    };
    local.drafts.retain(|id, draft| {
        let now = value(tree, id);
        let then = before.and_then(|before| value(before, id));
        now.is_some() && now.as_deref() != Some(draft.as_str()) && now == then
    });
    // A choice the plugin answered shows its value from now on.
    local.settle_picks(before, tree);
    // A text area the plugin gave other text starts over from it.
    for cell in tree.cells() {
        if cell.kind == Kind::Textarea
            && before.and_then(|before| value(before, &cell.id)) != Some(cell.value.clone())
        {
            local.areas.remove(&cell.id);
        }
    }
}

/// The most a plugin's picture file may hold.
const PICTURE_BYTES: u64 = 1 << 20;

/// Reads the pictures `tree`'s image cells name from the plugin's own
/// assets, once each. A picture from the web is not fetched by the window:
/// its cell keeps its room and shows its `text`.
fn read_pictures(
    images: &mut Images,
    plugin: &str,
    tree: &Tree,
    picture: &impl Fn(&str, &str) -> Option<iced::widget::image::Handle>,
) {
    for src in tree.cells().into_iter().flat_map(Cell::pictures) {
        let Some(Source::Asset(path)) = ui::source(src) else {
            continue;
        };
        let at = plugin_tree::image_key(plugin, src);
        if images.contains_key(&at) {
            continue;
        }
        let handle = picture(plugin, path);
        images.insert(at, handle);
    }
}

/// A picture from inside `root`, by its relative path: none past the size
/// cap, and none a link leads out of the folder to.
fn read_picture(root: &Path, path: &str) -> Option<iced::widget::image::Handle> {
    let root = root.canonicalize().ok()?;
    let file = root.join(path).canonicalize().ok()?;
    if !file.starts_with(&root) || std::fs::metadata(&file).ok()?.len() > PICTURE_BYTES {
        return None;
    }
    Some(iced::widget::image::Handle::from_bytes(
        std::fs::read(file).ok()?,
    ))
}

/// Every picture source plugins' image, icon and tile cells name, in slots and
/// under messages, with the plugin that drew it.
fn web_sources(slots: &Slots) -> impl Iterator<Item = (&PluginName, &str)> {
    let names = slots.names();
    slots
        .all_drawn()
        .iter()
        .filter_map(|drawn| Some((names.get(drawn.plugin)?, drawn.tree.as_ref())))
        .chain(slots.all_decorations().filter_map(|decoration| {
            Some((names.get(decoration.plugin)?, decoration.tree.as_deref()?))
        }))
        .flat_map(|(plugin, tree)| {
            tree.cells()
                .into_iter()
                .flat_map(Cell::pictures)
                .map(move |src| (plugin, src))
        })
        .chain(slots.surface_pictures())
        .chain(slots.badge_pictures())
}

/// The Discord CDN pictures plugins' cells show (an avatar `people.get`
/// gave, a server's icon), which the window asks the core's picture store
/// for with the avatars on screen, through Yapfast's own session.
pub fn cdn_pictures(slots: &Slots) -> Vec<String> {
    slots.discord_pictures()
}

/// What plugins added to one reaction chip of a message, in the order they
/// answered: the pictures and words of each, with the plugin's name for the
/// tooltip.
pub fn reaction_chips<'a>(
    slots: &'a Slots,
    item: &'a str,
    key: &'a str,
) -> impl Iterator<Item = (&'a str, &'a yapfast_plugin_api::message::ReactionChip)> {
    let names = slots.names();
    slots.decorations(item).flat_map(move |decoration| {
        let plugin = names
            .get(decoration.plugin)
            .map_or("", |name| name.name.as_str());
        decoration
            .inline
            .reactions
            .iter()
            .filter(move |chip| chip.key == key)
            .map(move |chip| (plugin, chip))
    })
}

thread_local! {
    /// The time patterns the clock was last given.
    static TIME_PATTERNS: std::cell::RefCell<Option<yapfast_core::plugins::prefs::TimeOptions>> =
        const { std::cell::RefCell::new(None) };
}

/// Brings what the window keeps up to what the plugins drew; called as the
/// window syncs, and nothing while no plugin draws.
pub fn follow(app: &mut App) {
    // Spoilers a plugin asked to show, as clicking each would: a message's,
    // or every message's of the room on screen.
    let reveals = app
        .client
        .app
        .state
        .plugin_slots
        .as_deref_mut()
        .map(yapfast_core::plugins::slots::Slots::take_reveals)
        .unwrap_or_default();
    for (room, message) in reveals {
        let state = app.client.state();
        if state.selected.as_deref() != Some(room.as_str()) {
            continue;
        }
        let shown: Vec<String> = state
            .messages
            .iter()
            .filter(|held| message.as_deref().is_none_or(|item| held.item == item))
            .flat_map(|held| {
                let spoilers = held.body.matches("||").count() / 2;
                (0..spoilers)
                    .map(|spoiler| format!("{}/{spoiler}", held.item))
                    .chain(
                        held.attachments
                            .iter()
                            .enumerate()
                            .filter(|(_, attachment)| attachment.spoiler)
                            .map(|(index, _)| crate::message::reveal_key(&held.item, index)),
                    )
                    .collect::<Vec<_>>()
            })
            .collect();
        app.timeline.revealed.extend(shown);
        app.dirty = true;
    }
    // Folders a plugin asked the rail to open or close (`ui.open_folder`),
    // as a click on each would: the layout keeps them, the lists are made
    // again, and the core hears the set as it hears a click's.
    let folder_acts = app
        .client
        .app
        .state
        .plugin_slots
        .as_deref_mut()
        .map(yapfast_core::plugins::slots::Slots::take_folder_acts)
        .unwrap_or_default();
    if !folder_acts.is_empty() {
        let one_folder = crate::sidebar::tree::one_folder(app);
        for (folder, open) in folder_acts {
            if one_folder {
                if open {
                    app.layout.tree_folder = Some(folder);
                } else if app.layout.tree_folder.as_deref() == Some(folder.as_str()) {
                    app.layout.tree_folder = None;
                }
            } else if open {
                app.layout.open_folders.insert(folder);
            } else {
                app.layout.open_folders.remove(&folder);
            }
        }
        if one_folder {
            crate::layout::store(app.client.root(), "tree_folder", &app.layout.tree_folder);
        } else {
            crate::layout::store(app.client.root(), "open_folders", &app.layout.open_folders);
        }
        app.lists_shown = None;
        app.report_open_folders();
        app.dirty = true;
    }
    let Some(slots) = app.client.app.state.plugin_slots.as_deref() else {
        app.plugin_kept.images.clear();
        // No plugin left to give the clock patterns.
        if TIME_PATTERNS
            .with(|applied| applied.borrow_mut().take())
            .is_some()
        {
            yapfast_core::clock_format::set(None);
            crate::timeline::clocks::retime(app);
        }
        return;
    };
    // A plugin's patterns for message times (`ui.time_options`): set for the
    // clock, and the times on screen worked out again when they change.
    let time = slots.time_options();
    if TIME_PATTERNS.with(|applied| *applied.borrow() != time) {
        TIME_PATTERNS.with(|applied| applied.borrow_mut().clone_from(&time));
        yapfast_core::clock_format::set(time.map(|time| yapfast_core::clock_format::TimeFormats {
            same_day: time.same_day,
            last_day: time.last_day,
            last_week: time.last_week,
            other: time.other,
        }));
        crate::timeline::clocks::retime(app);
        app.dirty = true;
    }
    let Some(slots) = app.client.app.state.plugin_slots.as_deref() else {
        return;
    };
    // A plugin's loop starts a video or a sound file again when it ends.
    if slots.media_options().video_loop == Some(true)
        && app
            .client
            .app
            .state
            .video
            .as_ref()
            .is_some_and(|video| video.ended && !video.playing)
    {
        app.client
            .dispatch(yapfast_core::application::Action::Video(
                yapfast_core::chat::VideoCommand::Seek(0),
            ));
        app.client
            .dispatch(yapfast_core::application::Action::Video(
                yapfast_core::chat::VideoCommand::Play,
            ));
    }
    let Some(slots) = app.client.app.state.plugin_slots.as_deref() else {
        return;
    };
    let plugins = app.client.app.state.plugins.as_ref();
    // An installed plugin's picture is one of its assets, read from the store
    // as `assets.get` reads it. A `YAPFAST_PLUGINS_DIR` preview has no store
    // entry, so its pictures are read from its folder.
    let folders = app.plugin_kept.folders.clone();
    let picture = |id: &str, name: &str| {
        plugins
            .and_then(|plugins| plugins.picture(id, name))
            .map(iced::widget::image::Handle::from_bytes)
            .or_else(|| folders.get(id).and_then(|root| read_picture(root, name)))
    };
    let mut live = std::collections::HashSet::new();
    // The pictures overlays show, read once each from the plugin's assets.
    for (plugin, layer) in &app.client.app.state.plugin_overlays {
        for sprite in &layer.sprites {
            live.insert((plugin.as_str(), sprite.image.as_str()));
            let at = plugin_tree::image_key(plugin, &sprite.image);
            app.plugin_kept
                .images
                .entry(at)
                .or_insert_with(|| picture(plugin, &sprite.image));
        }
    }
    app.plugin_kept.follow(slots, picture);
    // Pictures from the web: asked for once each, through the plugin's gate,
    // and shown as they arrive; a cell shows its placeholder meanwhile.
    let wanted = app.plugin_kept.web_pictures(
        slots,
        live,
        plugins.map(|plugins| &**plugins),
        &app.client.app.state.pictures,
    );
    if !wanted.is_empty() {
        app.client
            .dispatch(yapfast_core::application::Action::Plugin(
                yapfast_core::application::plugins::Action::WantPictures(wanted),
            ));
    }
    // A plugin's own settings page, while it shows, gets its text areas'
    // editors as a slot's drawing does.
    let Some(slots) = app.client.app.state.plugin_slots.as_deref() else {
        return;
    };
    if let Some(settings) = app.win.settings.get_mut()
        && let Some(open) = settings.plugins.open.as_deref()
        && let Some(drawn) = slots.drawn_by(open, Slot::SettingsPage)
    {
        settings.plugins.local.prepare(&drawn.tree);
        settings.plugins.local.follow(&drawn.tree);
    }
}

/// What the person did with a plugin's drawing: kept here, and handed to the
/// plugin when it is the plugin's to hear of.
pub fn act(app: &mut App, scope: Scope, act: Act) {
    if !app.plugin_kept.apply(&scope, &act) {
        return;
    }
    let (Act::Set { id, value } | Act::Edit { id, value }) = act else {
        return;
    };
    app.client
        .dispatch(yapfast_core::application::Action::PluginInput(
            yapfast_core::plugins::Input::Widget {
                plugin: scope.plugin,
                slot: scope.slot,
                id,
                value,
                subject: scope.subject,
            },
        ));
}

/// The message a cell of `plugin`'s drawing in `slot` sends.
fn acted(plugin: &str, slot: Slot, subject: &str) -> impl Fn(Act) -> Message + use<> {
    let scope = Scope {
        plugin: plugin.to_owned(),
        slot,
        subject: subject.to_owned(),
    };
    move |act| Message::PluginAct(scope.clone(), act)
}

/// One plugin's drawing in `slot`, about `subject`.
fn draw<'a>(
    ctx: Ctx<'a>,
    drawn: &'a Drawn,
    plugin: &'a PluginName,
    subject: &str,
) -> Element<'a, Message> {
    plugin_tree::draw(
        ctx.plugin_kept.paint(ctx, plugin, drawn.slot),
        &drawn.tree,
        acted(&plugin.id, drawn.slot, subject),
    )
}

/// One plugin's buttons in `slot`, on one line.
fn draw_inline<'a>(
    ctx: Ctx<'a>,
    drawn: &'a Drawn,
    plugin: &'a PluginName,
    subject: &str,
) -> Element<'a, Message> {
    plugin_tree::draw_inline(
        ctx.plugin_kept.paint(ctx, plugin, drawn.slot),
        &drawn.tree,
        acted(&plugin.id, drawn.slot, subject),
    )
}

/// The plugins drawing in `slot`, with their names; empty without any.
/// [`shown`] on one person's profile: each plugin's drawing for them, else
/// its drawing for everyone.
fn shown_for<'a>(ctx: Ctx<'a>, slot: Slot, person: &str) -> Vec<(&'a Drawn, &'a PluginName)> {
    let Some(slots) = ctx.state.plugin_slots.as_deref() else {
        return Vec::new();
    };
    slots
        .drawn_for(slot, person)
        .into_iter()
        .filter_map(|drawn| Some((drawn, slots.names().get(drawn.plugin)?)))
        .collect()
}

fn shown<'a>(ctx: Ctx<'a>, slot: Slot) -> Vec<(&'a Drawn, &'a PluginName)> {
    let Some(slots) = ctx.state.plugin_slots.as_deref() else {
        return Vec::new();
    };
    slots
        .drawn(slot)
        .filter_map(|drawn| Some((drawn, slots.names().get(drawn.plugin)?)))
        .collect()
}

/// What plugins say over the conversation, as the strips Yapfast's own
/// notices are (`banners::strip`): Yapfast's warning about a plugin and
/// Discord's limits first, then each plugin's notice (`ui.notice`, about the
/// open conversation), which stays until it's dismissed or its plugin takes
/// it back. Their toasts float in a corner instead (`plugin_toasts`).
pub fn strips<'a>(ctx: Ctx<'a>) -> Vec<Element<'a, Message>> {
    let mut lines = Vec::new();
    if let Some(rate) = rate_strip(ctx) {
        lines.push(rate);
    }
    let room = ctx
        .state
        .selected_room()
        .map_or("", |room| room.id.as_str());
    for (drawn, plugin) in shown(ctx, Slot::Banner) {
        lines.push(plugin_strip(ctx, drawn, plugin, room));
    }
    lines
}

/// One plugin's notice as a strip: the notice's mark before it
/// unless its drawing starts with an icon or a picture of its own, its
/// drawing, and Dismiss, which names the plugin on hover.
fn plugin_strip<'a>(
    ctx: Ctx<'a>,
    drawn: &'a Drawn,
    plugin: &'a PluginName,
    subject: &'a str,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let lead = (!leads_itself(&drawn.tree)).then(|| {
        ctx.look
            .glyph(
                crate::pictures::Icon::TriangleAlert,
                crate::banners::LEAD,
                theme.accent,
            )
            .into()
    });
    // A drawing wider than the strip is cut at its edge rather than
    // pushing Dismiss out of the window.
    // Several lines (a stack of toasts) are one strip: Dismiss sits with
    // the first line, as a notice's does, not in the middle of the block.
    let (first, below) = match drawn.tree.rows.split_first() {
        Some((first, rest)) if !rest.is_empty() => {
            let paint = ctx.plugin_kept.paint(ctx, plugin, drawn.slot);
            (
                plugin_tree::draw_rows(
                    paint,
                    std::slice::from_ref(first),
                    acted(&plugin.id, drawn.slot, subject),
                ),
                Some(
                    container(plugin_tree::draw_rows(
                        paint,
                        rest,
                        acted(&plugin.id, drawn.slot, subject),
                    ))
                    .width(Length::Fill)
                    .clip(true)
                    .into(),
                ),
            )
        }
        _ => (draw(ctx, drawn, plugin, subject), None),
    };
    let body = container(credited_over(ctx, plugin, first))
        .width(Length::Fill)
        .clip(true);
    let dismiss = tooltip(
        controls::action(
            theme,
            "Dismiss",
            ActionKind::Ghost,
            Some(dismissed(&plugin.id, drawn.slot)),
        )
        .small(),
        controls::tip(theme, format!("From the {}", credit_line(&plugin.name))),
        tooltip::Position::Bottom,
    )
    .gap(6);
    let strip = crate::banners::stack(ctx, lead, body.into(), below, [dismiss.into()]);
    // A toast that named a room or an id takes a click anywhere a widget of
    // its own or Dismiss doesn't, which those capture first.
    match &drawn.tree.click {
        Some(click) => iced::widget::mouse_area(strip)
            .on_press(Message::Plugin(yapfast_core::plugins::Input::Clicked {
                plugin: plugin.id.clone(),
                notification: false,
                id: click.id.clone(),
                room: click.room.clone(),
                message: click.message.clone(),
                // A banner, not one of the toast cards: its whole slot goes.
                toast: None,
            }))
            .interaction(iced::mouse::Interaction::Pointer)
            .into(),
        None => strip,
    }
}

/// Whether a drawing leads itself rather than taking the notice's mark: it
/// starts with a mark of its own (a text with one of Yapfast's icons, a
/// picture, a list row with one), or it is more than one line of words (a
/// notification with its picture and lines), which the mark would only
/// stand beside.
fn leads_itself(tree: &Tree) -> bool {
    let Some(first) = tree.rows.first().and_then(|row| row.cells.first()) else {
        return false;
    };
    let one_line =
        tree.rows.len() == 1 && matches!(first.kind, Kind::Text | Kind::Muted | Kind::Heading);
    match first.kind {
        Kind::Icon | Kind::Image => true,
        Kind::Item => !first.src.is_empty() || first.width.is_some(),
        _ => plugin_tree::kit_icon(&first.icon).is_some() || !one_line,
    }
}

/// The dialog a plugin asks, drawn as Yapfast's own dialogs are
/// (`theme_art::framed_dialog`): its title on the first line with the close
/// button beside it, which names the plugin on hover, then the plugin's
/// drawing, 12 px apart in 20 px of padding, scrolling in the kit's scroller
/// past the window's height. The title is the drawing's first row when that
/// is a title or a heading alone, else the plugin's name. Several plugins'
/// dialogs show one at a time, the first to ask first; a click outside or
/// Escape dismisses it. A locked one (`ui.open_dialog` `lock`, under
/// `ui.lock`) has no close button and neither closes it: it stays until the
/// plugin takes it back or is turned off (Settings > Plugins lies under it,
/// so the person reaches that from the window's own menu).
pub fn dialog<'a>(ctx: Ctx<'a>, subject: &'a str) -> Option<Element<'a, Message>> {
    let (drawn, plugin) = shown(ctx, Slot::Dialog).into_iter().next()?;
    // What the plugin said its dialog is about, else the conversation.
    let subject = drawn.tree.subject.as_deref().unwrap_or(subject);
    let close = if drawn.tree.lock {
        Message::Nothing
    } else {
        dismissed(&plugin.id, Slot::Dialog)
    };
    let paint = ctx.plugin_kept.paint(ctx, plugin, Slot::Dialog);
    let label = format!("Close \u{b7} {}", credit_line(&plugin.name));
    // A locked dialog's head is its title alone: nothing to close it with.
    let head_of = |title: Element<'a, Message>| -> Element<'a, Message> {
        if drawn.tree.lock {
            row![container(title).width(Length::Fill).clip(true)]
                .align_y(Alignment::Center)
                .into()
        } else {
            ctx.look.dialog_head_of(title, close.clone(), label.clone())
        }
    };
    let (head, rest) = match heading_row(&drawn.tree) {
        // The drawing's own heading is the dialog's title: its words in
        // their own colours, a picture before them, nothing said twice.
        Some((line, rest)) => {
            let mut title = row![].spacing(8).align_y(Alignment::Center);
            for cell in &line.cells {
                title = title.push(match cell.kind {
                    Kind::Title | Kind::Heading => ctx.look.dialog_title(
                        cell.text.as_str(),
                        yapfast_plugin_api::text::colour(&cell.colour).map(|colour| {
                            plugin_tree::readable(ctx.look.theme, crate::style::hex(colour))
                        }),
                    ),
                    _ => plugin_tree::draw_cell(
                        paint,
                        cell,
                        acted(&plugin.id, Slot::Dialog, subject),
                    ),
                });
            }
            (head_of(title.into()), rest)
        }
        None => {
            let (title, rest) = titled(&drawn.tree, &plugin.name, false);
            (head_of(ctx.look.dialog_title(title, None)), rest)
        }
    };
    let mut body = vec![head];
    if ctx.layout.plugin_credits {
        body.push(credit(ctx.look.theme, plugin));
    }
    if !rest.is_empty() {
        body.push(
            container(plugin_tree::draw_rows(
                ctx.plugin_kept.paint(ctx, plugin, Slot::Dialog),
                rest,
                acted(&plugin.id, Slot::Dialog, subject),
            ))
            .width(Length::Fill)
            .clip(true)
            .into(),
        );
    }
    Some(crate::theme_art::framed_dialog(
        ctx,
        body,
        crate::dialog::CONFIRM_WIDTH,
        close,
    ))
}

/// What closing a plugin's notice or dialog tells it.
pub fn dismissed(plugin: &str, slot: Slot) -> Message {
    Message::Plugin(yapfast_core::plugins::Input::Dismissed {
        plugin: plugin.to_owned(),
        slot,
        toast: None,
    })
}

/// What the warning about a plugin and Discord's limits does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RateAct {
    Dismiss,
    /// Opens the plugin's page in Settings, where its routes are listed.
    Open(String),
    /// A second passed while it shows.
    Tick,
}

/// How long the warning stays over the conversation.
const RATE_SHOWN_MS: u64 = 12_000;

pub fn rate_act(app: &mut App, act: RateAct) -> iced::Task<Message> {
    use yapfast_core::application::{Action, plugins::Action as PluginAction};
    let dismiss = |app: &mut App| {
        app.client
            .dispatch(Action::Plugin(PluginAction::DismissRateWarning));
        app.dirty = true;
    };
    match act {
        RateAct::Dismiss => {
            dismiss(app);
            iced::Task::none()
        }
        RateAct::Tick => {
            let old = app
                .client
                .state()
                .plugin_rate_warning
                .as_ref()
                .is_some_and(|shown| {
                    yapfast_core::clock::now_ms().saturating_sub(shown.at) >= RATE_SHOWN_MS
                });
            if old {
                dismiss(app);
            }
            iced::Task::none()
        }
        RateAct::Open(id) => {
            dismiss(app);
            let open = app.update(crate::app::settings(crate::settings::Event::Open(
                crate::settings::Section::Plugins,
            )));
            let page = app.update(crate::app::settings(crate::settings::Event::Plugin(
                crate::settings::PluginEvent::Open(id),
            )));
            iced::Task::batch([open, page])
        }
    }
}

/// Yapfast's own warning that a plugin's Discord requests came close to
/// Discord's rate limits, reached them or went over: a strip over the
/// conversation as its other notices are, its mark in the warning tone, with
/// the plugin's page a click away.
fn rate_strip<'a>(ctx: Ctx<'a>) -> Option<Element<'a, Message>> {
    let shown = ctx.state.plugin_rate_warning.as_ref()?;
    if ctx.layout.plugin_rate_warnings == Some(false) {
        return None;
    }
    let theme = ctx.look.theme;
    let title = match shown.level {
        yapfast_core::plugins::rates::Level::Refused => "Discord refused a plugin's requests",
        yapfast_core::plugins::rates::Level::Reached => "A plugin reached Discord's rate limit",
        _ => "A plugin is close to Discord's rate limit",
    };
    Some(crate::banners::strip(
        ctx,
        Some(
            ctx.look
                .glyph(
                    crate::pictures::Icon::TriangleAlert,
                    crate::banners::LEAD,
                    theme.loud,
                )
                .into(),
        ),
        text(format!("{title}. {}", shown.words))
            .size(15)
            .color(theme.text)
            .width(Length::Fill)
            .into(),
        [
            controls::action(
                theme,
                "Open its page",
                ActionKind::Ghost,
                Some(Message::PluginRate(RateAct::Open(shown.plugin.to_string()))),
            )
            .small()
            .into(),
            controls::action(
                theme,
                "Dismiss",
                ActionKind::Ghost,
                Some(Message::PluginRate(RateAct::Dismiss)),
            )
            .small()
            .into(),
        ],
    ))
}

/// The buttons plugins add to a row of Yapfast's own (`slot` is one of
/// buttons), drawn as that row's own buttons and as far apart, each saying
/// in its tooltip what it does and whose it is.
pub fn buttons<'a>(ctx: Ctx<'a>, slot: Slot, subject: &'a str) -> Option<Element<'a, Message>> {
    let gap = match slot {
        Slot::Composer => 6,
        Slot::HoverBar => 0,
        Slot::CallActions => 12,
        Slot::AsideHeader => 8,
        _ => 4,
    };
    let mut buttons = row![].spacing(gap).align_y(Alignment::Center);
    let mut any = false;
    for (drawn, plugin) in shown(ctx, slot) {
        buttons = buttons.push(draw_inline(ctx, drawn, plugin, subject));
        any = true;
    }
    any.then(|| buttons.into())
}

/// The buttons plugins add to the voice panel, drawn as the panel's own
/// buttons are: an even row of 32 px tiles on the raised ground, each with
/// its icon (or its words, for a button that names none) and a tooltip that
/// says what it does and whose it is, "Back · Controls plugin".
pub fn dock_buttons<'a>(
    ctx: Ctx<'a>,
    slot: Slot,
    subject: &'a str,
) -> Option<Element<'a, Message>> {
    let theme = ctx.look.theme;
    let mut tiles = row![].spacing(8).align_y(Alignment::Center);
    let mut any = false;
    for (drawn, plugin) in shown(ctx, slot) {
        let message = acted(&plugin.id, slot, subject);
        for cell in drawn.tree.rows.iter().flat_map(|row| &row.cells) {
            if cell.kind != Kind::Button {
                continue;
            }
            let said = if cell.tooltip.is_empty() {
                &cell.text
            } else {
                &cell.tooltip
            };
            let label = if ctx.layout.plugin_credits {
                format!("{said} \u{b7} {}", credit_line(&plugin.name))
            } else {
                said.clone()
            };
            let press = cell.enabled.then(|| {
                message(Act::Set {
                    id: cell.id.clone(),
                    value: String::new(),
                })
            });
            let tile = match plugin_tree::kit_icon(&cell.icon) {
                Some(icon) => controls::dock_button(
                    ctx.look.glyph(icon, 20, theme.secondary),
                    label,
                    false,
                    theme,
                    press,
                ),
                None => {
                    let (rest, lit) = (theme.raised, theme.hover);
                    let enabled = press.is_some();
                    tooltip(
                        iced::widget::button(
                            container(text(cell.text.clone()).size(14).color(theme.secondary))
                                .center(Length::Fill),
                        )
                        .padding(0)
                        .width(Length::Fill)
                        .height(32)
                        .on_press_maybe(press)
                        .style(move |_, status| {
                            iced::widget::button::Style {
                                background: Some(
                                    if enabled
                                        && matches!(
                                            status,
                                            iced::widget::button::Status::Hovered
                                                | iced::widget::button::Status::Pressed
                                        )
                                    {
                                        lit
                                    } else {
                                        rest
                                    }
                                    .into(),
                                ),
                                border: iced::Border::default().rounded(8),
                                ..Default::default()
                            }
                        }),
                        controls::tip(theme, label),
                        tooltip::Position::Top,
                    )
                    .gap(6)
                    .into()
                }
            };
            tiles = tiles.push(tile);
            any = true;
        }
    }
    any.then(|| tiles.into())
}

/// The buttons a plugin adds beside the composer's, for the open
/// conversation.
pub fn composer_buttons<'a>(ctx: Ctx<'a>, subject: &'a str) -> Option<Element<'a, Message>> {
    buttons(ctx, Slot::Composer, subject)
}

/// The buttons a plugin adds to a message's hover bar, before More, for the
/// message `item` of the open conversation.
pub fn hover_bar<'a>(ctx: Ctx<'a>, item: &'a str) -> Option<Element<'a, Message>> {
    buttons(ctx, Slot::HoverBar, item)
}

/// The rows plugins add to a menu from their `menu.message` or `menu.user`
/// drawing, as Yapfast's own rows: each button a row with its icon (the
/// Plugins glyph without one), choosing it what pressing the button would
/// be, and each toggle a row with a checkbox at its end, choosing it what
/// flipping the toggle would be, about `subject`.
pub fn menu_rows(
    state: &yapfast_core::application::AppState,
    slot: Slot,
    subject: &str,
) -> Vec<crate::menus::MenuRow> {
    let Some(slots) = state.plugin_slots.as_deref() else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for drawn in slots.drawn(slot) {
        let Some(plugin) = slots.names().get(drawn.plugin) else {
            continue;
        };
        for cell in drawn.tree.rows.iter().flat_map(|row| &row.cells) {
            let toggle = cell.kind == Kind::Toggle;
            if !(cell.kind == Kind::Button || toggle) || !cell.enabled {
                continue;
            }
            rows.push(crate::menus::MenuRow {
                act: crate::menus::MenuAct::PluginAct(
                    Scope {
                        plugin: plugin.id.clone(),
                        slot,
                        subject: subject.to_owned(),
                    },
                    Act::Set {
                        id: cell.id.clone(),
                        value: if toggle {
                            (!cell.checked).to_string()
                        } else {
                            String::new()
                        },
                    },
                ),
                label: cell
                    .text
                    .chars()
                    .take(ui::LABEL_CHARS)
                    .collect::<String>()
                    .into(),
                icon: Some(
                    crate::plugin_tree::kit_icon(&cell.icon)
                        .unwrap_or(crate::pictures::Icon::Plugins),
                ),
                danger: cell.variant == ui::Variant::Danger,
                // The first of them under a line, after Yapfast's own.
                separated: rows.is_empty(),
                disabled: false,
                // Whose row it is, so no plugin's row passes for Yapfast's own.
                subtitle: Some(plugin.name.clone().into()),
                check: if toggle {
                    crate::controls::Check::Box(cell.checked)
                } else {
                    crate::controls::Check::None
                },
                key: String::new(),
                submenu: Vec::new(),
                side: Vec::new(),
                shortcut: None,
                click: None,
            });
        }
    }
    rows
}

/// What plugins drew on one message, as one number that changes whenever one
/// of their decorations of it does, and the marks they laid over its words.
///
/// The slots keep a decoration that didn't change as the same `Arc`, so its
/// address is what the number is made of: a row is laid out again only when a
/// plugin's answer about it really moved.
pub fn decor(slots: &Slots, item: &str) -> (u64, crate::markdown::Decor) {
    use crate::markdown::{Beside, Decor, Mark, MarkLook, Picture, Swap, SwapWith, Tip};
    use std::hash::{Hash, Hasher};
    use yapfast_plugin_api::message::MarkStyle;
    let mut hasher = std::hash::DefaultHasher::new();
    let mut decor = Decor::default();
    let mut any = false;
    let mention =
        |id: &str| yapfast_core::mention::link(&yapfast_core::mention::Target::User(id.to_owned()));
    let role =
        |id: &str| yapfast_core::mention::link(&yapfast_core::mention::Target::Role(id.to_owned()));
    for decoration in slots.decorations(item) {
        any = true;
        decoration.plugin.hash(&mut hasher);
        decoration
            .tree
            .as_ref()
            .map(|tree| std::sync::Arc::as_ptr(tree) as usize)
            .hash(&mut hasher);
        (std::sync::Arc::as_ptr(&decoration.inline) as usize).hash(&mut hasher);
        (
            decoration.hide,
            decoration.hide_media,
            decoration.blur_media,
            decoration.hide_embeds,
        )
            .hash(&mut hasher);
        let inline = &decoration.inline;
        decor.marks.extend(inline.marks.iter().map(|mark| {
            Mark {
                text: mark.text.clone(),
                look: match mark.style {
                    MarkStyle::Bold => MarkLook::Bold,
                    MarkStyle::Italic => MarkLook::Italic,
                    MarkStyle::Strike => MarkLook::Strike,
                    MarkStyle::Highlight => MarkLook::Highlight,
                    MarkStyle::Spoiler => MarkLook::Spoiler,
                    MarkStyle::Link => MarkLook::Link,
                    MarkStyle::Wiggle => MarkLook::Wiggle,
                    MarkStyle::Rainbow => MarkLook::Rainbow,
                    MarkStyle::Colour => MarkLook::Colour,
                },
                url: mark.url.clone(),
                tip: mark.tooltip.clone(),
                colour: mark
                    .colour
                    .as_deref()
                    .and_then(yapfast_plugin_api::text::colour),
                ground: mark
                    .background
                    .as_deref()
                    .and_then(yapfast_plugin_api::text::colour),
            }
        }));
        decor
            .pictures
            .extend(inline.pictures.iter().filter_map(|picture| {
                Some(Picture {
                    url: picture.address()?,
                    beside: if !picture.role.is_empty() {
                        Beside::Link(role(&picture.role))
                    } else if picture.mention.is_empty() {
                        Beside::Words(picture.text.clone())
                    } else {
                        Beside::Link(mention(&picture.mention))
                    },
                    after: picture.after,
                    round: picture.round,
                    tip: (!picture.tooltip.is_empty()).then(|| picture.tooltip.clone()),
                })
            }));
        decor.tips.extend(inline.tooltips.iter().map(|tip| Tip {
            link: if tip.mention.is_empty() {
                tip.link.clone()
            } else {
                mention(&tip.mention)
            },
            text: tip.text.clone(),
        }));
        decor.replace.extend(inline.replace.iter().cloned());
        decor.hide_links.extend(inline.hide_links.iter().cloned());
        decor
            .sticker_links
            .extend(inline.sticker_links.iter().cloned());
        decor.swaps.extend(inline.emoji.iter().map(|swap| Swap {
            emoji: swap.emoji.clone(),
            with: match (&swap.with, swap.replacement()) {
                (Some(text), _) => Some(SwapWith::Text(text.clone())),
                (None, Some(url)) => Some(SwapWith::Picture(url)),
                (None, None) => None,
            },
        }));
    }
    if !any {
        return (0, decor);
    }
    let hidden = slots.hidden(item);
    decor.hide = hidden.row;
    decor.hide_media = hidden.media;
    decor.collapse = hidden.collapse;
    // Showing a placeholder's message changes the row without any
    // decoration changing.
    (hidden.row, hidden.collapse).hash(&mut hasher);
    decor.hide_embeds = hidden.embeds;
    (hasher.finish() | 1, decor)
}

/// What a badge says on hover: its own words when it has some, then whose it is.
fn badge_tip(words: &str, plugin: &str) -> String {
    if words.is_empty() {
        credit_line(plugin)
    } else {
        format!("{words} \u{b7} {}", credit_line(plugin))
    }
}

/// A plugin's small badge, as one of Yapfast's own after a name
/// ([`plugin_tree::badge_face`]), with whose it is on hover.
fn badge_chip<'a>(
    look: crate::look::Look<'a>,
    face: plugin_tree::BadgeFace<'_>,
    tip: String,
) -> Element<'a, Message> {
    tooltip(
        plugin_tree::badge_face(look, face),
        controls::tip(look.theme, tip),
        tooltip::Position::Top,
    )
    .into()
}

/// A badge's pictures, each its own small picture with its words on hover
/// (ShowBadgesInChat's profile badges): a Discord CDN picture from the core's
/// store as an avatar is, any other from what the plugin's manifest lets it
/// show. One that hasn't come (or couldn't) takes no room: it shows when it
/// comes, as BetterDiscord's ShowBadgesInChat shows a person's badges once
/// they loaded, and never as a gap after the name.
fn picture_chips<'a>(
    ctx: Ctx<'a>,
    plugin: &yapfast_core::plugins::ui::PluginName,
    images: &'a [yapfast_plugin_api::message::BadgePicture],
    credit: &str,
) -> Vec<Element<'a, Message>> {
    let theme = ctx.look.theme;
    let side = PICTURE_BADGE;
    images
        .iter()
        .filter_map(|picture| {
            let shown: Element<'a, Message> = match ui::source(&picture.src) {
                Some(source) if source.discord_cdn() => ctx
                    .picture(&picture.src, side as u32, side as u32, false)
                    .map(|handle| {
                        iced::widget::image(handle)
                            .width(side)
                            .height(side)
                            .content_fit(iced::ContentFit::Contain)
                            .into()
                    }),
                Some(_) => ctx
                    .plugin_kept
                    .images
                    .get(&plugin_tree::image_key(&plugin.id, &picture.src))
                    .and_then(Option::as_ref)
                    .map(|handle| {
                        iced::widget::image(handle.clone())
                            .width(side)
                            .height(side)
                            .content_fit(iced::ContentFit::Contain)
                            .into()
                    }),
                None => None,
            }?;
            let tip = if picture.tooltip.is_empty() {
                credit.to_owned()
            } else {
                format!("{} \u{b7} {credit}", picture.tooltip)
            };
            Some(tooltip(shown, controls::tip(theme, tip), tooltip::Position::Top).into())
        })
        .collect()
}

/// A profile badge's side beside a name, as Discord's role icons draw (20).
const PICTURE_BADGE: f32 = 20.0;

/// What plugins badge a person with in the member list (`member.decorate`),
/// each naming its plugin on hover.
pub fn member_badges<'a>(ctx: Ctx<'a>, member: &'a str) -> Vec<Element<'a, Message>> {
    let theme = ctx.look.theme;
    let Some(slots) = ctx.state.plugin_slots.as_deref() else {
        return Vec::new();
    };
    let mut chips = Vec::new();
    for (plugin, badge) in slots.badges(member) {
        let mut made = Vec::new();
        let mut pictures = Vec::new();
        for badge in badge.all() {
            // A badge of pictures alone has no chip of words.
            if !badge.text.is_empty() || !badge.icon.is_empty() || badge.images.is_empty() {
                made.push(badge_chip(
                    ctx.look,
                    plugin_tree::BadgeFace {
                        words: &badge.text,
                        ink: badge.colour.map_or_else(
                            || plugin_tree::tone_colour(theme, badge.tone),
                            style::hex,
                        ),
                        words_ink: badge.text_colour.map(style::hex),
                        look: badge.look,
                        icon: plugin_tree::kit_icon(&badge.icon),
                        small: true,
                    },
                    badge_tip(&badge.tooltip, &plugin.name),
                ));
            }
            pictures.extend(picture_chips(
                ctx,
                plugin,
                &badge.images,
                &credit_line(&plugin.name),
            ));
        }
        // A plugin's icons for one person stand close, as one mark.
        chips.extend(run(made, badge.all().all(|badge| badge.text.is_empty())));
        chips.extend(pictures);
    }
    chips
}

/// How far apart a plugin's icons for one person stand: Vencord's platform
/// indicators sit 2 px apart.
const RUN_GAP: f32 = 2.0;

/// `chips` as they stand: when they are several `icons` alone, as one mark
/// side by side [`RUN_GAP`] apart and centred on the line; else singly, left
/// to the row they go in.
fn run<'a>(chips: Vec<Element<'a, Message>>, icons: bool) -> Vec<Element<'a, Message>> {
    if chips.len() < 2 || !icons {
        return chips;
    }
    vec![
        row(chips)
            .spacing(RUN_GAP)
            .align_y(Alignment::Center)
            .into(),
    ]
}

/// Whether a plugin's side panel (`aside`) shows: one drew there, and no
/// search, thread or room shows beside the conversation, which come first.
pub fn aside_shown(app: &App) -> bool {
    !crate::search::search_shown(app)
        && !crate::thread::aside_shown(app)
        && app
            .client
            .state()
            .plugin_slots
            .as_deref()
            .is_some_and(|slots| slots.drawn(Slot::Aside).next().is_some())
}

/// The side panel a plugin draws beside the conversation (`aside`), as a
/// thread's panel is: a head with its title (the drawing's first row when
/// that is a title or heading, else the plugin's name) and Close, whose
/// tooltip names the plugin, over the drawing, which scrolls. Its widgets'
/// subject is the open conversation.
pub fn aside_panel<'a>(ctx: Ctx<'a>) -> Option<Element<'a, Message>> {
    let (drawn, plugin) = shown(ctx, Slot::Aside).into_iter().next()?;
    let theme = ctx.look.theme;
    let (title, rest) = titled(&drawn.tree, &plugin.name, false);
    let close = format!("Close \u{b7} {}", credit_line(&plugin.name));
    let head = row![
        container(
            crate::elide::elide(title.to_owned())
                .size(theme.header_size(15.0))
                .font(theme.header_font(BOLD))
                .color(theme.text),
        )
        .width(Length::Fill),
        ctx.look
            .icon_button(
                crate::pictures::Icon::X,
                close,
                dismissed(&plugin.id, Slot::Aside)
            )
            .below(),
    ];
    let subject = ctx.state.selected.as_deref().unwrap_or_default();
    let body = scrollable(
        container(plugin_tree::draw_rows(
            ctx.plugin_kept.paint(ctx, plugin, Slot::Aside),
            rest,
            acted(&plugin.id, Slot::Aside, subject),
        ))
        .padding(16)
        .width(Length::Fill),
    )
    .height(Length::Fill);
    // The thread panel's own ground and edge, so a theme and the see-through
    // window colour it as they colour that panel.
    let ground = theme.chat;
    let line = theme.edge;
    Some(
        row![
            container(iced::widget::Space::new())
                .width(1)
                .height(Length::Fill)
                .style(move |_| style::fill(line)),
            container(column![crate::thread::panel_head(ctx, head), body])
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| style::fill(ground)),
        ]
        // The thread panel's width, as the person dragged it or the theme set.
        .width(ctx.aside_width)
        .height(Length::Fill)
        .into(),
    )
}

/// What plugins put on a row of the channel list, or on someone's row under a
/// voice channel (`ui.mark_row`): their badges, drawn as a member's are, each
/// naming its plugin on hover; the words for the row's tooltip, each line
/// naming its plugin; and their buttons, the row's own icon buttons, whose
/// presses reach the plugin from the `channel.rows` slot.
pub struct RowMarks<'a> {
    pub badges: Vec<Element<'a, Message>>,
    pub tip: Option<String>,
    pub buttons: Vec<Element<'a, Message>>,
}

/// [`RowMarks`] for `room`'s row, or for `person`'s under it; empty with no
/// plugin, so a list nobody marks pays one test a row.
pub fn row_marks<'a>(ctx: Ctx<'a>, room: &'a str, person: Option<&'a str>) -> RowMarks<'a> {
    let mut marks = RowMarks {
        badges: Vec::new(),
        tip: None,
        buttons: Vec::new(),
    };
    let Some(slots) = ctx
        .state
        .plugin_slots
        .as_deref()
        .filter(|slots| slots.marks_rows())
    else {
        return marks;
    };
    let theme = ctx.look.theme;
    let mut tips = Vec::new();
    for (plugin, mark) in slots.row_marks(room, person) {
        for badge in mark
            .badges
            .iter()
            .flat_map(yapfast_core::plugins::slots::Badge::all)
        {
            if !badge.text.is_empty() || !badge.icon.is_empty() || badge.images.is_empty() {
                marks.badges.push(badge_chip(
                    ctx.look,
                    plugin_tree::BadgeFace {
                        words: &badge.text,
                        ink: badge.colour.map_or_else(
                            || plugin_tree::tone_colour(theme, badge.tone),
                            style::hex,
                        ),
                        words_ink: badge.text_colour.map(style::hex),
                        look: badge.look,
                        icon: plugin_tree::kit_icon(&badge.icon),
                        small: true,
                    },
                    badge_tip(&badge.tooltip, &plugin.name),
                ));
            }
            marks.badges.extend(picture_chips(
                ctx,
                plugin,
                &badge.images,
                &credit_line(&plugin.name),
            ));
        }
        if !mark.tooltip.is_empty() {
            tips.push(format!("{}\n{}", mark.tooltip, credit_line(&plugin.name)));
        }
        for button in &mark.buttons {
            let icon =
                plugin_tree::kit_icon(&button.icon).unwrap_or(crate::pictures::Icon::Plugins);
            let label = if button.label.is_empty() {
                credit_line(&plugin.name)
            } else {
                format!("{} \u{b7} {}", button.label, credit_line(&plugin.name))
            };
            let input = yapfast_core::plugins::Input::Widget {
                plugin: plugin.id.clone(),
                slot: Slot::ChannelRows,
                id: button.id.clone(),
                // A person's row says whose it is; the room is the subject.
                value: person.unwrap_or_default().to_owned(),
                subject: room.to_owned(),
            };
            marks.buttons.push(
                ctx.look
                    .icon_button(icon, label, Message::Plugin(input))
                    .size(ROW_BUTTON, 16)
                    .into(),
            );
        }
    }
    if !tips.is_empty() {
        marks.tip = Some(tips.join("\n\n"));
    }
    marks
}

/// A row button's side, as the channel row's own Create invite and Open chat.
const ROW_BUTTON: f32 = 24.0;

/// The DMs a list shows in the order plugins give (`ui.mark_row` `order`),
/// lowest first, the rest after them in the order they had.
pub fn order_dms(
    state: &yapfast_core::application::AppState,
    listed: &mut [&yapfast_core::chat::ChatRoom],
) {
    let Some(slots) = state
        .plugin_slots
        .as_deref()
        .filter(|slots| slots.marks_rows())
    else {
        return;
    };
    listed.sort_by_key(|room| slots.row_order(&room.id).map_or((1, 0), |order| (0, order)));
}

/// The name a plugin shows for a room's or a category's row
/// (`ui.mark_row` `name`).
pub fn row_name(state: &yapfast_core::application::AppState, room: &str) -> Option<String> {
    let slots = state.plugin_slots.as_deref()?;
    slots
        .marks_rows()
        .then(|| slots.row_name(room).map(str::to_owned))
        .flatten()
}

/// The words a plugin puts under a DM's name (`ui.mark_row` `line`).
pub fn row_line(state: &yapfast_core::application::AppState, room: &str) -> Option<String> {
    let slots = state.plugin_slots.as_deref()?;
    slots
        .marks_rows()
        .then(|| slots.row_line(room).map(str::to_owned))
        .flatten()
}

/// The colour a plugin draws a row's or a category's name in (`ui.mark_row`
/// `colour`).
pub fn row_colour(state: &yapfast_core::application::AppState, room: &str) -> Option<u32> {
    let slots = state.plugin_slots.as_deref()?;
    slots.marks_rows().then(|| slots.row_colour(room)).flatten()
}

/// Whether a plugin draws a room's row as a muted channel's (`ui.mark_row`
/// `muted`).
pub fn row_muted(state: &yapfast_core::application::AppState, room: &str) -> bool {
    state
        .plugin_slots
        .as_deref()
        .is_some_and(|slots| slots.marks_rows() && slots.row_muted(room))
}

/// The heading a plugin groups a DM's row under on the DM home (`ui.mark_row`
/// `section`), and whether any plugin groups DMs at all.
pub fn row_section(state: &yapfast_core::application::AppState, room: &str) -> Option<String> {
    let slots = state.plugin_slots.as_deref()?;
    slots
        .marks_rows()
        .then(|| slots.row_section(room).map(str::to_owned))
        .flatten()
}

/// The colour a plugin draws a DM section's heading in (`ui.mark_row`
/// `section_colour`).
pub fn section_colour(state: &yapfast_core::application::AppState, section: &str) -> Option<u32> {
    let slots = state.plugin_slots.as_deref()?;
    slots
        .marks_rows()
        .then(|| slots.section_colour(section))
        .flatten()
}

pub fn sections_rows(state: &yapfast_core::application::AppState) -> bool {
    state
        .plugin_slots
        .as_deref()
        .is_some_and(|slots| slots.marks_rows() && slots.sections_rows())
}

/// Whether a plugin keeps a room's row, or someone's under it, out of the
/// channel list.
pub fn row_hidden(
    state: &yapfast_core::application::AppState,
    room: &str,
    person: Option<&str>,
) -> bool {
    state
        .plugin_slots
        .as_deref()
        .is_some_and(|slots| slots.marks_rows() && slots.row_hidden(room, person))
}

/// The badges plugins put on a message's author line, after the name: those
/// a decoration answered for this message (each saying whose on hover), and
/// those a plugin's identity of the author names.
pub fn author_badges<'a>(
    ctx: Ctx<'a>,
    message: &'a yapfast_core::chat::ChatMessage,
) -> Vec<Element<'a, Message>> {
    let theme = ctx.look.theme;
    let mut chips: Vec<Element<'a, Message>> = Vec::new();
    let own = |code: &Option<String>| {
        code.as_deref()
            .and_then(yapfast_plugin_api::text::colour)
            .map(style::hex)
    };
    if let Some(slots) = ctx.state.plugin_slots.as_deref() {
        for decoration in slots.decorations(&message.item) {
            let Some(plugin) = slots.names().get(decoration.plugin) else {
                continue;
            };
            let mut made = Vec::new();
            let mut pictures = Vec::new();
            for badge in &decoration.inline.author {
                let ink = own(&badge.colour).unwrap_or_else(|| {
                    plugin_tree::tone_colour(theme, annotation_tone(&badge.tone))
                });
                let tip = match (badge.tooltip.is_empty(), badge.text.is_empty()) {
                    (false, _) => format!("{} \u{b7} {}", badge.tooltip, credit_line(&plugin.name)),
                    // An icon alone has no words: its tooltip names the plugin.
                    (true, _) => credit_line(&plugin.name),
                };
                let look = yapfast_plugin_api::message::BadgeLook::named(
                    &badge.look,
                    &badge.tone,
                    badge.colour.is_some(),
                )
                .unwrap_or_default();
                if !badge.text.is_empty() || !badge.icon.is_empty() || badge.images.is_empty() {
                    made.push(badge_chip(
                        ctx.look,
                        plugin_tree::BadgeFace {
                            words: &badge.text,
                            ink,
                            words_ink: own(&badge.text_colour),
                            look,
                            icon: plugin_tree::kit_icon(&badge.icon),
                            small: false,
                        },
                        tip,
                    ));
                }
                pictures.extend(picture_chips(
                    ctx,
                    plugin,
                    &badge.images,
                    &credit_line(&plugin.name),
                ));
            }
            let icons = decoration
                .inline
                .author
                .iter()
                .all(|badge| badge.text.is_empty());
            chips.extend(run(made, icons));
            chips.extend(pictures);
        }
    }
    let server = ctx
        .state
        .selected
        .as_deref()
        .and_then(yapfast_core::discord::parse_room)
        .map(|(guild, _)| guild)
        .filter(|guild| *guild != yapfast_core::discord::DM_GUILD);
    if let (Some(plugins), Some(person)) = (
        ctx.state.plugins.as_ref(),
        yapfast_core::discord::sender_user(&message.sender),
    ) && let Some(identity) = plugins.identity_of(person, server)
        && identity.applies(
            yapfast_plugin_api::identity::IdentityField::Rest,
            yapfast_plugin_api::identity::IdentityPlace::Message,
        )
    {
        for badge in identity.badges.iter().take(3) {
            chips.push(badge_chip(
                ctx.look,
                plugin_tree::BadgeFace {
                    words: badge,
                    ink: theme.accent,
                    words_ink: None,
                    look: yapfast_plugin_api::message::BadgeLook::Solid,
                    icon: None,
                    small: false,
                },
                "A plugin's badge".to_owned(),
            ));
        }
    }
    chips
}

/// What plugins add under a message's text: each one's line and its drawing,
/// as the message's own accessories are, on no ground of their own; a
/// pointer resting on one names its plugin. With `plugin_credits` on, each
/// plugin's part has one small line over it naming the plugin ([`credit`]),
/// and words it styled a line saying so. Nothing here reaches the author's
/// line, the time or a badge: those are drawn above the text, and this is
/// drawn below it.
pub fn under_message<'a>(
    ctx: Ctx<'a>,
    slots: &'a Slots,
    item: &'a str,
) -> Option<Element<'a, Message>> {
    let theme = ctx.look.theme;
    let mut shown = column![].spacing(6).width(Length::Fill);
    let mut any = false;
    for decoration in slots.decorations(item) {
        let Some(plugin) = slots.names().get(decoration.plugin) else {
            continue;
        };
        let inline = &decoration.inline;
        if inline.annotation.is_none() && decoration.tree.is_none() {
            if !inline.marks.is_empty() && ctx.layout.plugin_credits {
                // Styled words alone: the credit is the whole of it.
                shown = shown.push(credited(
                    theme,
                    plugin,
                    format!("Styled by {}", plugin.name),
                ));
                any = true;
            }
            continue;
        }
        // With the credits on, a line over the plugin's part names it, so a
        // translation reads as the plugin's and never as more of what the
        // author wrote; off, the part says so on hover.
        let mut part = column![].spacing(3);
        if ctx.layout.plugin_credits {
            part = part.push(credit(theme, plugin));
        }
        if let Some(annotation) = &inline.annotation {
            let tone = annotation
                .colour
                .as_deref()
                .and_then(yapfast_plugin_api::text::colour)
                .map_or_else(
                    || plugin_tree::tone_colour(theme, annotation_tone(&annotation.tone)),
                    |colour| plugin_tree::readable(theme, style::hex(colour)),
                );
            part = part.push(
                text(annotation.text.clone())
                    .size(13)
                    .color(tone)
                    .width(Length::Fill),
            );
        }
        if let Some(tree) = &decoration.tree {
            part = part.push(
                container(decoration_drawing(ctx, plugin, tree, item))
                    .width(Length::Fill)
                    .clip(true),
            );
        }
        shown = shown.push(if ctx.layout.plugin_credits {
            part.into()
        } else {
            named_on_rest(theme, plugin, part.into())
        });
        any = true;
    }
    any.then(|| container(shown).padding(Padding::ZERO.top(4)).into())
}

/// A plugin's drawing under a message: its framed rows each Yapfast's embed
/// card (`message::card_frame`, the bar in the row's `colour`), the rest
/// as they are, in order.
fn decoration_drawing<'a>(
    ctx: Ctx<'a>,
    plugin: &'a PluginName,
    tree: &'a Tree,
    item: &'a str,
) -> Element<'a, Message> {
    let paint = ctx.plugin_kept.paint(ctx, plugin, Slot::Message);
    // A drawing with no card of its own that reads as one (a title, or a
    // picture) is one embed card, as a link's preview is; words and buttons
    // alone are a line under the message, as its own accessories are.
    if !tree.rows.iter().any(|row| row.framed) && reads_as_card(tree) {
        return crate::message::card_frame(
            ctx,
            plugin_tree::draw(paint, tree, acted(&plugin.id, Slot::Message, item)),
            None,
        );
    }
    let mut drawing = column![].spacing(6).width(Length::Fill);
    let mut plain = 0;
    for (at, row) in tree.rows.iter().enumerate() {
        if !row.framed {
            continue;
        }
        if plain < at {
            drawing = drawing.push(plugin_tree::draw_rows(
                paint,
                &tree.rows[plain..at],
                acted(&plugin.id, Slot::Message, item),
            ));
        }
        let colour = yapfast_plugin_api::text::colour(&row.colour);
        drawing = drawing.push(crate::message::card_frame(
            ctx,
            plugin_tree::draw_row(paint, row, acted(&plugin.id, Slot::Message, item)),
            colour,
        ));
        plain = at + 1;
    }
    if plain < tree.rows.len() {
        drawing = drawing.push(plugin_tree::draw_rows(
            paint,
            &tree.rows[plain..],
            acted(&plugin.id, Slot::Message, item),
        ));
    }
    drawing.into()
}

/// Whether a drawing under a message is a card's content: it has a title
/// or a heading, or a picture (an image, a tile, a list row's).
fn reads_as_card(tree: &Tree) -> bool {
    tree.cells().into_iter().any(|cell| match cell.kind {
        Kind::Title | Kind::Heading | Kind::Image | Kind::Tile => true,
        Kind::Item => !cell.src.is_empty(),
        _ => false,
    })
}

/// What the plugin that replaces a built-in part (`ui.parts.replace`) draws in
/// its place, named in a tooltip, or with `plugin_credits` on and room for
/// it (`line`), by a small line over it; `None` while it hasn't drawn, and Yapfast's own
/// part shows.
pub fn replaced<'a>(
    ctx: Ctx<'a>,
    slot: Slot,
    subject: &'a str,
    line: bool,
) -> Option<Element<'a, Message>> {
    let part = slot.replaces()?;
    let overrides = ctx.plugins_ui?;
    let (_, owner) = overrides.replaced.iter().find(|(each, _)| *each == part)?;
    let owner = overrides.plugins.get(*owner)?;
    let (drawn, plugin) = shown(ctx, slot)
        .into_iter()
        .find(|(_, plugin)| plugin.id == owner.id)?;
    let body = draw(ctx, drawn, plugin, subject);
    let theme = ctx.look.theme;
    Some(if line && ctx.layout.plugin_credits {
        column![credit(theme, plugin), body].spacing(4).into()
    } else if line {
        named_on_rest(theme, plugin, body)
    } else {
        tooltip(
            body,
            controls::tip(theme, format!("Drawn by the {}", credit_line(&plugin.name))),
            tooltip::Position::Top,
        )
        .into()
    })
}

/// How a plugin's part is credited: one small line, `Translator plugin`, with
/// the plugin's id in a tooltip. The word "plugin" is what keeps it from
/// passing for Yapfast's own; the id tells two plugins of one name apart.
pub fn credit<'a>(theme: &'a Theme, plugin: &PluginName) -> Element<'a, Message> {
    credited(theme, plugin, credit_line(&plugin.name))
}

/// [`credit`]'s words: the name, and "plugin" after it unless the name says
/// so already.
pub(crate) fn credit_line(name: &str) -> String {
    if name.to_lowercase().ends_with("plugin") {
        name.to_owned()
    } else {
        format!("{name} plugin")
    }
}

/// `words` in the credit's look, with the plugin's id in a tooltip.
fn credited<'a>(theme: &'a Theme, plugin: &PluginName, words: String) -> Element<'a, Message> {
    tooltip(
        text(words).size(11).font(BOLD).color(theme.muted),
        controls::tip(theme, format!("Plugin {}", plugin.id)),
        tooltip::Position::Top,
    )
    .into()
}

/// `body` with the plugin's credit line over it when `plugin_credits` is on.
fn credited_over<'a>(
    ctx: Ctx<'a>,
    plugin: &PluginName,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    if ctx.layout.plugin_credits {
        column![credit(ctx.look.theme, plugin), body]
            .spacing(4)
            .into()
    } else {
        body
    }
}

/// How long the pointer rests on a plugin's part under a message before it
/// is named: long enough that passing over a message names nothing.
const NAMED_AFTER: std::time::Duration = std::time::Duration::from_millis(700);

/// `part`, its plugin named in a tooltip once the pointer rests on it.
fn named_on_rest<'a>(
    theme: &'a Theme,
    plugin: &PluginName,
    part: Element<'a, Message>,
) -> Element<'a, Message> {
    tooltip(
        part,
        controls::tip(theme, format!("From the {}", credit_line(&plugin.name))),
        tooltip::Position::Top,
    )
    .gap(4)
    .delay(NAMED_AFTER)
    .into()
}

/// An annotation's tone as the widget tree's tones name it; the API checked it
/// is one of the five, and an unknown one draws muted.
fn annotation_tone(tone: &str) -> yapfast_core::plugins::ui::Tone {
    use yapfast_core::plugins::ui::Tone;
    match tone {
        "normal" => Tone::Normal,
        "accent" => Tone::Accent,
        "success" => Tone::Success,
        "warning" => Tone::Warning,
        "danger" => Tone::Danger,
        "status_online" => Tone::StatusOnline,
        "status_idle" => Tone::StatusIdle,
        "status_dnd" => Tone::StatusDnd,
        _ => Tone::Muted,
    }
}

/// What plugins add to a person's card, under their own details. A drawing
/// of pictures alone (images, icons) is a row of badges, each 20 px in
/// Discord's badge pill as the person's own badges are, its tooltip its words
/// and its plugin; anything else is drawn as it is, its plugin named on hover.
pub fn badges<'a>(
    ctx: Ctx<'a>,
    person: &'a str,
    inks: &crate::profile::look::Inks,
    in_row: bool,
) -> Option<Element<'a, Message>> {
    let ctx = on_card(ctx, inks);
    let theme = ctx.look.theme;
    let mut cards = column![].spacing(4).width(Length::Fill);
    let mut any = false;
    for (drawn, plugin) in shown_for(ctx, Slot::ProfileBadges, person) {
        if let Some(faces) = badge_pictures(ctx, drawn, plugin) {
            // With the person's own badges showing, these are in their row.
            if !in_row {
                any = true;
                cards = cards.push(crate::profile::body::badge_pill(
                    faces
                        .into_iter()
                        .fold(row![].spacing(2), |pill, face| pill.push(face))
                        .align_y(Alignment::Center),
                ));
            }
            continue;
        }
        any = true;
        let drawing = credited_over(ctx, plugin, draw(ctx, drawn, plugin, person));
        cards = cards.push(if ctx.layout.plugin_credits {
            drawing
        } else {
            named_on_rest(theme, plugin, drawing)
        });
    }
    any.then(|| cards.into())
}

/// The picture badges plugins draw for a person, to stand in the row of
/// the person's own: each 20 px with its words and plugin on hover.
pub fn badge_faces<'a>(ctx: Ctx<'a>, person: &'a str) -> Vec<Element<'a, Message>> {
    shown_for(ctx, Slot::ProfileBadges, person)
        .into_iter()
        .filter_map(|(drawn, plugin)| badge_pictures(ctx, drawn, plugin))
        .flatten()
        .collect()
}

/// A drawing of pictures alone as badge faces, or `None` for any other.
fn badge_pictures<'a>(
    ctx: Ctx<'a>,
    drawn: &'a Drawn,
    plugin: &'a PluginName,
) -> Option<Vec<Element<'a, Message>>> {
    let cells: Vec<&Cell> = drawn.tree.rows.iter().flat_map(|row| &row.cells).collect();
    let picture = |cell: &&Cell| {
        matches!(cell.kind, Kind::Image | Kind::Icon)
            && (!cell.src.is_empty() || plugin_tree::kit_icon(&cell.icon).is_some())
    };
    if cells.is_empty() || !cells.iter().all(picture) {
        return None;
    }
    let theme = ctx.look.theme;
    let paint = ctx.plugin_kept.paint(ctx, plugin, Slot::ProfileBadges);
    let mut faces = Vec::new();
    for cell in cells.into_iter().take(12) {
        let face = plugin_tree::badge_picture(paint, cell, 20.0);
        let said = if cell.tooltip.is_empty() {
            cell.text.as_str()
        } else {
            cell.tooltip.as_str()
        };
        let tip = if said.is_empty() {
            credit_line(&plugin.name)
        } else {
            format!("{said} \u{b7} {}", credit_line(&plugin.name))
        };
        faces.push(
            tooltip(face, controls::tip(theme, tip), tooltip::Position::Top)
                .gap(6)
                .into(),
        );
    }
    Some(faces)
}

/// `ctx` painting on a profile card in `inks`: on a person's own colours
/// the card has its own inks, light or dark whatever the theme, and a
/// plugin's drawing takes them as the card's own words do, so it never
/// draws the theme's dark ink on a dark card.
fn on_card<'a>(ctx: Ctx<'a>, inks: &crate::profile::look::Inks) -> Ctx<'a> {
    let theme = ctx.plugin_kept.card(ctx.look.theme, inks);
    Ctx {
        look: crate::look::Look { theme, ..ctx.look },
        ..ctx
    }
}

/// The sections plugins add to a person's card and full profile, each one
/// of the card's own sections (`profile::body::section_box`, as Member Since
/// and Roles): its title, as written, in the card's ink (a theme's section
/// frame round it), over its drawing. The title is the drawing's first row
/// when that is a title, a heading or a caption alone, else the plugin's
/// name.
pub fn profile_sections<'a>(
    ctx: Ctx<'a>,
    person: &'a str,
    inks: &crate::profile::look::Inks,
) -> Vec<Element<'a, Message>> {
    let ctx = on_card(ctx, inks);
    let theme = ctx.look.theme;
    shown_for(ctx, Slot::ProfileSection, person)
        .into_iter()
        .map(|(drawn, plugin)| {
            let (title, rest) = titled(&drawn.tree, &plugin.name, true);
            let body = container(plugin_tree::draw_rows(
                ctx.plugin_kept.paint(ctx, plugin, Slot::ProfileSection),
                rest,
                acted(&plugin.id, Slot::ProfileSection, person),
            ))
            .width(Length::Fill)
            .clip(true);
            crate::profile::body::section_box(theme, title, body.into(), inks.ink, true)
        })
        .collect()
}

/// The sections plugins add to the friends list's Add Friend page
/// (`friends.add`), under the username's box as Discord's own sections there
/// are: a line over each, its title (the drawing's first row when that is a
/// title, a heading or a caption alone, else the plugin's name) in the page's
/// heading ink, over its drawing. Their widgets' subject is empty.
pub fn friends_add_sections<'a>(ctx: Ctx<'a>) -> Vec<Element<'a, Message>> {
    let theme = ctx.look.theme;
    shown(ctx, Slot::FriendsAdd)
        .into_iter()
        .map(|(drawn, plugin)| {
            let (title, rest) = titled(&drawn.tree, &plugin.name, true);
            let line = theme.line;
            column![
                container(iced::widget::Space::new())
                    .width(Length::Fill)
                    .height(1)
                    .style(move |_| style::fill(line)),
                container(text(title.to_owned()).size(16).font(BOLD).color(theme.text))
                    .height(20)
                    .align_y(Alignment::Center),
                container(plugin_tree::draw_rows(
                    ctx.plugin_kept.paint(ctx, plugin, Slot::FriendsAdd),
                    rest,
                    acted(&plugin.id, Slot::FriendsAdd, ""),
                ))
                .width(Length::Fill),
            ]
            .spacing(16)
            .into()
        })
        .collect()
}

/// A drawing's first row when it is the dialog's whole heading: titles and
/// headings, with pictures or icons among them (a role's icon before its
/// name, a name in its colour), and nothing to press or type in. A lone
/// title is [`titled`]'s.
fn heading_row(tree: &Tree) -> Option<(&ui::Row, &[ui::Row])> {
    let (first, rest) = tree.rows.split_first()?;
    let words = |cell: &ui::Cell| matches!(cell.kind, Kind::Title | Kind::Heading);
    let fits = first.cells.iter().all(|cell| {
        words(cell) || (matches!(cell.kind, Kind::Icon | Kind::Image) && !cell.pressable())
    });
    (first.cells.len() > 1 && fits && first.cells.iter().any(words)).then_some((first, rest))
}

/// A drawing's title and the rows under it: its first row when that is a
/// title or a heading alone (a caption too, with `captions`), else `name`
/// over all of its rows.
fn titled<'a>(tree: &'a Tree, name: &'a str, captions: bool) -> (&'a str, &'a [ui::Row]) {
    match tree.rows.split_first() {
        Some((first, rest))
            if first.cells.len() == 1
                && (matches!(first.cells[0].kind, Kind::Title | Kind::Heading)
                    || (captions && first.cells[0].kind == Kind::Caption)) =>
        {
            (first.cells[0].text.as_str(), rest)
        }
        _ => (name, tree.rows.as_slice()),
    }
}

/// What plugins show over the account, always, in or out of a call
/// (`account.panel`), the subject the open conversation: each plugin's tree
/// 12 px in with a line under it, as the players Vencord puts there are
/// drawn, and its plugin named in a tooltip beside it (to the right, clear
/// of its own buttons' tooltips), so it never passes for Yapfast's own.
pub fn account_panel<'a>(ctx: Ctx<'a>, subject: &'a str) -> Option<Element<'a, Message>> {
    let theme = ctx.look.theme;
    let mut panels = column![].width(Length::Fill);
    let mut any = false;
    // On the voice panel's ground, as the panel over the account is.
    let ground = theme.panel;
    for (drawn, plugin) in shown(ctx, Slot::AccountPanel) {
        let body = container(draw(ctx, drawn, plugin, subject))
            .padding(12)
            .width(Length::Fill)
            .clip(true)
            .style(move |_| style::fill(ground));
        panels = panels.push(match credit_tip(ctx, plugin) {
            Some(credit) => tooltip(body, controls::tip(theme, credit), tooltip::Position::Right)
                .gap(8)
                .into(),
            None => Element::from(body),
        });
        panels = panels.push(crate::form::rule(theme));
        any = true;
    }
    any.then(|| panels.into())
}

/// The tabs plugins add to the emoji and sticker picker: each plugin's name
/// as a tab, and the chosen one's drawing.
pub fn picker_tabs(ctx: Ctx<'_>) -> Vec<&PluginName> {
    shown(ctx, Slot::PickerTab)
        .into_iter()
        .map(|(_, plugin)| plugin)
        .collect()
}

/// The chosen plugin's tab in the picker, about the open conversation.
pub fn picker_tab<'a>(
    ctx: Ctx<'a>,
    plugin: &str,
    subject: &'a str,
) -> Option<Element<'a, Message>> {
    let (drawn, name) = shown(ctx, Slot::PickerTab)
        .into_iter()
        .find(|(_, name)| name.id == plugin)?;
    // As the picker's own tabs: its drawing from the panel's edge, the
    // plugin named by its tab's tooltip (or a line over it, with the
    // credits on).
    Some(
        column![credited_over(
            ctx,
            name,
            scrollable(draw(ctx, drawn, name, subject))
                .height(Length::Fill)
                .into(),
        )]
        .padding(12)
        .height(Length::Fill)
        .into(),
    )
}

/// A tooltip's plugin credit, `from`'s line, only with the credits on
/// (`plugin_credits`, off by default): a plugin's own tooltips say what they
/// say and no more until then.
pub fn credit_tip(ctx: Ctx<'_>, plugin: &PluginName) -> Option<String> {
    ctx.layout.plugin_credits.then(|| from(plugin))
}

/// How a plugin's drawing is labelled: its name and id.
pub fn from(plugin: &PluginName) -> String {
    format!("{} \u{b7} plugin {}", plugin.name, plugin.id)
}

/// The strip over the conversation while a plugin sends as an agent, without a
/// keystroke: its name, that it is sending as you, and Stop, which takes
/// `messages.send.agent` back. It shows for two minutes after the last send.
pub fn agent_strip<'a>(cx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let shown = cx.state.plugin_agent.as_ref()?;
    if !shown.recent(yapfast_core::clock::now_ms()) {
        return None;
    }
    let theme = cx.look.theme;
    let danger = theme.danger;
    let stop = Message::PluginStopAgent(shown.plugin.clone());
    Some(
        container(
            row![
                text(format!(
                    "{} is sending messages for you, without you pressing a key",
                    shown.name
                ))
                .size(13)
                .font(BOLD)
                .color(theme.text)
                .width(Length::Fill),
                controls::action(theme, "Stop", ActionKind::Danger, Some(stop)).small(),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .width(Length::Fill)
        .style(move |_| {
            iced::widget::container::Style::default()
                .background(iced::Color { a: 0.16, ..danger })
                .border(iced::Border {
                    color: danger,
                    width: 1.0,
                    radius: 0.0.into(),
                })
        })
        .into(),
    )
}

/// The bar at the top of the window while a plugin records the microphone:
/// a red dot, whose recording it is, how long it has run, and Stop. It is
/// Yapfast's own, drawn over everything a plugin draws, and no part a plugin
/// can hide or replace.
pub fn recording_bar<'a>(cx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let shown = cx.state.plugin_recording.as_ref()?;
    let theme = cx.look.theme;
    let danger = theme.danger;
    let seconds = yapfast_core::clock::now_ms().saturating_sub(shown.since_ms) / 1000;
    let on = iced::Color::WHITE;
    let bar = container(
        row![
            text("●").size(13).color(on),
            text(format!("{} is recording your microphone", shown.by))
                .size(13)
                .font(BOLD)
                .color(on),
            text(format!("{}:{:02}", seconds / 60, seconds % 60))
                .size(13)
                .font(MEDIUM)
                .color(on),
            iced::widget::button(text("Stop").size(12).font(BOLD).color(danger))
                .on_press(Message::PluginStopRecording)
                .padding([3, 10])
                .style(move |_, _| iced::widget::button::Style {
                    background: Some(on.into()),
                    border: iced::Border {
                        radius: 10.0.into(),
                        ..iced::Border::default()
                    },
                    ..iced::widget::button::Style::default()
                }),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([5, 8])
    .style(move |_| {
        iced::widget::container::Style::default()
            .background(danger)
            .border(iced::Border {
                radius: 16.0.into(),
                ..iced::Border::default()
            })
    });
    Some(
        container(bar)
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .padding(iced::Padding {
                top: 10.0,
                ..iced::Padding::ZERO
            })
            .into(),
    )
}

/// The line over the conversation while a plugin's sound plays: whose it is,
/// so a sound from nowhere always has a name.
pub fn playing_strip<'a>(cx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let shown = cx.state.plugin_playing.as_ref()?;
    if !shown.recent(yapfast_core::clock::now_ms()) {
        return None;
    }
    let theme = cx.look.theme;
    let ground = theme.raised;
    Some(
        container(
            row![
                cx.look
                    .glyph(crate::pictures::Icon::Volume, 14, theme.secondary),
                text(format!("The {} plugin is playing a sound", shown.name))
                    .size(12)
                    .font(MEDIUM)
                    .color(theme.secondary),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([4, 12])
        .width(Length::Fill)
        .style(move |_| iced::widget::container::Style::default().background(ground))
        .into(),
    )
}

/// The line under a message a plugin sent, which the person didn't type.
pub fn sent_by<'a>(theme: &'a Theme, name: &str) -> Element<'a, Message> {
    text(format!("Sent by {name}, a plugin, not typed by you"))
        .size(11)
        .font(BOLD)
        .color(plugin_tree::tone_colour(
            theme,
            yapfast_core::plugins::ui::Tone::Warning,
        ))
        .into()
}

/// What plugins put on one of their own rail buttons (`ui.mark_place`
/// `rail_item`): its label, its icon, the first badge's words as the pill at
/// its corner, its unread dot and lines for its tooltip.
#[derive(Default)]
pub struct RailItemMark<'a> {
    pub name: Option<&'a str>,
    pub icon: Option<&'a str>,
    pub badge: &'a str,
    pub unread: bool,
    pub tip: String,
    /// Taken off the rail until the plugin shows it again.
    pub hidden: bool,
}

/// The mark the plugin that owns a rail button put on it.
pub fn rail_item_mark<'a>(
    state: &'a yapfast_core::application::AppState,
    owner: &str,
    action: &str,
) -> RailItemMark<'a> {
    use yapfast_core::plugins::places::PlaceKind;
    let mut marked = RailItemMark::default();
    let Some(slots) = state.plugin_slots.as_deref() else {
        return marked;
    };
    if !slots.marks_places(PlaceKind::RailItem) {
        return marked;
    }
    if let Some((_, mark)) = slots
        .place_marks(PlaceKind::RailItem, action)
        .find(|(plugin, _)| plugin.id == owner)
    {
        marked.name = mark.name.as_deref();
        marked.icon = mark.icon.as_deref();
        marked.badge = mark.badges.first().map_or("", |badge| badge.text.as_str());
        marked.unread = mark.unread.unwrap_or(false);
        marked.tip.clone_from(&mark.tooltip);
        marked.hidden = mark.hidden;
    }
    marked
}

/// Puts what plugins marked the rail's servers and folders with on its rows
/// (`ui.mark_place`): a name, a picture, the unread dot, a folder's colour and
/// the first badge's words as the pill at the corner, the first plugin to say
/// each winning; and takes out what they hide, a folder with its servers, but
/// never the server on screen or the one the call is in.
pub fn mark_rail(
    state: &yapfast_core::application::AppState,
    items: &mut Vec<crate::rail::RailItem>,
) {
    use crate::rail::Kind as RailKind;
    use yapfast_core::plugins::places::PlaceKind;
    let Some(slots) = state.plugin_slots.as_deref() else {
        return;
    };
    if !slots.marks_places(PlaceKind::Server) && !slots.marks_places(PlaceKind::Folder) {
        return;
    }
    let mut hidden_folder = false;
    let mut folder_tint: Option<u32> = None;
    items.retain_mut(|item| {
        let kind = match item.kind {
            RailKind::Server => {
                hidden_folder = false;
                folder_tint = None;
                PlaceKind::Server
            }
            RailKind::Nested { .. } => PlaceKind::Server,
            RailKind::Folder { .. } => {
                hidden_folder = false;
                folder_tint = None;
                PlaceKind::Folder
            }
            _ => return true,
        };
        let (mut hidden, mut named, mut pictured, mut dotted, mut tinted, mut badged) =
            (false, false, false, false, false, false);
        for (_, mark) in slots.place_marks(kind, &item.id) {
            hidden |= mark.hidden;
            if !named && let Some(name) = &mark.name {
                item.name.clone_from(name);
                named = true;
            }
            if !pictured
                && let Some(icon) = mark
                    .icon
                    .as_deref()
                    .filter(|icon| icon.starts_with("https://"))
            {
                item.icon = Some(icon.to_owned());
                pictured = true;
            }
            if !dotted && let Some(unread) = mark.unread {
                item.unread = unread;
                dotted = true;
            }
            if !badged && let Some(badge) = mark.badges.first() {
                item.badge.clone_from(&badge.text);
                // Its own words, not a count of mentions of any kind.
                item.badge_kind = Default::default();
                badged = true;
            }
            if !tinted && let Some(colour) = mark.colour {
                tinted = true;
                match &mut item.kind {
                    RailKind::Folder { tint, .. } => {
                        *tint = colour;
                        folder_tint = Some(colour);
                    }
                    RailKind::Nested { tint, .. } => *tint = colour,
                    _ => {}
                }
            }
        }
        if let (RailKind::Nested { tint, .. }, Some(colour), false) =
            (&mut item.kind, folder_tint, tinted)
        {
            *tint = colour;
        }
        let kept = item.selected || item.call;
        match item.kind {
            RailKind::Folder { .. } => {
                hidden_folder = hidden && !kept;
                !hidden_folder
            }
            RailKind::Nested { .. } if hidden_folder => kept,
            _ => !hidden || kept,
        }
    });
}

/// The DM home with what plugins marked it with: a kit icon in place of the
/// logo, the first badge's words, the unread dot, and tooltip lines.
pub fn mark_home(state: &yapfast_core::application::AppState, home: &mut crate::rail::Home) {
    use yapfast_core::plugins::places::PlaceKind;
    let Some(slots) = state.plugin_slots.as_deref() else {
        return;
    };
    if !slots.marks_places(PlaceKind::Home) {
        return;
    }
    let mut lines = Vec::new();
    let (mut iconed, mut dotted, mut badged) = (false, false, false);
    for (_, mark) in slots.place_marks(PlaceKind::Home, "") {
        if !iconed
            && let Some(icon) = mark
                .icon
                .as_deref()
                .filter(|icon| !icon.starts_with("https://"))
        {
            icon.clone_into(&mut home.icon);
            iconed = true;
        }
        if !dotted && let Some(unread) = mark.unread {
            home.unread = unread;
            dotted = true;
        }
        if !badged && let Some(badge) = mark.badges.first() {
            home.badge.clone_from(&badge.text);
            badged = true;
        }
        if !mark.tooltip.is_empty() {
            lines.push(mark.tooltip.as_str());
        }
    }
    home.tip = lines.join("\n");
}

/// A rail tile's tooltip with the lines plugins added under its name.
pub fn rail_tip<'a>(
    state: &yapfast_core::application::AppState,
    item: &crate::rail::RailItem,
    name: std::borrow::Cow<'a, str>,
) -> std::borrow::Cow<'a, str> {
    use yapfast_core::plugins::places::PlaceKind;
    let Some(slots) = state.plugin_slots.as_deref() else {
        return name;
    };
    let kind = match item.kind {
        crate::rail::Kind::Server | crate::rail::Kind::Nested { .. } => PlaceKind::Server,
        crate::rail::Kind::Folder { .. } => PlaceKind::Folder,
        _ => return name,
    };
    if !slots.marks_places(kind) {
        return name;
    }
    let lines: Vec<&str> = slots
        .place_marks(kind, &item.id)
        .map(|(_, mark)| mark.tooltip.as_str())
        .filter(|tip| !tip.is_empty())
        .collect();
    if lines.is_empty() {
        name
    } else {
        std::borrow::Cow::Owned(format!("{name}\n{}", lines.join("\n")))
    }
}

/// The custom emoji sets the picker and the `:` suggestions offer, as
/// plugins asked (`ui.picker_options`): the servers they hide left out, and,
/// for the suggestions, only Unicode's or the open server's.
pub fn filter_emoji(
    state: &yapfast_core::application::AppState,
    sets: &mut Vec<yapfast_core::chat::EmojiSet>,
    suggesting: bool,
) {
    use yapfast_core::plugins::prefs::Suggest;
    let Some(slots) = state.plugin_slots.as_deref() else {
        return;
    };
    let options = slots.picker_options();
    if options == yapfast_core::plugins::prefs::PickerOptions::default() {
        return;
    }
    let hidden = |id: &str| {
        options.hide_servers.iter().any(|server| {
            server == id
                || yapfast_core::discord::parse_server(server) == Some(id)
                || yapfast_core::discord::parse_server(id) == Some(server.as_str())
        })
    };
    sets.retain(|set| !hidden(&set.id));
    if options.hide_unavailable == Some(true) {
        for set in sets.iter_mut() {
            set.emoji.retain(|emoji| emoji.usable);
        }
        sets.retain(|set| !set.emoji.is_empty());
    }
    if suggesting {
        match options.suggest {
            Some(Suggest::Unicode) => sets.clear(),
            Some(Suggest::Here) => {
                let here = match &state.navigation {
                    yapfast_core::application::Navigation::Server(server) => Some(server.as_str()),
                    _ => None,
                };
                sets.retain(|set| Some(set.id.as_str()) == here);
            }
            Some(Suggest::All) | None => {}
        }
    }
}

/// The `:` suggestions with what plugins asked: the account's favourites
/// first, and each plugin's own suggestions for `query` after Yapfast's, as
/// (name, what choosing it writes, its line).
pub fn plugin_suggestions(
    state: &yapfast_core::application::AppState,
    query: &str,
    found: &mut Vec<yapfast_core::emoji::Found>,
    pictures: &mut Vec<Option<String>>,
) -> Vec<Option<(String, String)>> {
    let mut inserts: Vec<Option<(String, String)>> = vec![None; found.len()];
    let Some(slots) = state.plugin_slots.as_deref() else {
        return inserts;
    };
    if slots.picker_options().favourites_first == Some(true) {
        let custom = std::collections::HashMap::new();
        let favourites: Vec<String> =
            yapfast_core::emoji::discord_keys(&state.discord_emojis.favorites, &custom)
                .into_iter()
                .map(|(key, _)| key)
                .collect();
        // Custom favourites are named by their id; a found custom key ends
        // in it.
        let favourite = |key: &str| {
            favourites.iter().any(|known| known == key)
                || key.rsplit_once(':').is_some_and(|(_, id)| {
                    state.discord_emojis.favorites.iter().any(|name| name == id)
                })
        };
        let mut rows: Vec<_> = std::mem::take(found)
            .into_iter()
            .zip(std::mem::take(pictures))
            .collect();
        rows.sort_by_key(|(found, _)| !favourite(&found.key));
        for (one, picture) in rows {
            found.push(one);
            pictures.push(picture);
        }
    }
    let query = query.to_lowercase();
    let mut theirs: Vec<(u8, &yapfast_core::plugins::prefs::Suggestion)> = slots
        .plugin_suggestions()
        .filter_map(|(_, suggestion)| {
            let name = suggestion.name.to_lowercase();
            if name.starts_with(&query) {
                Some((0, suggestion))
            } else {
                name.contains(&query).then_some((1, suggestion))
            }
        })
        .collect();
    theirs.sort_by_key(|(rank, _)| *rank);
    for (_, suggestion) in theirs.into_iter().take(10) {
        found.push(yapfast_core::emoji::Found {
            key: String::new(),
            name: format!(":{}:", suggestion.name),
        });
        pictures.push(None);
        inserts.push(Some((suggestion.insert.clone(), suggestion.detail.clone())));
    }
    inserts
}

/// What plugins put on a friend's row (`ui.mark_place` `friend`): a name
/// in place of theirs, badges after it and lines on hover.
pub struct FriendMark<'a> {
    pub name: Option<&'a str>,
    pub badges: Vec<Element<'a, Message>>,
    pub tip: String,
}

/// The marks on one friend's row.
pub fn friend_mark<'a>(ctx: Ctx<'a>, person: &str) -> FriendMark<'a> {
    use yapfast_core::plugins::places::PlaceKind;
    let mut marked = FriendMark {
        name: None,
        badges: Vec::new(),
        tip: String::new(),
    };
    let Some(slots) = ctx.state.plugin_slots.as_deref() else {
        return marked;
    };
    if !slots.marks_places(PlaceKind::Friend) {
        return marked;
    }
    let theme = ctx.look.theme;
    let mut lines = Vec::new();
    for (plugin, mark) in slots.place_marks(PlaceKind::Friend, person) {
        if marked.name.is_none() {
            marked.name = mark.name.as_deref();
        }
        if !mark.tooltip.is_empty() {
            lines.push(mark.tooltip.as_str());
        }
        for badge in mark
            .badges
            .iter()
            .flat_map(yapfast_core::plugins::slots::Badge::all)
        {
            marked.badges.push(badge_chip(
                ctx.look,
                plugin_tree::BadgeFace {
                    words: &badge.text,
                    ink: badge
                        .colour
                        .map_or_else(|| plugin_tree::tone_colour(theme, badge.tone), style::hex),
                    words_ink: badge.text_colour.map(style::hex),
                    look: badge.look,
                    icon: plugin_tree::kit_icon(&badge.icon),
                    small: true,
                },
                badge_tip(&badge.tooltip, &plugin.name),
            ));
        }
    }
    marked.tip = lines.join("\n");
    marked
}

/// The friends a list shows, less those plugins hide, in the order plugins
/// give, the rest after them in Yapfast's.
pub fn order_friends(
    state: &yapfast_core::application::AppState,
    shown: &mut Vec<&yapfast_core::chat::Friend>,
) {
    use yapfast_core::plugins::places::PlaceKind;
    let Some(slots) = state.plugin_slots.as_deref() else {
        return;
    };
    if !slots.marks_places(PlaceKind::Friend) {
        return;
    }
    let mark = |id: &str| -> (bool, Option<i32>) {
        let mut hidden = false;
        let mut order = None;
        for (_, mark) in slots.place_marks(PlaceKind::Friend, id) {
            hidden |= mark.hidden;
            order = order.or(mark.order);
        }
        (hidden, order)
    };
    let mut ranked: Vec<_> = shown
        .iter()
        .copied()
        .filter_map(|friend| {
            let (hidden, order) = mark(&friend.id);
            (!hidden).then_some((order.map_or((1, 0), |order| (0, order)), friend))
        })
        .collect();
    ranked.sort_by_key(|(key, _)| *key);
    shown.clear();
    shown.extend(ranked.into_iter().map(|(_, friend)| friend));
}
