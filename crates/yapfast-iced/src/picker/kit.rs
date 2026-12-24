//! What the expression picker's tabs share: the tabs over them, the search
//! field, the rail of sections down the left that the grid jumps by, the
//! grid itself (tiles placed at their own boxes, of which only those near
//! the viewport are built), a section's heading, a favourite's star, the
//! foot that names what's pointed at, and the masonry GIFs are placed in.

use crate::widgets::scroll_view;
use iced::{
    Alignment, Element, Length, Padding, Rectangle, Size,
    widget::{Id, button, column, container, mouse_area, row, text},
};

use super::{Event, Tab};
use crate::{
    app::Message,
    controls::lit_style,
    field::{self, Draft, Field},
    fonts::{BOLD, SEMIBOLD},
    pictures::Icon,
    style::scrollbar,
    sync::MARGIN,
    theme::Theme,
    widgets::Rows,
};
use yapfast_core::i18n::tr;

/// The grid's scrollable and the search field, for the app's tasks.
pub const GRID: &str = "picker-grid";
pub const FIELD: &str = "picker-field";
/// The rail's width, and its buttons'.
pub const RAIL: f32 = 48.0;
const RAIL_BUTTON: f32 = 36.0;
const RAIL_GAP: f32 = 4.0;

/// Include a button on either side. The top padding matches the gap.
pub fn rail_range(scroll: Scroll, count: usize) -> std::ops::Range<usize> {
    let step = RAIL_BUTTON + RAIL_GAP;
    let top = scroll
        .top
        .min((count as f32 * step - scroll.height).max(0.))
        .max(0.);
    let first = (top / step).floor() as usize;
    let last = ((top + scroll.height) / step).ceil() as usize;
    first.saturating_sub(1)..(last + 1).min(count)
}

/// How far the grid is scrolled and how tall it shows.
#[derive(Clone, Copy, Debug)]
pub struct Scroll {
    pub top: f32,
    pub height: f32,
}

impl Default for Scroll {
    fn default() -> Self {
        Self {
            top: 0.0,
            height: 300.0,
        }
    }
}

/// A tile of the grid, in its box from the grid's corner.
pub struct Tile<T> {
    pub at: Rectangle,
    pub item: T,
}

/// A section the rail jumps to: where its tiles start and end down the
/// grid, what its button shows, and its name, which the foot says while
/// the pointer is on the button.
pub struct Section<S> {
    pub top: f32,
    pub end: f32,
    pub mark: S,
    pub name: String,
}

/// The tiles a tab laid out, its sections, and the grid's height.
pub struct Grid<T, S = ()> {
    pub tiles: Vec<Tile<T>>,
    pub sections: Vec<Section<S>>,
    pub height: f32,
    tallest: f32,
    unordered: bool,
}

impl<T, S> Default for Grid<T, S> {
    fn default() -> Self {
        Self {
            tiles: Vec::new(),
            sections: Vec::new(),
            height: 0.0,
            tallest: 0.0,
            unordered: false,
        }
    }
}

impl<T, S> Grid<T, S> {
    pub fn place(&mut self, at: Rectangle, item: T) {
        self.height = self.height.max(at.y + at.height);
        self.tallest = self.tallest.max(at.height);
        self.unordered |= self.tiles.last().is_some_and(|last| last.at.y > at.y);
        self.tiles.push(Tile { at, item });
    }

    // Masonry places tiles in top-edge order. Bottom edges can cross:
    // keep tall tiles that start above the viewport but still overlap it.
    fn between(&self, from: f32, to: f32) -> impl Iterator<Item = (usize, &Tile<T>)> {
        let tiles = &self.tiles;
        let range = if self.unordered {
            0..tiles.len()
        } else {
            tiles.partition_point(|tile| tile.at.y + self.tallest < from)
                ..tiles.partition_point(|tile| tile.at.y <= to)
        };
        tiles[range.clone()]
            .iter()
            .enumerate()
            .filter_map(move |(offset, tile)| {
                (tile.at.y + tile.at.height >= from && tile.at.y <= to)
                    .then_some((range.start + offset, tile))
            })
    }

    /// The section the grid's top is in.
    pub fn current(&self, scroll: Scroll) -> Option<usize> {
        self.sections
            .iter()
            .position(|section| scroll.top >= section.top - 1.0 && scroll.top < section.end - 1.0)
    }

    /// The tiles in sight as the grid's list, each built by `tile`; `build`
    /// tells this layout's tiles from another's, whose state they don't take.
    pub fn rows<'a>(
        &'a self,
        scroll: Scroll,
        build: u64,
        tile: impl Fn(usize, &'a T, Size) -> Element<'a, Message>,
    ) -> Rows<'a, Message> {
        let visible = self.between(scroll.top - BUFFER, scroll.top + scroll.height + BUFFER);
        self.rows_for(visible, build, tile)
    }

    pub fn rows_for<'a>(
        &'a self,
        tiles: impl Iterator<Item = (usize, &'a Tile<T>)>,
        build: u64,
        tile: impl Fn(usize, &'a T, Size) -> Element<'a, Message>,
    ) -> Rows<'a, Message> {
        let mut rows = Rows::new(self.height);
        for (index, placed) in tiles {
            let key = build.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ index as u64;
            rows.place(key, placed.at, tile(index, &placed.item, placed.at.size()));
        }
        rows
    }
}

// Half a sticker row for widget continuity. Requests reach farther ahead.
const BUFFER: f32 = 52.0;

#[derive(Default)]
pub struct Previews {
    top: f32,
    upwards: bool,
    jumping: bool,
    indices: Option<Vec<usize>>,
}

impl Previews {
    /// Keep less behind the viewport. Reuse the indices and skip rebuilding
    /// URL lists when the same tiles are still in reach.
    pub fn changed<T, S>(
        &mut self,
        grid: &Grid<T, S>,
        scroll: Scroll,
        force: bool,
    ) -> Option<&[usize]> {
        let distance = (scroll.top - self.top).abs();
        if distance > 0.0 {
            // A jump beyond the entire prefetch window cannot use that
            // extra row of pictures. Restore it as soon as motion slows.
            self.jumping = self.indices.is_some() && distance > scroll.height + MARGIN;
        }
        if scroll.top < 1.0 || distance >= 16.0 {
            self.upwards = scroll.top >= 1.0 && scroll.top < self.top;
            self.top = scroll.top;
        }
        let (before, after) = if self.jumping {
            (BUFFER, BUFFER)
        } else if self.upwards {
            (MARGIN, BUFFER)
        } else {
            (BUFFER, MARGIN)
        };
        let bottom = scroll.top + scroll.height;
        let candidates = || grid.between(scroll.top - before, bottom + after);
        let indices = || candidates().map(|(index, _)| index);
        if !force
            && self
                .indices
                .as_ref()
                .is_some_and(|old| old.iter().copied().eq(indices()))
        {
            return None;
        }
        let asked = self.indices.get_or_insert_with(Vec::new);
        asked.clear();
        asked.extend(indices());
        Some(asked)
    }
}

/// The tabs over the composer's picker: Yapfast's three, then one for each
/// plugin that draws a `picker.tab`, named by the plugin. `plugin` is the
/// plugin's tab chosen, when one is.
pub fn tabs<'a>(
    cx: crate::ctx::Ctx<'a>,
    chosen: Tab,
    plugin: Option<&str>,
) -> Element<'a, Message> {
    let theme = cx.look.theme;
    let tab = |label: String, on: bool, press: Message| {
        let (rest, lit) = (theme.secondary, theme.text);
        let (active, hover) = (theme.active, theme.hover);
        let tab = button(
            text(label)
                .size(14.0)
                .font(SEMIBOLD)
                .height(Length::Fill)
                .align_y(Alignment::Center),
        )
        .padding([0, 12])
        .height(30)
        .on_press(press)
        .style(move |_, status| {
            let lights = crate::controls::lights(status);
            button::Style {
                background: (!on && lights).then(|| hover.into()),
                text_color: if on || lights { lit } else { rest },
                border: crate::style::round(6),
                ..Default::default()
            }
        });
        use crate::widgets::motion;
        motion::transition(
            tab,
            f32::from(on),
            motion::duration(!theme.reduced_motion, motion::SPRING),
            crate::theme::Curve::Spring,
            move |shown, renderer, at, draw| {
                if shown > 0.0 {
                    let width = at.bounds.width * shown.min(1.06);
                    motion::rounded_quad(
                        renderer,
                        iced::Rectangle {
                            x: at.bounds.center_x() - width / 2.0,
                            width,
                            ..at.bounds
                        },
                        6.0,
                        active,
                        shown.min(1.0),
                    );
                }
                draw(renderer);
            },
        )
    };
    let own = |label: &str, which: Tab| {
        tab(
            label.to_owned(),
            plugin.is_none() && which == chosen,
            Message::Picker(Event::Tab(which)),
        )
    };
    #[cfg_attr(
        not(feature = "plugins"),
        allow(unused_mut, reason = "only plugins add tabs")
    )]
    let mut tabs = row![
        own(tr("GIFs"), Tab::Gifs),
        own(tr("Emoji"), Tab::Emoji),
        own(tr("Stickers"), Tab::Stickers)
    ]
    .spacing(8);
    let selected = match chosen {
        Tab::Gifs => 0,
        Tab::Emoji => 1,
        Tab::Stickers => 2,
    };
    #[cfg(feature = "plugins")]
    let mut selected = selected;
    #[cfg(feature = "plugins")]
    for (index, name) in crate::plugin_slots::picker_tabs(cx).into_iter().enumerate() {
        if plugin == Some(name.id.as_str()) {
            selected = index + 3;
        }
        // Its name is the tab's, so no plugin's tab passes for Yapfast's.
        // Long names end in an ellipsis; the whole name is on hover.
        let label: String = if name.name.chars().count() > 24 {
            let mut cut: String = name.name.chars().take(23).collect();
            cut.push('…');
            cut
        } else {
            name.name.clone()
        };
        let cut = label != name.name;
        let face = tab(
            label,
            plugin == Some(name.id.as_str()),
            Message::Picker(Event::PluginTab(name.id.clone())),
        );
        // The credit with the credits on; else the whole name, if cut.
        let tip =
            crate::plugin_slots::credit_tip(cx, name).or_else(|| cut.then(|| name.name.clone()));
        tabs = tabs.push(match tip {
            Some(tip) => iced::widget::tooltip(
                face,
                crate::controls::tip(theme, tip),
                iced::widget::tooltip::Position::Bottom,
            )
            .into(),
            None => Element::from(face),
        });
    }
    #[cfg(not(feature = "plugins"))]
    let _ = plugin;
    container(crate::widgets::motion::tabs(
        tabs,
        selected,
        theme.accent,
        theme.reduced_motion,
    ))
    .padding(Padding::ZERO.top(16).left(16).bottom(12))
    .into()
}

/// The search field, sunken, at the panel's top.
pub fn search<'a>(draft: &'a Draft, placeholder: &str, theme: &'a Theme) -> Element<'a, Message> {
    container(search_field(draft, placeholder, theme))
        .padding(Padding::from(10).bottom(6))
        .width(Length::Fill)
        .into()
}

/// The search field alone, for a header of its own.
pub fn search_field<'a>(
    draft: &'a Draft,
    placeholder: &str,
    theme: &'a Theme,
) -> Element<'a, Message> {
    Field::new(
        draft,
        Id::new(FIELD),
        placeholder.into(),
        |event| Message::Picker(Event::Field(event)),
        field::Colors {
            ground: theme.sunken,
            text: theme.text,
            placeholder: theme.muted,
            selection: theme.token_colour("selection", theme.selection),
        },
    )
    // The field's ring while it has the keys.
    .animated_ring(crate::style::faded(theme.accent, 0.8), theme.reduced_motion)
    .single()
    .size(15.0)
    .padding(Padding::from([5, 10]))
    .into()
}

/// The rail: a button per section, its mark in it, the one the grid's top
/// is in lit; a press jumps there, and the pointer on one tells the picker,
/// whose foot names it.
pub fn rail<'a>(
    marks: impl IntoIterator<Item = Element<'a, Message>>,
    current: Option<usize>,
    tab: Tab,
    theme: &'a Theme,
) -> Element<'a, Message> {
    let (wash, active, panel) = (theme.wash(0.12), theme.active, theme.panel);
    let mut rail = column![]
        .spacing(RAIL_GAP)
        .padding(Padding::ZERO.top(RAIL_GAP))
        .align_x(Alignment::Center)
        .width(RAIL);
    for (index, mark) in marks.into_iter().enumerate() {
        let section = button(container(mark).center(RAIL_BUTTON))
            .padding(0)
            .width(RAIL_BUTTON)
            .height(RAIL_BUTTON)
            .on_press(Message::Picker(Event::Jump(index)))
            .style(lit_style(
                (current == Some(index)).then_some(active),
                wash,
                6.0,
            ));
        rail = rail.push(
            mouse_area(section)
                .on_enter(Message::Picker(Event::RailHover(index)))
                .on_exit(Message::Picker(Event::RailLeft(index))),
        );
    }
    // It scrolls when its sections outgrow it, with no bar.
    let mut rail = scroll_view(rail).barless();
    if tab == Tab::Stickers {
        rail = rail.on_scroll(|viewport| {
            Message::Picker(Event::StickerRail(Scroll {
                top: viewport.absolute_offset().y,
                height: viewport.bounds().height,
            }))
        });
    }
    container(rail)
        .width(RAIL)
        .height(Length::Fill)
        .style(move |_| crate::style::fill(panel))
        .into()
}

/// A section's heading over its tiles: its mark, if it has one, and its
/// name.
pub fn heading<'a>(
    mark: Option<Element<'a, Message>>,
    name: &str,
    theme: &Theme,
) -> Element<'a, Message> {
    let mut line = row![].spacing(6).align_y(Alignment::Center);
    if let Some(mark) = mark {
        line = line.push(mark);
    }
    line = line.push(
        text(name.to_owned())
            .size(13)
            .font(BOLD)
            .color(theme.secondary)
            .wrapping(text::Wrapping::None),
    );
    container(line)
        .padding(Padding::ZERO.left(10).bottom(2).right(8))
        .height(Length::Fill)
        .width(Length::Fill)
        .clip(true)
        .align_y(Alignment::End)
        .into()
}

/// A small thing at a corner of the tile it's stacked over, `inset` in.
pub fn pinned<'a>(
    child: impl Into<Element<'a, Message>>,
    x: Alignment,
    y: Alignment,
    inset: f32,
) -> Element<'a, Message> {
    container(child)
        .padding(inset)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(x)
        .align_y(y)
        .into()
}

/// The grid's scrollable, reporting where it's scrolled to.
pub fn grid<'a>(rows: Rows<'a, Message>, theme: &Theme) -> Element<'a, Message> {
    scroll_view(rows)
        .id(Id::new(GRID))
        .on_scroll(|viewport| Message::Picker(Event::Scrolled(viewport)))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(scrollbar(theme))
        .into()
}

/// What the grid says in place of tiles.
pub fn note<'a>(words: String, theme: &Theme) -> Element<'a, Message> {
    container(
        text(words)
            .size(15)
            .color(theme.muted)
            .align_x(Alignment::Center),
    )
    .padding(Padding::from([40, 24]))
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Center)
    .into()
}

/// The foot that names what the pointer is on, or what a click does.
pub fn foot<'a>(
    content: impl Into<Element<'a, Message>>,
    height: f32,
    theme: &Theme,
) -> Element<'a, Message> {
    let panel = theme.panel;
    container(content)
        .padding([0, 14])
        .height(height)
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .clip(true)
        .style(move |_| crate::style::fill(panel))
        .into()
}

/// The foot's words: a name, bold, or a hint, muted.
pub fn foot_words<'a>(words: String, named: bool, theme: &Theme) -> Element<'a, Message> {
    text(words)
        .size(15)
        .font(if named { BOLD } else { crate::fonts::REGULAR })
        .color(if named { theme.text } else { theme.muted })
        .wrapping(text::Wrapping::None)
        .into()
}

/// The panel the picker is drawn on: raised, edged and shadowed.
/// The picker frame with a clear ground when theme art or glass is drawn
/// beneath it by the shared surface renderer.
pub fn frame<'a>(
    content: impl Into<Element<'a, Message>>,
    size: Size,
    theme: &'a Theme,
    transparent: bool,
) -> Element<'a, Message> {
    let raised = if transparent {
        iced::Color::TRANSPARENT
    } else {
        theme.raised
    };
    let edge = theme.edge;
    container(content)
        .width(size.width)
        .height(size.height)
        .clip(true)
        .style(move |_| crate::style::surface_panel(theme, "picker", raised, edge, 10.0))
        .into()
}

/// A favourite's star, `side` across with its `glyph` in it, on the
/// panel's ground: gold while it's a favourite.
pub fn star<'a>(
    look: crate::look::Look<'_>,
    on: bool,
    side: f32,
    glyph: u32,
    message: Message,
) -> Element<'a, Message> {
    let theme = look.theme;
    let (icon, tint) = if on {
        (Icon::StarFilled, crate::style::hex(crate::style::CROWN))
    } else {
        (Icon::Star, theme.text)
    };
    let panel = theme.panel;
    button(container(look.glyph(icon, glyph, tint)).center(side))
        .padding(0)
        .width(side)
        .height(side)
        .on_press(message)
        .style(move |_, _| button::Style {
            background: Some(panel.into()),
            border: crate::style::round(side / 6.0),
            ..Default::default()
        })
        .into()
}

/// Places tiles in the shortest of its columns, leftmost on ties, as
/// Discord's GIF picker does: columns about 200 px wide, 12 px apart and
/// from the edges, at most eight.
pub struct Masonry {
    columns: Vec<f32>,
    pub width: f32,
}

impl Masonry {
    pub const GUTTER: f32 = 12.0;
    const DESIRED: f32 = 200.0;
    const MOST: f32 = 8.0;

    /// The columns of a grid `width` wide, less its gutters at the sides.
    pub fn new(width: f32) -> Self {
        let count = (width / Self::DESIRED).floor().clamp(1.0, Self::MOST);
        Self {
            columns: vec![Self::GUTTER; count as usize],
            width: (width - Self::GUTTER * (count - 1.0)) / count,
        }
    }

    /// Where a tile `height` tall goes: its left and top.
    pub fn place(&mut self, height: f32) -> (f32, f32) {
        let (column, top) = self
            .columns
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(column, top)| (column, *top))
            .unwrap_or((0, Self::GUTTER));
        self.columns[column] = top + height + Self::GUTTER;
        (
            Self::GUTTER + column as f32 * (self.width + Self::GUTTER),
            top,
        )
    }

    pub fn bottom(&self) -> f32 {
        self.columns.iter().copied().fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_masonry_keeps_tall_and_out_of_order_tiles() {
        let mut grid = Grid::<()>::default();
        for (y, height) in [
            (0., 500.),
            (0., 80.),
            (90., 80.),
            (180., 80.),
            (270., 80.),
            (520., 100.),
            (10., 220.),
        ] {
            grid.place(
                Rectangle::new(iced::Point::new(0., y), Size::new(90., height)),
                (),
            );
            for top in [0., 80., 133.5, 230., 500., 720.] {
                let expected = grid
                    .tiles
                    .iter()
                    .enumerate()
                    .filter(|(_, tile)| {
                        tile.at.y <= top + 100. && tile.at.y + tile.at.height >= top
                    })
                    .map(|(index, _)| index);
                assert!(
                    grid.between(top, top + 100.)
                        .map(|(index, _)| index)
                        .eq(expected)
                );
            }
        }
    }

    #[test]
    fn picker_preview_requests_follow_reversals_and_skip_unchanged_rows() {
        let mut grid = Grid::<()>::default();
        for i in 0..20 {
            grid.place(
                Rectangle::new(iced::Point::new(0., i as f32 * 100.), Size::new(90., 90.)),
                (),
            );
        }
        let mut previews = Previews::default();
        let scroll = |top| Scroll { top, height: 200. };
        let down = previews.changed(&grid, scroll(600.), false).unwrap();
        assert!(down.contains(&10) && !down.contains(&3));
        assert!(previews.changed(&grid, scroll(601.), false).is_none());
        assert!(previews.changed(&grid, scroll(601.), true).is_some());
        let up = previews.changed(&grid, scroll(550.), false).unwrap();
        assert!(up.contains(&3) && !up.contains(&10));
        let jump = previews.changed(&grid, scroll(1200.), false).unwrap();
        assert!(jump.contains(&12) && jump.contains(&14) && !jump.contains(&16));
        let slow = previews.changed(&grid, scroll(1210.), false).unwrap();
        assert!(slow.contains(&16));
    }

    #[test]
    fn masonry_fills_the_shortest_column_first() {
        let mut masonry = Masonry::new(474.0);
        assert_eq!(masonry.columns.len(), 2);
        assert_eq!(masonry.width, 231.0);
        assert_eq!(masonry.place(100.0), (12.0, 12.0));
        assert_eq!(masonry.place(300.0), (255.0, 12.0));
        // The left column is shorter, so it takes the next two.
        assert_eq!(masonry.place(50.0), (12.0, 124.0));
        assert_eq!(masonry.place(50.0), (12.0, 186.0));
        assert_eq!(masonry.bottom(), 324.0);
        assert_eq!(Masonry::new(2400.0).columns.len(), 8);
    }
}
