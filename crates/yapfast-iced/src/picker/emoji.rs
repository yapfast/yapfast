//! The emoji tab: the search field; the rail of sections down its left; the
//! grid, in 56 px buttons under each section's heading, of the Discord
//! account's Favorites, its Frequently Used (or for a reaction the emoji it
//! reacts with most), each server's custom emoji (those this account may
//! not use here greyed with a lock), then Unicode's categories; the pointed
//! emoji with its name at the foot. A search lists the matches alone. Every
//! emoji has a star that keeps it among the favourites, as Discord's
//! settings keep them.
//!
//! Only the tiles near the viewport are built, and only their pictures
//! made, each once, at the size it shows (36 px) from the Twemoji font's
//! PNGs; the tab holds them alone, and lets go of them with itself. The
//! custom emoji's pictures are the core's: those up to three screens ahead of
//! what shows are asked for, those in sight first, and the rest let go of
//! as the grid scrolls on, so a large account's emoji cost a few screens
//! of memory however far it goes; leaving the tab lets go of them all.

use std::{
    cell::{OnceCell, RefCell},
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};

use iced::{
    Alignment, Element, Length, Rectangle, Size, Task,
    advanced::{graphics::text::cosmic_text, image::Handle},
    widget::{Space, button, column, container, mouse_area, row, stack},
};
use yapfast_core::{
    application::Action,
    application::Application,
    chat::{CustomEmoji, EmojiSet},
    emoji as names,
    i18n::{self, tr},
};

use super::{
    Event, Picker, Target, View,
    kit::{self, Grid},
};
use crate::{
    app::Message,
    controls::lit_style,
    ctx::{Cx, Request},
    paint, pictures,
    pictures::Icon,
    widgets::Pic,
};

const CELL: f32 = 56.0;
/// Build two extra rows on either side. Picture prefetch reaches farther.
const ROW_MARGIN: f32 = 2.0 * CELL;
const GLYPH: u32 = 36;
const HEADING: f32 = 28.0;
/// The grid's padding beside its cells.
const INSET: f32 = 8.0;
/// How many screens in the direction of travel the custom emoji's pictures
/// are asked for ahead and kept: a scroll finds them come, and a row
/// further off lets go of its own.
const REACH: f32 = 3.0;

/// A category: its rail icon, heading and emoji.
struct Category {
    icon: &'static str,
    name: &'static str,
    emoji: Vec<&'static str>,
}

struct Catalog {
    categories: Vec<Category>,
    // Borrow the original PNGs from the embedded font. No decoded pixels
    // survive scrolling out of view.
    images: Box<[Glyph]>,
}

struct Glyph {
    key: &'static str,
    png: Option<&'static [u8]>,
}

impl Catalog {
    fn find(&self, key: &str) -> Option<&Glyph> {
        self.images
            .binary_search_by(|glyph| glyph.key.cmp(key))
            .ok()
            .map(|i| &self.images[i])
    }
}

fn catalog() -> &'static Catalog {
    use cosmic_text::skrifa::{
        FontRef, GlyphId,
        bitmap::{BitmapData, BitmapStrikes},
    };
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut fonts = iced::advanced::graphics::text::font_system()
            .write()
            .expect("font system");
        let system = fonts.raw();
        let font = FontRef::new(crate::TWEMOJI).expect("built-in Twemoji");
        let strike = BitmapStrikes::new(&font).get(0);
        let mut images = Vec::new();
        let mut include = |key: &'static str| {
            let Some(glyph) = paint::twemoji_glyph(system, key, 16.0) else {
                return false;
            };
            let png = strike.as_ref().and_then(|strike| {
                let bitmap = strike.get(GlyphId::new(u32::from(glyph.glyph_id)))?;
                if let BitmapData::Png(bytes) = bitmap.data {
                    Some(bytes)
                } else {
                    None
                }
            });
            images.push(Glyph { key, png });
            true
        };
        let categories = emojis::Group::iter()
            .map(|group| {
                let (icon, name) = names::category(group);
                let mut emoji: Vec<_> = group
                    .emojis()
                    .filter(|emoji| {
                        emoji.unicode_version() <= names::NEWEST && include(emoji.as_str())
                    })
                    .map(emojis::Emoji::as_str)
                    .collect();
                if group == emojis::Group::Symbols {
                    emoji.extend(
                        names::regional_indicators()
                            .iter()
                            .rev()
                            .map(|&(_, glyph)| glyph)
                            .filter(|glyph| include(glyph)),
                    );
                }
                Category { icon, name, emoji }
            })
            .collect();
        // This index lives for the process lifetime. Keep only the entries
        // themselves, without spare hash buckets or capacity.
        images.sort_unstable_by_key(|glyph| glyph.key);
        Catalog {
            categories,
            images: images.into_boxed_slice(),
        }
    })
}

fn shared_catalog() -> &'static [Category] {
    &catalog().categories
}

/// Whether Twemoji draws this sequence as a single glyph.
pub fn drawn(key: &str) -> bool {
    catalog().find(key).is_some()
}

#[test]
fn picker_png_matches_shaped_twemoji() {
    crate::tests::install_fonts();
    let catalog = catalog();
    assert!(catalog.images.iter().all(|glyph| glyph.png.is_some()));
    let mut fonts = iced::advanced::graphics::text::font_system()
        .write()
        .expect("font system");
    for key in ["😀", "🇦", "1️⃣", "👨‍👩‍👧", "❤️"] {
        let png = catalog.find(key).unwrap().png.expect("embedded PNG");
        for size in [36, 45, 54] {
            let direct = paint::emoji_png(png, size).unwrap();
            let shaped = paint::emoji(fonts.raw(), key, size).unwrap();
            assert!(direct.pixels == shaped.pixels, "{key} at {size}");
        }
    }
}

#[test]
fn moving_the_open_picker_between_monitors_replaces_unicode_pictures() {
    let (mut app, _folder) = crate::tests::preview();
    let id = app.shell.window.unwrap();
    let _ = app.update(Message::OpenPicker(
        Target::Composer,
        crate::picker::Tab::Emoji,
    ));
    for scale in [1.0, 1.25, 1.5, 1.0] {
        let _ = app.update(Message::Shell(crate::shell::Event::MonitorScaled(
            id,
            Some(scale),
        )));
        drop(app.view());
        let picker = app.win.picker.get().unwrap();
        let tab = picker.emoji_tab().unwrap();
        let pictures = tab.pictures.borrow();
        let sizes = [16, 32, GLYPH].map(|side| pictures::window_pixels(side, scale));
        assert!(pictures.keys().any(|(_, size)| *size == sizes[2]));
        assert!(pictures.keys().all(|(_, size)| sizes.contains(size)));
    }
}

#[test]
fn expired_emoji_work_skips_queued_glyphs() {
    crate::tests::install_fonts();
    let decoder = Decoder::start().unwrap();
    let (reply, done) = mpsc::channel();
    let png = catalog().find("😀").unwrap().png.unwrap();
    decoder
        .send
        .send(Job {
            items: vec![("😀", png, None)],
            size: GLYPH,
            deadline: Instant::now(),
            reply,
        })
        .unwrap();
    assert!(done.recv().unwrap()[0].2.is_none());
}

#[test]
fn standalone_regional_indicators_are_drawn() {
    crate::tests::install_fonts();
    for &(name, glyph) in names::regional_indicators() {
        assert!(drawn(glyph), "{name}");
    }
    let symbols = shared_catalog()
        .iter()
        .find(|category| category.name == "Symbols")
        .expect("Symbols");
    assert_eq!(
        symbols.emoji[symbols.emoji.len() - 26..].first(),
        Some(&"🇿")
    );
    assert_eq!(symbols.emoji.last(), Some(&"🇦"), "Z to A, as on Discord");
}

/// An emoji the grid shows.
#[derive(Clone, Debug)]
pub enum Face {
    Unicode(&'static str),
    Custom(CustomEmoji),
}

impl Face {
    /// Its key: the emoji, or a custom one's `name:id`.
    fn key(&self) -> String {
        match self {
            Self::Unicode(key) => (*key).to_owned(),
            Self::Custom(emoji) => names::custom_key(emoji),
        }
    }
}

/// What a section's heading and rail button show.
pub enum Mark {
    Star,
    Clock,
    Face(Face),
    /// A server's icon, by its address.
    Icon(String),
}

pub enum Item {
    Heading(String),
    Cell {
        face: Face,
        usable: bool,
        favorite: bool,
    },
}

type Batch = Vec<(&'static str, &'static [u8], Option<Handle>)>;

struct Job {
    items: Batch,
    size: u32,
    deadline: Instant,
    reply: mpsc::Sender<Batch>,
}

/// Dropping the tab closes the channel and releases the worker.
struct Decoder {
    send: mpsc::SyncSender<Job>,
}

impl Decoder {
    fn start() -> Option<Self> {
        let (send, jobs) = mpsc::sync_channel::<Job>(1);
        std::thread::Builder::new()
            .name("picker-emoji".into())
            .spawn(move || {
                while let Ok(mut job) = jobs.recv() {
                    for (_, png, handle) in &mut job.items {
                        if Instant::now() >= job.deadline {
                            break;
                        }
                        *handle = paint::emoji_png(png, job.size).map(pictures::handle);
                    }
                    // A late result belongs only to the view that asked.
                    let _ = job.reply.send(job.items);
                }
            })
            .ok()?;
        Some(Self { send })
    }
}

/// The tab's layout and the pictures it made.
#[derive(Default)]
pub struct Emoji {
    grid: Grid<Item, Mark>,
    /// The section each heading heads, by the heading's place.
    headings: HashMap<usize, usize>,
    decoders: OnceCell<Vec<Decoder>>,
    pictures: RefCell<HashMap<(&'static str, u32), Handle>>,
    used: RefCell<HashSet<(&'static str, u32)>>,
    /// The animated custom emoji playing in the grid's cells, which go
    /// with the tab, before the heap is given back.
    players: crate::animated::Players,
    /// One past the last custom cell. Scrolling through the Unicode
    /// categories beyond it leaves the set of custom pictures unchanged.
    custom_end: usize,
    last_top: f32,
    upwards: bool,
    /// The layout and the tiles, from and to, whose custom emoji's
    /// pictures were last asked for and kept.
    reached: Option<(u64, usize, usize)>,
}

impl Emoji {
    /// Headings and cells are ordered by both top and bottom edge.
    /// Keep absolute tile indices for widget state, hover and clicks.
    fn range(&self, scroll: kit::Scroll, margin: f32) -> std::ops::Range<usize> {
        let tiles = &self.grid.tiles;
        let top = scroll.top - margin;
        let bottom = scroll.top + scroll.height + margin;
        let from = tiles.partition_point(|tile| tile.at.y + tile.at.height < top);
        let to = tiles.partition_point(|tile| tile.at.y <= bottom);
        from..to.max(from)
    }

    /// The grid's players.
    #[cfg(test)]
    pub fn players(&self) -> &crate::animated::Players {
        &self.players
    }

    pub fn section_top(&self, index: usize) -> Option<f32> {
        self.grid.sections.get(index).map(|section| section.top)
    }

    /// The servers' icons and first emoji the rail shows, all at once.
    pub fn pictures(&self) -> Vec<String> {
        self.grid
            .sections
            .iter()
            .filter_map(|section| match &section.mark {
                Mark::Icon(url) => Some(url.clone()),
                Mark::Face(Face::Custom(emoji)) => Some(emoji.picture.clone()),
                _ => None,
            })
            .collect()
    }

    /// A fast wheel step can expose dozens of new PNGs. Split a large
    /// batch across at most three cores and do one part here.
    fn prepare(&self, visible: std::ops::Range<usize>, size: u32) {
        let mut pictures = self.pictures.borrow_mut();
        let mut missing = Vec::new();
        for tile in &self.grid.tiles[visible] {
            if let Item::Cell {
                face: Face::Unicode(key),
                ..
            } = &tile.item
                && !pictures.contains_key(&(*key, size))
                && let Some(png) = catalog().find(key).and_then(|glyph| glyph.png)
            {
                missing.push((*key, png, None));
            }
        }
        if missing.len() < 12 {
            return;
        }
        let helpers = self.decoders.get_or_init(|| {
            let cores = std::thread::available_parallelism().map_or(1, usize::from);
            (1..cores.min(3)).filter_map(|_| Decoder::start()).collect()
        });
        let batch = missing.len().div_ceil(helpers.len() + 1);
        // Both workers share one deadline. If a worker is busy or late,
        // picture() supplies its cells without waiting for a stale batch.
        let deadline = Instant::now() + Duration::from_millis(4);
        let (reply, done) = mpsc::channel();
        for helper in helpers {
            let items = missing.split_off(missing.len().saturating_sub(batch));
            let _ = helper.send.try_send(Job {
                items,
                size,
                deadline,
                reply: reply.clone(),
            });
        }
        drop(reply);
        for (_, png, handle) in &mut missing {
            *handle = paint::emoji_png(png, size).map(pictures::handle);
        }
        while let Ok(batch) = done.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            missing.extend(batch);
        }
        for (key, _, handle) in missing {
            if let Some(handle) = handle {
                pictures.insert((key, size), handle);
            }
        }
    }

    /// A Unicode emoji's picture at `size`, made once while it's in sight.
    fn picture(&self, key: &'static str, size: u32) -> Option<Handle> {
        self.used.borrow_mut().insert((key, size));
        if let Some(handle) = self.pictures.borrow().get(&(key, size)) {
            return Some(handle.clone());
        }
        let direct = catalog()
            .find(key)
            .and_then(|glyph| glyph.png)
            .and_then(|bytes| paint::emoji_png(bytes, size));
        let canvas = if let Some(canvas) = direct {
            canvas
        } else {
            let mut system = iced::advanced::graphics::text::font_system()
                .write()
                .expect("font system");
            paint::emoji(system.raw(), key, size)?
        };
        let handle = pictures::handle(canvas);
        self.pictures
            .borrow_mut()
            .insert((key, size), handle.clone());
        Some(handle)
    }
}

/// What the grid is built from.
struct Lists {
    query: String,
    favorites: Vec<(String, bool)>,
    frequent: Vec<(String, bool)>,
    sets: Vec<EmojiSet>,
}

impl Lists {
    fn signature(&self) -> u64 {
        let mut hasher = std::hash::DefaultHasher::new();
        self.query.hash(&mut hasher);
        self.favorites.hash(&mut hasher);
        self.frequent.hash(&mut hasher);
        for set in &self.sets {
            set.id.hash(&mut hasher);
            set.icon.hash(&mut hasher);
            for emoji in &set.emoji {
                (&emoji.id, emoji.usable).hash(&mut hasher);
            }
        }
        hasher.finish()
    }
}

impl Picker {
    /// The account's favourites and most used, and the servers' emoji, for
    /// the picker's target.
    fn emoji_lists(&self, app: &Application) -> Lists {
        let query = self.field.text().trim().trim_matches(':').to_lowercase();
        let room = match &self.target {
            Target::React(item, _) => app.state.room_of(item).map(String::as_str),
            _ => app.state.selected.as_deref(),
        };
        #[cfg_attr(
            not(feature = "plugins"),
            allow(unused_mut, reason = "only a plugin narrows the sets")
        )]
        // A message's emoji, typed or edited, are the composer's: with a
        // plugin that asked (FakeNitro), those this account can't use too.
        // A reaction, a status and a poll keep Discord's rule.
        let mut sets = match self.target {
            Target::Composer | Target::Edit => app.chat_emoji_sets_for(room),
            Target::React(..) | Target::Status(_) | Target::Poll(..) => app.emoji_sets_for(room),
        };
        #[cfg(feature = "plugins")]
        crate::plugin_slots::filter_emoji(&app.state, &mut sets, false);
        let (favorites, frequent) = if query.is_empty() {
            let by_id: HashMap<&str, &CustomEmoji> = sets
                .iter()
                .flat_map(|set| &set.emoji)
                .map(|emoji| (emoji.id.as_str(), emoji))
                .collect();
            let lists = &app.state.discord_emojis;
            let used = match self.target {
                Target::React(..) => &lists.reactions,
                Target::Composer | Target::Edit | Target::Status(_) | Target::Poll(..) => {
                    &lists.frequent
                }
            };
            let mut frequent = names::discord_keys(used, &by_id);
            for key in app.frequent_reactions_in(room, 16) {
                if !frequent.iter().any(|(known, _)| *known == key) {
                    frequent.push((key, true));
                }
            }
            (names::discord_keys(&lists.favorites, &by_id), frequent)
        } else {
            Default::default()
        };
        Lists {
            query,
            favorites,
            frequent,
            sets,
        }
    }

    /// Lays the grid out again when what it shows changed.
    pub(super) fn build_emoji(&mut self, cx: &Cx<'_>) {
        let lists = self.emoji_lists(&cx.client.app);
        let signature = lists.signature();
        let picker = &mut *self;
        if picker.built == signature {
            return;
        }
        picker.built = signature;
        let width = picker.grid_width();
        let Some(tab) = &mut picker.emoji else {
            return;
        };
        let columns = (((width - 2.0 * INSET) / CELL).floor() as usize).max(1);
        let Lists {
            query,
            favorites,
            frequent,
            sets,
        } = lists;
        let starred: HashSet<&str> = favorites.iter().map(|(key, _)| key.as_str()).collect();
        let mut grid = Grid::default();
        let mut headings = HashMap::new();
        let mut top = 0.0;
        let mut custom_end = 0;
        let mut section = |grid: &mut Grid<Item, Mark>,
                           heading: Option<(String, Mark)>,
                           cells: Vec<(Face, bool)>| {
            if cells.is_empty() {
                return;
            }
            let start = top;
            if let Some((name, mark)) = heading {
                headings.insert(grid.tiles.len(), grid.sections.len());
                let heading = name.to_uppercase();
                grid.sections.push(kit::Section {
                    top: start,
                    end: start,
                    mark,
                    name,
                });
                grid.place(
                    Rectangle::new(iced::Point::new(0.0, top), Size::new(width, HEADING)),
                    Item::Heading(heading),
                );
                top += HEADING;
            }
            for (index, (face, usable)) in cells.into_iter().enumerate() {
                let (column, line) = (index % columns, index / columns);
                if matches!(face, Face::Custom(_)) {
                    custom_end = grid.tiles.len() + 1;
                }
                let favorite = starred.contains(face.key().as_str());
                grid.place(
                    Rectangle::new(
                        iced::Point::new(INSET + column as f32 * CELL, top + line as f32 * CELL),
                        Size::new(CELL, CELL),
                    ),
                    Item::Cell {
                        face,
                        usable,
                        favorite,
                    },
                );
            }
            top = grid.height;
            if let Some(last) = grid.sections.last_mut()
                && last.top == start
            {
                last.end = top;
            }
        };
        let catalog = shared_catalog();
        if !query.is_empty() {
            let mut cells: Vec<(Face, bool)> = sets
                .into_iter()
                .flat_map(|set| set.emoji)
                .filter(|emoji| emoji.text.to_lowercase().contains(&query))
                .map(|emoji| {
                    let usable = emoji.usable;
                    (Face::Custom(emoji), usable)
                })
                .collect();
            cells.extend(
                catalog
                    .iter()
                    .flat_map(|category| category.emoji.iter().copied())
                    .filter(|key| {
                        names::regional_indicator(key)
                            .is_some_and(|(name, _)| name.contains(&query))
                            || emojis::get(key).is_some_and(|emoji| names::matches(emoji, &query))
                    })
                    .map(|key| (Face::Unicode(key), true)),
            );
            section(&mut grid, None, cells);
        } else {
            let custom: HashMap<&str, &CustomEmoji> = sets
                .iter()
                .flat_map(|set| &set.emoji)
                .map(|emoji| (emoji.id.as_str(), emoji))
                .collect();
            // A key of the account's lists as the grid shows it.
            let face = |key: &str| match key.rsplit_once(':') {
                Some((_, id)) => custom.get(id).map(|emoji| Face::Custom((*emoji).clone())),
                None => names::unicode_glyph(key).map(Face::Unicode),
            };
            let listed = |list: &[(String, bool)]| -> Vec<(Face, bool)> {
                list.iter()
                    .filter_map(|(key, usable)| Some((face(key)?, *usable)))
                    .collect()
            };
            section(
                &mut grid,
                Some((tr("Favorites").into(), Mark::Star)),
                listed(&favorites),
            );
            section(
                &mut grid,
                Some((tr("Frequently Used").into(), Mark::Clock)),
                listed(&frequent),
            );
            drop(custom);
            for set in sets {
                let Some(first) = set.emoji.first() else {
                    continue;
                };
                let mark = match set.icon {
                    Some(url) => Mark::Icon(url),
                    None => Mark::Face(Face::Custom(first.clone())),
                };
                section(
                    &mut grid,
                    Some((set.server, mark)),
                    set.emoji
                        .into_iter()
                        .map(|emoji| {
                            let usable = emoji.usable;
                            (Face::Custom(emoji), usable)
                        })
                        .collect(),
                );
            }
            for category in catalog {
                section(
                    &mut grid,
                    Some((
                        tr(category.name).into(),
                        Mark::Face(Face::Unicode(category.icon)),
                    )),
                    category
                        .emoji
                        .iter()
                        .map(|key| (Face::Unicode(key), true))
                        .collect(),
                );
            }
        }
        tab.custom_end = custom_end;
        tab.grid = grid;
        tab.headings = headings;
        picker.hover = None;
    }

    pub(super) fn emoji_search(&mut self, _text: String, cx: &mut Cx<'_>) -> Task<Message> {
        self.build_emoji(cx);
        let task = self.scroll_grid(0.0);
        self.emoji_reach(cx);
        task
    }

    /// The custom emoji's pictures within [`REACH`] screens of what the
    /// grid shows: those missing are asked for, the nearest first and
    /// those in sight before all, ahead of what was asked for before; the
    /// others the picker had go, with those the rail shows kept. Only when
    /// the tiles within reach changed, so a scroll within a row asks
    /// nothing.
    pub(super) fn emoji_reach(&mut self, cx: &mut Cx<'_>) {
        let (scroll, built) = (self.scroll, self.built);
        let Some(tab) = &mut self.emoji else {
            return;
        };
        let (top, bottom) = (scroll.top, scroll.top + scroll.height);
        // Keep the full prefetch distance ahead. One screen behind covers
        // small reversals without holding another two screens of bitmaps.
        if top < CELL {
            tab.upwards = false;
            tab.last_top = top;
        } else if (top - tab.last_top).abs() >= CELL || tab.reached.is_none() {
            tab.upwards = top < tab.last_top;
            tab.last_top = top;
        }
        let mut ahead = scroll;
        let extra = (REACH - 1.0) * scroll.height;
        if tab.upwards {
            ahead.top -= extra;
        }
        ahead.height += extra;
        let range = tab.range(ahead, scroll.height);
        let range = range.start.min(tab.custom_end)..range.end.min(tab.custom_end);
        let reached = (built, range.start, range.end);
        if tab.reached == Some(reached) {
            return;
        }
        tab.reached = Some(reached);
        let mut keep = Vec::with_capacity(range.len());
        let mut missing = Vec::new();
        for tile in &tab.grid.tiles[range] {
            let Item::Cell {
                face: Face::Custom(emoji),
                ..
            } = &tile.item
            else {
                continue;
            };
            let url = &emoji.picture;
            if url.is_empty() {
                continue;
            }
            if !cx.state().pictures.contains_key(url) && !cx.client.app.picture_requested(url) {
                let away = (top - tile.at.y - tile.at.height)
                    .max(tile.at.y - bottom)
                    .max(0.0);
                missing.push((away, url));
            }
            keep.push(url.clone());
        }
        // pictures_shown includes the rail. An empty keep list signals
        // closure, so include the rail explicitly when only Unicode shows.
        if keep.is_empty() {
            keep = tab.pictures();
        }
        // Only new requests need sorting. Keep visible tiles in grid order.
        missing.sort_by(|a, b| a.0.total_cmp(&b.0));
        let missing = missing.into_iter().map(|(_, url)| url.clone()).collect();
        cx.request(Request::KeepEmoji {
            near: keep,
            first: missing,
        });
    }

    fn emoji_cell(&self, index: usize) -> Option<(&Face, bool)> {
        let tab = self.emoji.as_ref()?;
        match &tab.grid.tiles.get(index)?.item {
            Item::Cell { face, usable, .. } => Some((face, *usable)),
            Item::Heading(_) => None,
        }
    }

    pub(super) fn emoji_pick(&self, index: usize, cx: &mut Cx<'_>) -> Task<Message> {
        match self.emoji_cell(index) {
            Some((face, true)) => {
                let key = face.key();
                // Shift and a click keeps the picker open for another, as
                // in Discord's client, wherever more than one can go.
                let many = matches!(
                    self.target,
                    Target::Composer | Target::Edit | Target::React(..)
                );
                if cx.modifiers.shift() && many {
                    cx.request(Request::PlaceEmoji {
                        target: self.target.clone(),
                        key,
                    });
                    return Task::none();
                }
                self.place_emoji(key, cx)
            }
            _ => Task::none(),
        }
    }

    /// Enter picks the first match.
    pub(super) fn emoji_first(&self, cx: &mut Cx<'_>) -> Task<Message> {
        let searching = !self.field.text().trim().is_empty();
        let first = Some(self).and_then(|picker| {
            picker
                .emoji
                .as_ref()?
                .grid
                .tiles
                .iter()
                .position(|tile| matches!(tile.item, Item::Cell { usable: true, .. }))
        });
        match first {
            Some(first) if searching => self.emoji_pick(first, cx),
            _ => Task::none(),
        }
    }

    /// The star keeps the emoji among the Discord account's favourites, or
    /// lets it go.
    pub(super) fn emoji_star(&self, index: usize, cx: &mut Cx<'_>) {
        let Some(name) = self
            .emoji_cell(index)
            .and_then(|(face, _)| names::discord_name(&face.key()))
        else {
            return;
        };
        cx.dispatch(Action::FavoriteEmoji(name));
    }
}

impl<'a> View<'a> {
    /// An emoji as the grid, rail or foot draws it, `size` across.
    fn face_view(
        &self,
        tab: &Emoji,
        face: &Face,
        side: f32,
        size: u32,
        opacity: f32,
    ) -> Element<'a, Message> {
        let handle = match face {
            Face::Unicode(key) => tab.picture(key, self.cx.pixels(size)),
            Face::Custom(emoji) => self.cx.picture(&emoji.picture, size, size, false),
        };
        match handle {
            Some(handle) => Pic::square(handle, size as f32)
                .opacity(opacity)
                .boxed(side)
                .into(),
            None => Space::new().width(side).height(side).into(),
        }
    }

    fn section_mark(self, tab: &Emoji, mark: &Mark, side: f32, size: u32) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        match mark {
            Mark::Star => self
                .cx
                .look
                .glyph(
                    Icon::StarFilled,
                    size,
                    crate::style::hex(crate::style::CROWN),
                )
                .boxed(side)
                .into(),
            Mark::Clock => self
                .cx
                .look
                .glyph(Icon::Clock, size, theme.secondary)
                .boxed(side)
                .into(),
            Mark::Face(face) => self.face_view(tab, face, side, size, 1.0),
            Mark::Icon(url) => match self.cx.picture(url, size, size, true) {
                Some(handle) => Pic::square(handle, size as f32).boxed(side).into(),
                None => Space::new().width(side).height(side).into(),
            },
        }
    }

    pub(super) fn emoji_view(self, picker: &'a Picker) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let Some(tab) = &picker.emoji else {
            return Space::new().into();
        };
        tab.used.borrow_mut().clear();
        tab.players.begin();
        let field = kit::search(&picker.field, tr("Find an emoji"), theme);
        let searching = !picker.field.text().trim().is_empty();
        let rail = kit::rail(
            tab.grid
                .sections
                .iter()
                .map(|section| self.section_mark(tab, &section.mark, 36.0, 32)),
            (!searching)
                .then(|| tab.grid.current(picker.scroll))
                .flatten(),
            picker.tab,
            theme,
        );
        let wash = theme.wash(0.12);
        let visible = tab.range(picker.scroll, ROW_MARGIN);
        tab.prepare(visible.clone(), self.cx.pixels(GLYPH));
        let tiles = visible.map(|index| (index, &tab.grid.tiles[index]));
        let rows = tab
            .grid
            .rows_for(tiles, picker.built, |index, item, _| match item {
                Item::Heading(name) => {
                    let mark = tab
                        .headings
                        .get(&index)
                        .and_then(|section| tab.grid.sections.get(*section))
                        .map(|section| self.section_mark(tab, &section.mark, 16.0, 16));
                    kit::heading(mark, name, theme)
                }
                Item::Cell {
                    face,
                    usable,
                    favorite,
                } => {
                    let fade = if *usable { 1.0 } else { 0.4 };
                    // An animated custom emoji plays in its cell, greyed
                    // or not; the rail and the foot show its still.
                    let playing = match face {
                        Face::Custom(emoji) => {
                            self.cx.playing_emoji(&emoji.picture, GLYPH, &tab.players)
                        }
                        Face::Unicode(_) => None,
                    };
                    let shown = match playing {
                        Some(playing) => container(playing.opacity(fade)).center(CELL).into(),
                        None => self.face_view(tab, face, CELL, GLYPH, fade),
                    };
                    let mut face_shown = stack![shown];
                    if !usable {
                        face_shown = face_shown.push(kit::pinned(
                            self.cx.look.glyph(Icon::Lock, 14, theme.text),
                            Alignment::End,
                            Alignment::End,
                            4.0,
                        ));
                    }
                    let cell = button(face_shown)
                        .padding(0)
                        .width(CELL)
                        .height(CELL)
                        .on_press_maybe(usable.then_some(Message::Picker(Event::Pick(index))))
                        .style(lit_style(None, wash, 6.0));
                    let mut layers = stack![cell];
                    if *favorite || picker.hover == Some(index) {
                        layers = layers.push(kit::pinned(
                            kit::star(
                                self.cx.look,
                                *favorite,
                                18.0,
                                12,
                                Message::Picker(Event::Star(index)),
                            ),
                            Alignment::End,
                            Alignment::Start,
                            0.0,
                        ));
                    }
                    mouse_area(layers)
                        .on_enter(Message::Picker(Event::Hover(index)))
                        .on_exit(Message::Picker(Event::Left(index)))
                        .into()
                }
            });
        let grid: Element<'a, Message> = if tab.grid.tiles.is_empty() {
            kit::note(
                i18n::fill(tr("No emoji match \"{}\"."), &[&picker.field.text().trim()]),
                theme,
            )
        } else {
            kit::grid(rows, theme)
        };
        // The pointed emoji, larger, with its name.
        let pointed = picker
            .hover
            .and_then(|index| match &tab.grid.tiles.get(index)?.item {
                Item::Cell { face, .. } => Some(face),
                Item::Heading(_) => None,
            });
        // Else the rail's section under the pointer, by its mark and name.
        let section = picker
            .rail_hover
            .and_then(|index| tab.grid.sections.get(index));
        let foot: Element<'a, Message> = match (pointed, section) {
            (Some(face), _) => row![
                self.face_view(tab, face, 30.0, 26, 1.0),
                kit::foot_words(names::title(&face.key()), true, theme)
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .into(),
            (None, Some(section)) => row![
                self.section_mark(tab, &section.mark, 30.0, 26),
                kit::foot_words(section.name.clone(), true, theme)
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .into(),
            (None, None) => kit::foot_words(
                match picker.target {
                    Target::Composer | Target::Edit => tr("Pick an emoji for your message."),
                    Target::React(..) => tr("Pick an emoji to react with."),
                    Target::Status(_) => tr("Pick an emoji for your status."),
                    Target::Poll(..) => tr("Pick an emoji for your message."),
                }
                .into(),
                false,
                theme,
            ),
        };
        let view = column![
            field,
            row![rail, grid].height(Length::Fill),
            kit::foot(foot, 48.0, theme)
        ]
        .height(Length::Fill);
        // Pictures of tiles no longer built go, and their players.
        tab.players.end();
        let used = tab.used.borrow();
        tab.pictures
            .borrow_mut()
            .retain(|key, _| used.contains(key));
        view.into()
    }
}

#[test]
fn emoji_range_keeps_whole_rows_and_absolute_indices_across_headings() {
    let mut tab = Emoji::default();
    for _ in 0..3 {
        let y = tab.grid.height;
        tab.grid.place(
            Rectangle::new(iced::Point::new(0.0, y), Size::new(2.0 * CELL, HEADING)),
            Item::Heading(String::new()),
        );
        for row in 0..8 {
            for x in [0.0, CELL] {
                tab.grid.place(
                    Rectangle::new(
                        iced::Point::new(x, y + HEADING + row as f32 * CELL),
                        Size::new(CELL, CELL),
                    ),
                    Item::Cell {
                        face: Face::Unicode("😀"),
                        usable: true,
                        favorite: false,
                    },
                );
            }
        }
    }
    for top in [
        0.0,
        HEADING,
        413.5,
        2.0 * (HEADING + 8.0 * CELL),
        tab.grid.height + 500.0,
    ] {
        let scroll = kit::Scroll { top, height: 224.0 };
        for margin in [ROW_MARGIN, REACH * scroll.height] {
            let expected = tab
                .grid
                .tiles
                .iter()
                .enumerate()
                .filter_map(|(index, tile)| {
                    (tile.at.y + tile.at.height >= top - margin
                        && tile.at.y <= top + scroll.height + margin)
                        .then_some(index)
                });
            assert!(tab.range(scroll, margin).eq(expected));
        }
    }
}
