//! What a plugin draws: a tree of rows of cells, for a slot in the window or
//! for a widget setting on its page.
//!
//! The tree is the plugin's own data (`yapfast_core::plugins::ui`): a cell
//! names a colour by tone and nothing else, so it is drawn with the theme's
//! tokens and the kit's widgets. Interactive cells report what the person did
//! with them by their own `id`, which the caller turns into the message that
//! carries it back to the plugin.
//!
//! What the window keeps of a drawing between the plugin's own draws is a
//! [`Local`]: the text typed into its fields, which tab shows, which section is
//! folded and which drop-down is open. A field draws what was typed at once,
//! not when the plugin draws again, and a tab or a fold costs the plugin
//! nothing.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use iced::{
    Alignment, Color, Element, Length, font,
    widget::{Space, button, column, container, image, rich_text, row, text, tooltip},
};
use yapfast_core::plugins::slots::Slot;
use yapfast_core::plugins::ui::{Cell, Kind, Row, Tone, Tree, Variant, parse_colour};

use crate::{
    controls::{self, Kind as ActionKind},
    fonts::{BOLD, ITALIC, REGULAR},
    form,
    look::Look,
    style,
    theme::Theme,
};

/// What a person did with a cell, for whoever draws the tree to carry to the
/// plugin that drew it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// A button or a link was chosen, or a toggle, a select or a slider
    /// settled on a value: `value` says which.
    Set { id: String, value: String },
    /// A text cell took a keystroke, which its owner keeps until it submits;
    /// a number's steppers and its Enter too, as what the field now holds.
    Edit { id: String, value: String },
    /// Something only the window keeps changed: a tab chosen, a section
    /// folded, a drop-down opened (`key` names which, `value` its state).
    Local { key: String, value: usize },
}

/// What the window keeps of one drawing between the plugin's draws.
#[derive(Default)]
pub struct Local {
    /// What a field holds, by its cell's id, until the plugin draws again.
    pub drafts: BTreeMap<String, String>,
    /// The editors of the text areas, by their cell's id; made before the
    /// drawing is ([`Local::prepare`]), since the view only borrows them.
    pub areas: BTreeMap<String, crate::field::Draft>,
    /// Which tab shows (`tab:<id>`), whether a section is open (`fold:<id>`)
    /// and whether a drop-down is (`open:<id>`).
    pub open: BTreeMap<String, usize>,
    /// Values the window holds for cells by their id, over the plugin's
    /// own: a plugin's settings page shows each setting's saved value in the
    /// cell named by its key.
    pub bound: BTreeMap<String, String>,
    /// What a person chose in a select, a row of choices, a switch or a
    /// slider, by its cell's id, until the plugin says otherwise: the cell
    /// shows the choice at once, so a plugin that keeps it without drawing
    /// again isn't left showing the old one ([`Local::settle_picks`]).
    pub picked: BTreeMap<String, String>,
    /// The drawing the picks were last settled against, for a page whose
    /// drawing nothing else follows ([`Local::follow`]).
    pub seen: Option<std::sync::Arc<Tree>>,
}

impl std::fmt::Debug for Local {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Local")
            .field("drafts", &self.drafts)
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

impl Local {
    /// Makes an editor for each text area `tree` has, holding the text the
    /// plugin gave it, and drops those of areas it no longer has.
    pub fn prepare(&mut self, tree: &Tree) {
        let areas: Vec<&Cell> = tree
            .cells()
            .into_iter()
            .filter(|cell| cell.kind == Kind::Textarea)
            .collect();
        self.areas
            .retain(|id, _| areas.iter().any(|cell| &cell.id == id));
        for cell in areas {
            let text = self.bound.get(&cell.id).unwrap_or(&cell.value);
            self.areas.entry(cell.id.clone()).or_insert_with(|| {
                let draft = crate::field::Draft::default();
                draft.reset(text);
                draft
            });
        }
    }

    /// Keeps what `act` changes here; true when it is the plugin's to hear
    /// of too.
    pub fn apply(&mut self, act: &Act) -> bool {
        match act {
            // An empty key is a text area's caret moving: nothing to keep.
            Act::Local { key, .. } if key.is_empty() => false,
            Act::Local { key, value } => {
                self.open.insert(key.clone(), *value);
                false
            }
            Act::Edit { id, value } => {
                self.drafts.insert(id.clone(), value.clone());
                true
            }
            Act::Set { id, value } => {
                // A choice closes the list it was made in and shows until the
                // plugin settles on a value of its own; a seek bar let go
                // shows the plugin's position again.
                self.picked.insert(id.clone(), value.clone());
                self.open.remove(&format!("open:{id}"));
                self.open.remove(&format!("seek:{id}"));
                true
            }
        }
    }

    fn shown(&self, key: &str) -> Option<usize> {
        self.open.get(key).copied()
    }

    /// What a cell shows as its value: the text typed into it, else what the
    /// window holds for it, else the plugin's.
    fn value<'a>(&'a self, cell: &'a Cell) -> &'a str {
        self.drafts
            .get(&cell.id)
            .or_else(|| self.bound.get(&cell.id))
            .map_or(cell.value.as_str(), String::as_str)
    }

    /// What a select, a row of choices or a slider shows: what the window
    /// holds for the cell, else what was chosen in it, else the plugin's.
    fn choice<'a>(&'a self, cell: &'a Cell) -> &'a str {
        self.bound
            .get(&cell.id)
            .or_else(|| self.picked.get(&cell.id))
            .map_or(cell.value.as_str(), String::as_str)
    }

    /// Whether a toggle shows on.
    fn checked(&self, cell: &Cell) -> bool {
        self.bound
            .get(&cell.id)
            .or_else(|| self.picked.get(&cell.id))
            .map_or(cell.checked, |value| value == "true")
    }

    /// A plugin drew `tree` again over `before`: a pick it answered (the
    /// cell's value moved) or lost (the cell went) is the plugin's from now
    /// on; one it left alone stays shown.
    pub fn settle_picks(&mut self, before: Option<&Tree>, tree: &Tree) {
        let held = |tree: &Tree, id: &str| {
            tree.cells()
                .into_iter()
                .find(|cell| cell.id == id && picks(cell.kind))
                .map(|cell| match cell.kind {
                    Kind::Toggle => cell.checked.to_string(),
                    _ => cell.value.clone(),
                })
        };
        self.picked.retain(|id, picked| {
            let now = held(tree, id);
            let then = before.and_then(|before| held(before, id));
            now.is_some() && now.as_deref() != Some(picked.as_str()) && now == then
        });
    }

    /// Settles the picks against `tree` once for each drawing the plugin makes.
    pub fn follow(&mut self, tree: &std::sync::Arc<Tree>) {
        if self
            .seen
            .as_ref()
            .is_some_and(|seen| std::sync::Arc::ptr_eq(seen, tree))
        {
            return;
        }
        let before = self.seen.replace(std::sync::Arc::clone(tree));
        self.settle_picks(before.as_deref(), tree);
    }
}

/// Whether a cell's kind holds a choice a person makes in it ([`Local::picked`]).
fn picks(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Select | Kind::Segmented | Kind::Dropdown | Kind::Toggle | Kind::Slider
    )
}

/// The pictures a plugin's image cells show, by `<plugin>\u{1f}<src>`, made
/// from the plugin's own files; one that couldn't be read is `None`.
pub type Images = BTreeMap<String, Option<image::Handle>>;

/// The key a picture is kept under.
pub fn image_key(plugin: &str, src: &str) -> String {
    format!("{plugin}\u{1f}{src}")
}

/// What drawing a tree reads besides the tree.
#[derive(Clone, Copy)]
pub struct Paint<'a> {
    pub look: Look<'a>,
    pub local: &'a Local,
    pub images: &'a Images,
    /// The plugin that drew it, whose pictures it may show.
    pub plugin: &'a str,
    /// Where it is drawn, which picks the native element a cell is drawn as
    /// there: a toast's words as a notice's, a dialog's as a dialog's.
    pub slot: yapfast_core::plugins::slots::Slot,
    /// The plugin's name, which its buttons among Yapfast's own say in their
    /// tooltips with the credits on (`plugin_credits`); empty otherwise.
    pub owner: &'a str,
}

type Sender<'a, M> = std::rc::Rc<dyn Fn(Act) -> M + 'a>;

/// Draws `tree`, its fields showing what `paint.local` keeps for them.
pub fn draw<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    tree: &'a Tree,
    message: impl Fn(Act) -> M + 'a,
) -> Element<'a, M> {
    let message: Sender<'a, M> = std::rc::Rc::new(message);
    rows_view(paint, &tree.rows, &message)
}

/// Draws some of a tree's rows, as [`draw`] draws them all: the pieces of a
/// settings page between its forms.
pub fn draw_rows<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    rows: &'a [Row],
    message: impl Fn(Act) -> M + 'a,
) -> Element<'a, M> {
    let message: Sender<'a, M> = std::rc::Rc::new(message);
    rows_view(paint, rows, &message)
}

/// One row's cells as [`draw`] lays them out, without its frame or its
/// indent: what a card drawn by its slot (an embed under a message) holds.
pub fn draw_row<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    line: &'a Row,
    message: impl Fn(Act) -> M + 'a,
) -> Element<'a, M> {
    let message: Sender<'a, M> = std::rc::Rc::new(message);
    row_cells(paint, line, &message)
}

/// One cell as [`draw`] draws it in its row, with nothing around it: a
/// picture before a dialog's title.
pub fn draw_cell<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    message: impl Fn(Act) -> M + 'a,
) -> Element<'a, M> {
    let message: Sender<'a, M> = std::rc::Rc::new(message);
    cell_view(paint, cell, &message)
}

fn rows_view<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    lines: &'a [Row],
    message: &Sender<'a, M>,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    let mut rows = column![].spacing(6).width(Length::Fill);
    for (at, line) in lines.iter().enumerate() {
        let mut drawn = row_cells(paint, line, message);
        // In a notice no row is a card: Yapfast's notices are one strip,
        // and a card in them read as a box in a box.
        if line.framed && !matches!(paint.slot, Slot::Toast | Slot::Banner) {
            // A card on whatever it lies on (a settings page's card, a
            // dialog, a toast): a wash over that ground and a hairline
            // round it, so it shows on every one of them.
            let (ground, edge) = (theme.wash(0.04), theme.line);
            drawn = container(drawn)
                .padding(12)
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(ground.into()),
                    border: style::edge(edge, 8.0),
                    ..container::Style::default()
                })
                .into();
        } else if line.indent > 0 {
            let indent = f32::from(line.indent.min(3)) * 16.0;
            drawn = row![Space::new().width(indent), drawn].into();
        }
        // Settings' rhythm: a group's caption, a setting's row and a row of
        // end buttons stand further from what is over them.
        let above = if at == 0 { 0.0 } else { room_above(line) };
        if above > 0.0 {
            drawn = container(drawn)
                .padding(iced::Padding {
                    top: above,
                    ..iced::Padding::ZERO
                })
                .width(Length::Fill)
                .into();
        }
        rows = rows.push(drawn);
    }
    rows.into()
}

/// A row's cells, laid out as [`rows_view`] says.
fn row_cells<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    line: &'a Row,
    message: &Sender<'a, M>,
) -> Element<'a, M> {
    {
        // A row's cells sit side by side while they fit, and the ones that
        // don't move to a line of their own: every cell keeps its natural
        // width, so a narrow card stacks a row rather than crushing its text
        // into a column a letter wide. A container takes the row's width.
        let wide = line.cells.iter().any(|cell| wide(cell.kind) || cell.fill);
        // A field in a row with a drop-down wears the drop-down's face.
        let with_drop = line.cells.iter().any(|cell| cell.kind == Kind::Dropdown);
        let cell_of = |cell: &'a Cell| {
            if with_drop && cell.kind == Kind::Input {
                input(paint, cell, message, true)
            } else {
                cell_view(paint, cell, message)
            }
        };
        let drawn: Element<'a, M> = if let Some(stretched) = beside_small(line) {
            // One cell that takes the room (a search field, a grid of lines,
            // a list) among small ones (a picture, a button, a select): side
            // by side, the small ones at their own width and the one taking
            // the rest, as an activity's art beside its lines or a search
            // field with its button.
            let mut cells = row![]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill);
            for (index, cell) in line.cells.iter().enumerate() {
                let drawn = cell_of(cell);
                cells = cells.push(if index == stretched {
                    container(drawn).width(Length::Fill).into()
                } else {
                    drawn
                });
            }
            cells.into()
        } else if wide {
            let mut cells = column![].spacing(6).width(Length::Fill);
            for cell in &line.cells {
                cells = cells.push(cell_view(paint, cell, message));
            }
            cells.into()
        } else {
            // The cells marked `end` sit together at the row's end, as a
            // dialog's buttons do; the rest wrap from its start.
            let mut cells = row![]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill);
            let mut ends = row![].spacing(8).align_y(Alignment::Center);
            let mut any_end = false;
            for cell in &line.cells {
                if cell.end {
                    ends = ends.push(cell_of(cell));
                    any_end = true;
                } else {
                    cells = cells.push(cell_of(cell));
                }
            }
            let start: Element<'a, M> = if line.center {
                // Centred: the cells' own widths, in the middle of the row.
                let mut centred = row![].spacing(8).align_y(Alignment::Center);
                for cell in line.cells.iter().filter(|cell| !cell.end) {
                    centred = centred.push(cell_of(cell));
                }
                container(centred).center_x(Length::Fill).into()
            } else {
                cells.wrap().vertical_spacing(6).into()
            };
            if any_end {
                row![container(start).width(Length::Fill), ends]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill)
                    .into()
            } else {
                start
            }
        };
        drawn
    }
}

/// The room a row takes over the 6 px between rows: 10 more over a group's
/// caption, 6 over a setting's row (a described toggle's too), 6 over a row
/// of buttons at its end, as a dialog's are.
fn room_above(line: &Row) -> f32 {
    let Some(first) = line.cells.first() else {
        return 0.0;
    };
    match first.kind {
        Kind::Caption => 10.0,
        Kind::Setting => 6.0,
        Kind::Toggle if !first.description.is_empty() => 6.0,
        _ if line.cells.iter().all(|cell| cell.end) => 6.0,
        _ => 0.0,
    }
}

/// Where the one cell that takes the room is in a row of it and small
/// cells only, which then sit beside it rather than under it.
fn beside_small(line: &Row) -> Option<usize> {
    let stretches = |cell: &Cell| {
        cell.kind == Kind::Input || cell.fill || (wide(cell.kind) && besides(cell.kind))
    };
    let small = |cell: &Cell| {
        matches!(
            cell.kind,
            Kind::Icon
                | Kind::Image
                | Kind::Button
                | Kind::Badge
                | Kind::Swatch
                | Kind::Spinner
                | Kind::Dropdown
                | Kind::Select
                | Kind::Segmented
                | Kind::Number
                | Kind::Link
        ) || (cell.kind == Kind::Toggle && cell.description.is_empty())
    };
    if line.cells.len() < 2 {
        return None;
    }
    let mut stretched = None;
    for (index, cell) in line.cells.iter().enumerate() {
        if stretches(cell) && stretched.is_none() {
            stretched = Some(index);
        } else if !small(cell) || cell.fill {
            return None;
        }
    }
    stretched
}

/// A wide cell that can stand beside small ones: not one that heads or
/// frames what's under it (tabs, a section, a setting's row).
fn besides(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Grid | Kind::List | Kind::Item | Kind::Table | Kind::Textarea
    )
}

/// A cell that takes its row's whole width rather than its own.
fn wide(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Tabs
            | Kind::Section
            | Kind::Grid
            | Kind::Table
            | Kind::Textarea
            | Kind::List
            | Kind::Setting
            | Kind::Item
            | Kind::Empty
    )
}

/// Draws `tree` on one line at its natural width, every row's cells after
/// each other: for the slots that hold only buttons (beside the composer, on
/// a message's hover bar), which sit in a row of Yapfast's own buttons and
/// must neither stretch nor be squeezed by it.
pub fn draw_inline<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    tree: &'a Tree,
    message: impl Fn(Act) -> M + 'a,
) -> Element<'a, M> {
    let message: Sender<'a, M> = std::rc::Rc::new(message);
    // As far apart as the row's own buttons: the composer's 6 px, the hover
    // bar's none, a call's 12.
    let gap = match paint.slot {
        Slot::Composer => 6,
        Slot::HoverBar => 0,
        Slot::CallActions => 12,
        Slot::AsideHeader => 8,
        _ => 4,
    };
    let mut cells = row![].spacing(gap).align_y(Alignment::Center);
    for cell in tree.rows.iter().flat_map(|line| &line.cells) {
        cells = cells.push(cell_view(paint, cell, &message));
    }
    cells.into()
}

/// The kit's icon for a button's `icon`, one of [`yapfast_core::plugins::ui::ICONS`].
pub fn kit_icon(name: &str) -> Option<crate::icons::Icon> {
    use crate::icons::Icon;
    Some(match name {
        "previous" => Icon::SkipBack,
        "shuffle" => Icon::Shuffle,
        "repeat" => Icon::Repeat,
        "repeat-one" => Icon::RepeatOne,
        "play" => Icon::Play,
        "pause" => Icon::Pause,
        "next" => Icon::SkipForward,
        "stop" => Icon::CircleStop,
        "volume" => Icon::Volume,
        "volume-off" => Icon::VolumeOff,
        "music" => Icon::Music,
        "star" => Icon::Star,
        "bell" => Icon::Bell,
        "pin" => Icon::Pin,
        "link" => Icon::Link,
        "download" => Icon::Download,
        "refresh" => Icon::Refresh,
        "search" => Icon::Search,
        "settings" => Icon::Settings,
        "inbox" => Icon::Inbox,
        "users" => Icon::Users,
        "user" => Icon::User,
        "message" => Icon::MessageCircle,
        "image" => Icon::Image,
        "clock" => Icon::Clock,
        "eye" => Icon::Eye,
        "eye-off" => Icon::EyeOff,
        "shield" => Icon::Shield,
        "file" => Icon::File,
        "sticker" => Icon::Sticker,
        "gif" => Icon::Gif,
        "trash" => Icon::Trash,
        "copy" => Icon::Copy,
        "pencil" => Icon::Pencil,
        "plus" => Icon::Plus,
        "check" => Icon::Check,
        "close" => Icon::X,
        "mic" => Icon::Mic,
        "hash" => Icon::Hash,
        "palette" => Icon::Palette,
        "history" => Icon::History,
        "ban" => Icon::Ban,
        "at" => Icon::AtSign,
        "calendar" => Icon::Calendar,
        "globe" => Icon::Globe,
        "smile" => Icon::Smile,
        "forward" => Icon::Forward,
        "bell-off" => Icon::BellOff,
        "pin-off" => Icon::PinOff,
        "folder" => Icon::Folder,
        "headphones" => Icon::Headphones,
        "mic-off" => Icon::MicOff,
        "crown" => Icon::Crown,
        "gamepad" => Icon::Gamepad,
        "platform-desktop" => Icon::PlatformDesktop,
        "platform-web" => Icon::PlatformWeb,
        "platform-mobile" => Icon::PlatformMobile,
        "platform-console" => Icon::PlatformConsole,
        "platform-vr" => Icon::PlatformVr,
        "lock" => Icon::Lock,
        "reply" => Icon::Reply,
        "translate" => Icon::Translate,
        "bold" => Icon::Bold,
        "italic" => Icon::Italic,
        "strikethrough" => Icon::Strikethrough,
        "code" => Icon::Code,
        "pencil-off" => Icon::PencilOff,
        "text-case" => Icon::TextCase,
        "bot" => Icon::Bot,
        "sparkles" => Icon::Sparkles,
        "chevron-left" => Icon::ChevronLeft,
        "chevron-right" => Icon::ChevronRight,
        "id" => Icon::Id,
        "external" => Icon::Link,
        "chain" => Icon::Chain,
        "arrows-left-right" => Icon::ArrowsLeftRight,
        _ => return None,
    })
}

/// One cell, with its tooltip when it has one.
fn cell_view<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    message: &Sender<'a, M>,
) -> Element<'a, M> {
    let drawn = cell_body(paint, cell, message);
    // An icon button says its tooltip itself, as Yapfast's do: a second one
    // round it would show both at once.
    let drawn = if cell.tooltip.is_empty()
        || (cell.kind == Kind::Button && kit_icon(&cell.icon).is_some())
    {
        drawn
    } else {
        tooltip(
            drawn,
            controls::tip(paint.look.theme, cell.tooltip.as_str()),
            tooltip::Position::Top,
        )
        .into()
    };
    private(cell, drawn)
}

/// A cell its plugin marked `private` under streamer mode's cover, by the
/// surface it names (what plugins mark private, unless it names another);
/// its tooltip goes under the cover with it.
fn private<'a, M: 'a>(cell: &Cell, drawn: Element<'a, M>) -> Element<'a, M> {
    use crate::privacy::Detail;
    let Some(surface) = cell.private.as_deref() else {
        return drawn;
    };
    let surface = Detail::from_key(surface).unwrap_or(Detail::Plugins);
    match crate::privacy::current().look(surface) {
        Some(look) => yapfast_iced_kit::widgets::cover::cover(drawn, look).into(),
        None => drawn,
    }
}

/// One cell, drawn for its kind alone.
#[expect(
    clippy::too_many_lines,
    reason = "one arm per kind of cell reads as the widget set's list"
)]
fn cell_body<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    message: &Sender<'a, M>,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    let ink = yapfast_plugin_api::text::colour(&cell.colour).map_or_else(
        || tone_colour(theme, cell.tone),
        |colour| readable(theme, crate::style::hex(colour)),
    );
    let set = {
        let message = message.clone();
        let id = cell.id.clone();
        move |value: String| {
            message(Act::Set {
                id: id.clone(),
                value,
            })
        }
    };
    // A notice's words are 15 px, as Yapfast's own notices' are.
    let strip = matches!(paint.slot, Slot::Toast | Slot::Banner);
    // A dialog's plain words are in the muted ink under its title, as
    // the body of Yapfast's own dialogs is (`form::note`).
    let words_ink =
        if paint.slot == Slot::Dialog && cell.tone == Tone::Normal && cell.colour.is_empty() {
            theme.muted
        } else {
            ink
        };
    match cell.kind {
        Kind::Text => marked(
            paint,
            cell,
            words_ink,
            prose_with_emoji(
                paint,
                cell,
                if strip { 15.0 } else { 14.0 },
                words_ink,
                false,
            ),
        ),
        Kind::Muted => marked(
            paint,
            cell,
            theme.muted,
            prose_with_emoji(paint, cell, 13.0, theme.muted, false),
        ),
        Kind::Heading => marked(
            paint,
            cell,
            ink,
            prose_with_emoji(paint, cell, 15.0, ink, true),
        ),
        // Settings' group heading (`form::heading`): 12 px bold capitals in
        // the muted ink, whatever case the plugin wrote.
        Kind::Caption => text(cell.text.to_uppercase())
            .size(12)
            .font(BOLD)
            .color(theme.muted)
            .into(),
        Kind::Title => text(cell.text.clone())
            .size(20)
            .font(BOLD)
            .color(ink)
            .into(),
        Kind::Code => {
            let ground = theme.sunken;
            container(
                text(cell.text.clone())
                    .size(13)
                    .font(iced::Font::MONOSPACE)
                    .color(ink),
            )
            .padding(8)
            .style(move |_| style::rounded(ground, 6))
            .into()
        }
        // A badge cell is a badge after a name: a coloured tone or colour
        // solid as the APP tag, normal and muted plain words; a ghost or
        // link face plain, a secondary one tinted.
        Kind::Badge => badge_face(
            paint.look,
            BadgeFace {
                words: &cell.text,
                ink,
                words_ink: None,
                look: match cell.variant {
                    Variant::Ghost | Variant::Link => yapfast_plugin_api::message::BadgeLook::Plain,
                    Variant::Primary | Variant::Danger | Variant::Success => {
                        yapfast_plugin_api::message::BadgeLook::Solid
                    }
                    Variant::Secondary => yapfast_plugin_api::message::BadgeLook::named(
                        "",
                        match cell.tone {
                            Tone::Normal => "normal",
                            Tone::Muted => "muted",
                            _ => "accent",
                        },
                        !cell.colour.is_empty(),
                    )
                    .unwrap_or_default(),
                },
                icon: kit_icon(&cell.icon),
                small: false,
            },
        ),
        Kind::Icon | Kind::Image => {
            let shown = picture(paint, cell);
            if cell.pressable() {
                pressable(paint, cell, shown, set(cell.id.clone()))
            } else {
                shown
            }
        }
        Kind::Tile => tile(paint, cell, cell.pressable().then(|| set(cell.id.clone()))),
        // A button that names one of Yapfast's icons draws it, its words the
        // tooltip, as the buttons of the row it is in: the composer's, the
        // hover bar's, a call's, or the kit's icon button elsewhere.
        Kind::Button => match kit_icon(&cell.icon) {
            Some(icon) => icon_cell(
                paint,
                cell,
                icon,
                ink,
                cell.enabled.then(|| set(cell.id.clone())),
            ),
            None => match paint.slot {
                // Among icon buttons, words are a ghost button as tall as
                // they are, never a filled box.
                Slot::Composer | Slot::HoverBar | Slot::CallActions | Slot::AsideHeader => {
                    container(
                        controls::action(
                            theme,
                            cell.text.clone(),
                            ActionKind::Ghost,
                            cell.enabled.then(|| set(cell.id.clone())),
                        )
                        .small(),
                    )
                    .height(32)
                    .align_y(Alignment::Center)
                    .into()
                }
                // Under a message, a bot card's button: the kit's small
                // button in the theme's `card-button` dress.
                Slot::Message if cell.variant != Variant::Link => card_button(
                    theme,
                    cell,
                    cell.enabled.then(|| set(cell.id.clone())),
                    logo(paint, cell),
                ),
                _ => action_button(
                    theme,
                    cell,
                    cell.small,
                    cell.enabled.then(|| set(cell.id.clone())),
                    logo(paint, cell),
                ),
            },
        },
        Kind::Link => link_words(theme, cell, cell.enabled.then(|| set(cell.id.clone()))),
        Kind::Toggle if !cell.description.is_empty() => {
            // Settings' own switch: the label, what it does under it, the
            // toggle at the end, and a click anywhere on it flips it.
            let checked = paint.local.checked(cell);
            let flip = set(if checked { "false" } else { "true" }.to_owned());
            form::switch(cell.text.as_str(), checked, cell.enabled.then_some(flip))
                .description(cell.description.as_str())
                .view(paint.look)
        }
        Kind::Setting => setting(paint, cell, message),
        Kind::Item => item(paint, cell, message),
        Kind::Empty => empty(paint, cell),
        Kind::Toggle => {
            let checked = paint.local.checked(cell);
            let on = Some(set(if checked { "false" } else { "true" }.to_owned()));
            let toggle = form::toggle(theme, checked, cell.enabled.then_some(on).flatten());
            labelled(theme, &cell.text, toggle)
        }
        Kind::Select => {
            // A plugin's own list, as buttons with the chosen one accented.
            let mut choices = row![].spacing(4).align_y(Alignment::Center);
            let value = paint.local.choice(cell);
            for option in &cell.options {
                let chosen = option == value;
                let on_press = cell.enabled.then(|| set(option.clone()));
                choices = choices.push(
                    button(text(option.clone()).size(13))
                        .padding([4, 8])
                        .on_press_maybe(on_press)
                        .style(controls::ink_style(
                            if chosen { theme.accent } else { theme.muted },
                            theme.text,
                        )),
                );
            }
            choices.into()
        }
        Kind::Segmented => {
            // Settings' row of choices: as wide as its options' words need,
            // never more than the kit's widest.
            let value = paint.local.choice(cell);
            let current = cell
                .options
                .iter()
                .position(|option| option == value)
                .unwrap_or(usize::MAX);
            let options: Vec<&str> = cell.options.iter().map(String::as_str).collect();
            let width = cell
                .options
                .iter()
                .map(|option| option.chars().count() as f32 * 8.0 + 32.0)
                .sum::<f32>()
                .clamp(120.0, SEGMENTED_WIDTH);
            let names = cell.options.clone();
            let enabled = cell.enabled;
            let choices = controls::choices_within(theme, &options, current, width, move |index| {
                set(if enabled {
                    names.get(index).cloned().unwrap_or_default()
                } else {
                    value_of(&names, current)
                })
            });
            labelled_above(
                theme,
                &cell.text,
                container(choices).width(Length::Fixed(width)).into(),
            )
        }
        Kind::Dropdown => {
            let key = format!("open:{}", cell.id);
            let open = paint.local.shown(&key) == Some(1);
            let value = paint.local.choice(cell);
            let current = cell.options.iter().position(|option| option == value);
            let options = cell.options.clone();
            let toggle = message(Act::Local {
                key,
                value: usize::from(!open),
            });
            let pick = {
                let options = options.clone();
                move |index: usize| set(options.get(index).cloned().unwrap_or_default())
            };
            // Each option's picture, once the window has it.
            let pictures = cell
                .icons
                .iter()
                .map(|src| {
                    paint
                        .images
                        .get(&image_key(paint.plugin, src))
                        .cloned()
                        .flatten()
                })
                .collect();
            let list = form::dropdown(options, current, open, toggle, pick)
                .width(if cell.fill {
                    Length::Fill
                } else if cell.icons.is_empty() {
                    Length::Fixed(FIELD_WIDTH)
                } else {
                    Length::Fixed(PICTURED_FIELD_WIDTH)
                })
                .enabled(cell.enabled)
                .pictures(pictures)
                .view(paint.look);
            labelled_above(theme, &cell.text, list)
        }
        Kind::Input => input(paint, cell, message, false),
        Kind::Number => number(paint, cell, message),
        Kind::Textarea => {
            let Some(draft) = paint.local.areas.get(&cell.id) else {
                // Not made yet: the plugin's text, until the next frame.
                return prose(theme, &cell.value, 14.0, theme.muted, false);
            };
            let id = cell.id.clone();
            let message = message.clone();
            let colors = crate::field::Colors {
                ground: theme.sunken,
                text: if cell.enabled {
                    theme.text
                } else {
                    theme.muted
                },
                placeholder: theme.muted,
                selection: theme.selection,
            };
            let field = crate::field::Field::new(
                draft,
                iced::widget::Id::from(format!("plugin-area-{id}")),
                String::new(),
                move |event| match event {
                    crate::field::Event::Edited(text, _) => message(Act::Edit {
                        id: id.clone(),
                        value: text,
                    }),
                    _ => message(Act::Local {
                        key: String::new(),
                        value: 0,
                    }),
                },
                colors,
            )
            .enabled(cell.enabled)
            .breaks()
            .size(14.0)
            .line_height(20.0)
            .lines(4.0)
            .padding(iced::Padding::from([8.0, 10.0]))
            .radius(6.0)
            .animated_ring(style::faded(theme.accent, 0.8), theme.reduced_motion);
            let sunken = theme.sunken;
            let area = container(field)
                .width(Length::Fill)
                .style(move |_| style::rounded(sunken, 6));
            labelled_above(theme, &cell.text, area.into())
        }
        Kind::Color => colour(paint, cell, message),
        Kind::Swatch => {
            let shown = yapfast_plugin_api::text::colour(&cell.colour)
                .map_or(theme.faint, crate::style::hex);
            let edge = theme.line;
            let square = container(Space::new())
                .width(14)
                .height(14)
                .style(move |_| container::Style {
                    background: Some(shown.into()),
                    border: iced::Border {
                        radius: 4.0.into(),
                        width: 1.0,
                        color: edge,
                    },
                    ..container::Style::default()
                });
            if cell.text.is_empty() {
                square.into()
            } else {
                row![square, prose(theme, &cell.text, 14.0, theme.text, false)]
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .into()
            }
        }
        Kind::Slider => {
            let span = (cell.max - cell.min).max(f32::EPSILON);
            let position =
                ((paint.local.choice(cell).parse::<f32>().unwrap_or(cell.min) - cell.min) / span)
                    .clamp(0.0, 1.0);
            const STEPS: u32 = 1000;
            let current = (position * STEPS as f32).round() as u32;
            let (min, max) = (f64::from(cell.min), f64::from(cell.max));
            let label = cell.text.clone();
            let message = message.clone();
            let id = cell.id.clone();
            // The plugin's own number, not the share of the track: a slider
            // from 0 to 10 at 6 says 6.
            let shown = trim(min + (max - min) * f64::from(position));
            container(
                controls::slider(label, current, STEPS, move |chosen| {
                    let value = min + (max - min) * f64::from(chosen) / f64::from(STEPS);
                    message(Act::Set {
                        id: id.clone(),
                        value: trim(value),
                    })
                })
                .shown(shown)
                .mark(false)
                .view(theme),
            )
            .width(if cell.fill {
                Length::Fill
            } else {
                Length::Fixed(SLIDER_WIDTH)
            })
            .into()
        }
        Kind::Progress => progress(paint, cell, message),
        Kind::Spinner => spinner(theme, &cell.text, ink),
        Kind::Divider => {
            let line = theme.line;
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fixed(1.0))
                .style(move |_| style::fill(line))
                .into()
        }
        Kind::Spacer => Space::new().width(Length::Fixed(8.0)).into(),
        // The settings page draws the form in its place
        // (`settings/pages/plugins.rs`); anywhere else it is nothing.
        Kind::SettingsForm => Space::new().into(),
        Kind::List => {
            let mut items = column![].spacing(4).width(Length::Fill);
            for (index, item) in cell.items.iter().enumerate() {
                let mark = if cell.ordered {
                    format!("{}.", index + 1)
                } else {
                    "\u{2022}".to_owned()
                };
                items = items.push(
                    row![
                        text(mark)
                            .size(14)
                            .color(theme.muted)
                            .width(Length::Fixed(22.0)),
                        container(prose(theme, item, 14.0, ink, false)).width(Length::Fill),
                    ]
                    .spacing(4),
                );
            }
            items.into()
        }
        Kind::Table => table(theme, cell, ink),
        Kind::Tabs => tabs(paint, cell, message),
        Kind::Section => section(paint, cell, message),
        Kind::Grid => {
            let columns = usize::from(cell.columns.max(1));
            let mut grid = column![].spacing(8).width(Length::Fill);
            for chunk in cell.cells.chunks(columns) {
                let mut line = row![].spacing(8).width(Length::Fill);
                for inner in chunk {
                    line = line.push(
                        container(cell_view(paint, inner, message))
                            .width(Length::FillPortion(1))
                            .align_x(if inner.end {
                                Alignment::End
                            } else {
                                Alignment::Start
                            })
                            .clip(true),
                    );
                }
                // A short last line keeps its cells the width of the rest.
                for _ in chunk.len()..columns {
                    line = line.push(Space::new().width(Length::FillPortion(1)));
                }
                grid = grid.push(line);
            }
            grid.into()
        }
    }
}

/// Words with one of Yapfast's icons before them, when the cell names one:
/// in its tone (the secondary ink for a plain one), a little larger than
/// the words, as a row's icon is; in a notice, the notice's own mark, 18 px
/// in the accent, 12 px from the words.
fn marked<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    ink: Color,
    words: Element<'a, M>,
) -> Element<'a, M> {
    let Some(icon) = kit_icon(&cell.icon) else {
        return words;
    };
    let theme = paint.look.theme;
    let plain = cell.tone == Tone::Normal && cell.colour.is_empty();
    let (size, gap, ink) = if matches!(paint.slot, Slot::Toast | Slot::Banner) {
        (
            crate::banners::LEAD,
            12,
            if plain { theme.accent } else { ink },
        )
    } else {
        (16, 6, if plain { theme.secondary } else { ink })
    };
    row![paint.look.glyph(icon, size, ink), words]
        .spacing(gap)
        .align_y(Alignment::Center)
        .into()
}

/// A setting's row: its label (15 px) and what it does under it (13 px,
/// muted) taking the room there is, and its controls at the end, centred
/// against the words, a button among them drawn small, as Settings' rows
/// put theirs.
fn setting<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    message: &Sender<'a, M>,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    let mut words = column![
        text(cell.text.clone())
            .size(15)
            .color(if cell.enabled {
                theme.text
            } else {
                theme.muted
            })
            .wrapping(text::Wrapping::WordOrGlyph)
    ]
    .spacing(4)
    .width(Length::Fill);
    if !cell.description.is_empty() {
        words = words.push(form::note(theme, cell.description.clone()));
    }
    let mut controls = row![].spacing(8).align_y(Alignment::Center);
    for inner in &cell.cells {
        controls = controls.push(trailing(paint, inner, message));
    }
    row![words, controls]
        .spacing(16)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

/// One row of a list: its picture (32 px with a line under its name, else
/// 24), its name (15 px) and what's under it (13 px, muted) taking the room
/// there is, and its actions at the end. With an id the whole row is a
/// button, lit under the pointer and while chosen.
fn item<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    message: &Sender<'a, M>,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    // `small` is a player's compact row: 14 px semibold over 12 px lines,
    // on one line each and cut short, as Vencord's and Discord's are.
    let compact = cell.small;
    let side = cell.width.unwrap_or(if cell.description.is_empty() {
        24.0
    } else {
        32.0
    });
    let (name_size, line_size) = if compact { (14, 12) } else { (15, 13) };
    let one_line = if compact {
        text::Wrapping::None
    } else {
        text::Wrapping::WordOrGlyph
    };
    let mut words = column![
        text(cell.text.clone())
            .size(name_size)
            // Semibold, as a list's names are (the friends list's).
            .font(crate::fonts::SEMIBOLD)
            .color(if cell.enabled {
                theme.text
            } else {
                theme.muted
            })
            .wrapping(one_line)
    ]
    .spacing(if compact { 0 } else { 2 })
    .width(Length::Fill)
    .clip(compact);
    // Each line of the description is a line of its own.
    for line in cell
        .description
        .lines()
        .filter(|line| !line.trim().is_empty())
    {
        words = words.push(
            text(line.to_owned())
                .size(line_size)
                .color(if compact {
                    theme.secondary
                } else {
                    theme.muted
                })
                .wrapping(one_line),
        );
    }
    let mut line = row![]
        .spacing(if compact { 8 } else { 12 })
        .align_y(Alignment::Center);
    // A row given a picture size keeps its picture's box even without one
    // (its name's initial), so a list of servers with and without icons
    // lines up.
    if !cell.src.is_empty() || cell.width.is_some() {
        let shown = drawn(paint, cell, &cell.src, cell.crop, (side, side))
            .unwrap_or_else(|| initial(theme, cell, side));
        // `hover_src`: the picture shown large while the pointer rests on
        // the small one, as a player's album art.
        let large = (!cell.hover_src.is_empty())
            .then(|| drawn(paint, cell, &cell.hover_src, None, (LARGE, LARGE)))
            .flatten();
        line = line.push(match large {
            Some(large) => tooltip(
                shown,
                container(large)
                    .padding(4)
                    .style(controls::menu_panel(theme)),
                tooltip::Position::Top,
            )
            .into(),
            None => shown,
        });
    }
    line = line.push(words);
    let mut controls = row![].spacing(4).align_y(Alignment::Center);
    for inner in &cell.cells {
        controls = controls.push(trailing(paint, inner, message));
    }
    line = line.push(controls);
    if !cell.pressable() {
        return container(line).padding([4, 0]).width(Length::Fill).into();
    }
    let press = {
        let message = message.clone();
        let id = cell.id.clone();
        cell.enabled.then(|| {
            message(Act::Set {
                id: id.clone(),
                value: id,
            })
        })
    };
    let (hover, active) = (theme.row_hover, theme.active);
    let selected = cell.selected;
    button(line)
        .padding([6, 8])
        .width(Length::Fill)
        .on_press_maybe(press)
        .style(move |_, status| {
            let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if selected {
                    Some(active.into())
                } else {
                    lit.then(|| hover.into())
                },
                border: iced::Border::default().rounded(6),
                ..button::Style::default()
            }
        })
        .into()
}

/// How large a list row's picture shows while the pointer rests on it.
const LARGE: f32 = 220.0;

/// A list row's picture until it comes (or when it never will): Yapfast's
/// own avatar without a picture (`pictures::initial_face`), its name's first
/// letter in white on the tint its name picks, round when the picture would
/// be, else with a server icon's corners.
fn initial<'a, M: Clone + 'a>(theme: &Theme, cell: &'a Cell, side: f32) -> Element<'a, M> {
    let name = cell
        .text
        .trim_start_matches(['#', '@'])
        .trim_start_matches(|character: char| !character.is_alphanumeric());
    let radius = if cell.round {
        side / 2.0
    } else {
        (side * 0.3).round()
    };
    crate::pictures::initial_face(theme, name, &person_key(cell, name), side, radius, 1.0)
}

/// What a placeholder's tint is keyed on, so one person is one colour in
/// every row and plugin, as a member is in Yapfast's own lists: the id in
/// the picture's address (an avatar's, a server icon's), else one in the
/// cell's own id (`open.123`), else the name's first word, never the whole
/// of a row's words ("bo left", "bo changed status").
fn person_key(cell: &Cell, name: &str) -> String {
    let snowflake = |text: &str| {
        text.split(|character: char| !character.is_ascii_digit())
            .find(|run| (15..=21).contains(&run.len()))
            .map(str::to_owned)
    };
    let path = cell.src.split(['?', '#']).next().unwrap_or_default();
    let segments: Vec<&str> = path.split('/').collect();
    // `/guilds/<server>/users/<person>/avatars/`: the person, not the server.
    let after = |word: &str| {
        segments
            .iter()
            .position(|segment| *segment == word)
            .and_then(|at| segments.get(at + 1))
            .and_then(|next| snowflake(next))
    };
    [
        "users",
        "avatars",
        "icons",
        "role-icons",
        "banners",
        "emojis",
    ]
    .iter()
    .find_map(|word| after(word))
    .or_else(|| snowflake(&cell.id))
    .unwrap_or_else(|| {
        name.split_whitespace()
            .next()
            .unwrap_or(name)
            .trim_matches(|character: char| !character.is_alphanumeric())
            .to_owned()
    })
}

/// What a list shows with nothing in it, centred: its icon (40 px, faint),
/// what isn't there (16 px, semibold) and what to do about it (14 px,
/// muted), as Voice's camera preview says it's off.
fn empty<'a, M: Clone + 'a>(paint: Paint<'a>, cell: &'a Cell) -> Element<'a, M> {
    let theme = paint.look.theme;
    let mut shown = column![]
        .spacing(6)
        .align_x(Alignment::Center)
        .width(Length::Fill);
    if let Some(icon) = kit_icon(&cell.icon) {
        shown = shown.push(paint.look.glyph(icon, 40, theme.faint));
        shown = shown.push(Space::new().height(4));
    }
    if !cell.text.is_empty() {
        shown = shown.push(
            text(cell.text.clone())
                .size(16)
                .font(crate::fonts::SEMIBOLD)
                .color(theme.text)
                .align_x(Alignment::Center),
        );
    }
    if !cell.description.is_empty() {
        shown = shown.push(
            text(cell.description.clone())
                .size(14)
                .color(theme.muted)
                .align_x(Alignment::Center)
                .width(Length::Fill),
        );
    }
    container(shown)
        .padding([24, 16])
        .width(Length::Fill)
        .into()
}

/// A button showing one of Yapfast's icons, drawn by the builder of the row
/// it sits in, so it is that row's own: beside the composer as the GIF and
/// emoji buttons (32 px, a 22 px glyph), on the hover bar as Reply (32 px, 20),
/// in a call as Mute (52 px round, its glyph in the text's ink), elsewhere the
/// kit's icon button, `width` sizing it. Chosen, its glyph takes its tone
/// (the text's ink in the composer and on the hover bar, as a picker's
/// button while its picker is open; the accent elsewhere), or in a call the
/// live wash Yapfast's camera button has while on.
fn icon_cell<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    icon: crate::icons::Icon,
    ink: Color,
    press: Option<M>,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    let plain = cell.tone == Tone::Normal && cell.colour.is_empty();
    let lit = match paint.slot {
        _ if !plain => ink,
        Slot::Composer | Slot::HoverBar => theme.text,
        _ => theme.accent,
    };
    // One tooltip, as Yapfast's own buttons have: the cell's tooltip, else
    // its words; with the credits on, among Yapfast's own buttons, whose it
    // is too.
    let said = if cell.tooltip.is_empty() {
        &cell.text
    } else {
        &cell.tooltip
    };
    let label: String = match paint.slot {
        Slot::Composer | Slot::HoverBar | Slot::CallActions | Slot::AsideHeader
            if !paint.owner.is_empty() =>
        {
            format!(
                "{said} \u{b7} {}",
                crate::plugin_slots::credit_line(paint.owner)
            )
        }
        _ => said.clone(),
    };
    match paint.slot {
        Slot::Composer => crate::composer::composer_face(
            paint.look,
            icon,
            label,
            crate::composer::COMPOSER_GLYPH,
            if cell.selected { lit } else { theme.secondary },
            press,
        ),
        Slot::HoverBar => {
            let shown = crate::message::hover_bar::bar_button(paint.look, icon, label, press);
            if cell.selected { shown.ink(lit) } else { shown }.into()
        }
        Slot::CallActions => controls::round_button(
            paint.look.glyph(icon, controls::ROUND_GLYPH, theme.text),
            label,
            if cell.selected {
                style::faded(theme.live, 0.22)
            } else {
                theme.raised
            },
            theme,
            press,
        ),
        // In the head of a room in split view, as its own More and Close
        // are: the tooltip under it.
        Slot::AsideHeader => {
            let shown = paint.look.icon_button(icon, label, press).below();
            if cell.selected { shown.ink(lit) } else { shown }.into()
        }
        _ => {
            let mut shown = paint.look.icon_button(icon, label, press);
            // `width` sizes it (its glyph three quarters of that), as a
            // player's 32 px buttons.
            if let Some(side) = cell.width {
                shown = shown.size(side, (side * 0.75).round() as u32);
            }
            if cell.selected {
                shown = shown.ink(lit);
            }
            shown.into()
        }
    }
}

/// A control at a row's end: a button there is drawn small.
fn trailing<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    message: &Sender<'a, M>,
) -> Element<'a, M> {
    if cell.kind == Kind::Button && kit_icon(&cell.icon).is_none() {
        let message = message.clone();
        let id = cell.id.clone();
        let press = cell.enabled.then(|| {
            message(Act::Set {
                id: id.clone(),
                value: id,
            })
        });
        let drawn = action_button(paint.look.theme, cell, true, press, logo(paint, cell));
        if cell.tooltip.is_empty() {
            return drawn;
        }
        return tooltip(
            drawn,
            controls::tip(paint.look.theme, cell.tooltip.as_str()),
            tooltip::Position::Top,
        )
        .into();
    }
    cell_view(paint, cell, message)
}

/// A progress bar, its label over it: 200 px, or its row's width with
/// `fill`; 6 px tall, or 3 with `small`, as a player's seek bar, whose fill is
/// the text's ink rather than the accent. With an id it can be seeked: a
/// drag moves it at once and the plugin hears where it was let go.
fn progress<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    message: &Sender<'a, M>,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    let ink = tone_colour(theme, cell.tone);
    let thick = if cell.small { 3.0 } else { 6.0 };
    let width = if cell.fill {
        Length::Fill
    } else {
        Length::Fixed(200.0)
    };
    let fill = match cell.tone {
        Tone::Normal if cell.small => theme.text,
        Tone::Normal => theme.accent,
        _ => ink,
    };
    // A thin bar's rest is a wash that shows on any ground (the sidebar's,
    // a card's), as Discord's seek bar track.
    let ground = if cell.small {
        theme.wash(0.16)
    } else {
        theme.sunken
    };
    let seek_key = format!("seek:{}", cell.id);
    let at = paint
        .local
        .shown(&seek_key)
        .map(|held| held as f32)
        .unwrap_or_else(|| cell.value.parse::<f32>().unwrap_or(cell.min))
        .clamp(cell.min, cell.max);
    let bar: Element<'a, M> = if cell.id.is_empty() {
        let span = (cell.max - cell.min).max(f32::EPSILON);
        let done = ((at - cell.min) / span).clamp(0.0, 1.0);
        let filled = (done * 1000.0).round() as u16;
        // A share of 0 is no share in iced: a child with FillPortion(0) is
        // laid out first and takes the whole row, so a full bar drew empty
        // and an empty one full. Each part is there only with a share.
        let mut parts = row![];
        if filled > 0 {
            parts = parts.push(
                container(Space::new())
                    .width(Length::FillPortion(filled))
                    .height(Length::Fixed(thick))
                    .style(move |_| style::rounded(fill, thick / 2.0)),
            );
        }
        if filled < 1000 {
            parts = parts.push(Space::new().width(Length::FillPortion(1000 - filled)));
        }
        container(parts)
            .width(width)
            .height(Length::Fixed(thick))
            .style(move |_| style::rounded(ground, thick / 2.0))
            .into()
    } else {
        let (moved, released) = (message.clone(), message.clone());
        let id = cell.id.clone();
        let let_go = released(Act::Set {
            id: id.clone(),
            value: trim(f64::from(at)),
        });
        iced::widget::slider(cell.min..=cell.max, at, move |value: f32| {
            moved(Act::Local {
                key: format!("seek:{id}"),
                value: value.max(0.0).round() as usize,
            })
        })
        .on_release(let_go)
        .step(1.0_f32)
        .width(width)
        .height(12.0)
        .style(move |_, status| {
            let lit = !matches!(status, iced::widget::slider::Status::Active);
            iced::widget::slider::Style {
                rail: iced::widget::slider::Rail {
                    backgrounds: (fill.into(), ground.into()),
                    width: thick,
                    border: iced::Border::default().rounded(thick / 2.0),
                },
                handle: iced::widget::slider::Handle {
                    shape: iced::widget::slider::HandleShape::Circle {
                        radius: if lit { 6.0 } else { 0.0 },
                    },
                    background: fill.into(),
                    border_width: 0.0,
                    border_color: Color::TRANSPARENT,
                },
            }
        })
        .into()
    };
    if cell.text.is_empty() {
        bar
    } else {
        column![text(cell.text.clone()).size(12).color(theme.muted), bar]
            .spacing(4)
            .width(width)
            .into()
    }
}

/// A button in its face ([`Variant`]), small when `small` says: the kit's
/// own, so it reads as Yapfast's buttons beside it.
fn action_button<'a, M: Clone + 'a>(
    theme: &Theme,
    cell: &'a Cell,
    small: bool,
    press: Option<M>,
    logo: Option<image::Handle>,
) -> Element<'a, M> {
    let kind = match cell.variant {
        Variant::Link => return link_words(theme, cell, press),
        Variant::Primary => ActionKind::Primary,
        Variant::Secondary => ActionKind::Plain,
        Variant::Danger => ActionKind::Danger,
        Variant::Ghost => ActionKind::Ghost,
        Variant::Success => ActionKind::Success,
    };
    let mut action = controls::action(theme, cell.text.clone(), kind, press);
    if let Some(logo) = logo {
        action = action.icon(logo);
    }
    if small {
        action.small().into()
    } else {
        action.into()
    }
}

/// A button under a message, as a bot card's buttons are
/// (`components::card_button`): small, in the theme's `card-button` dress.
fn card_button<'a, M: Clone + 'a>(
    theme: &Theme,
    cell: &'a Cell,
    press: Option<M>,
    logo: Option<image::Handle>,
) -> Element<'a, M> {
    let kind = match cell.variant {
        Variant::Primary => ActionKind::Primary,
        Variant::Danger => ActionKind::Danger,
        Variant::Ghost => ActionKind::Ghost,
        Variant::Success => ActionKind::Success,
        Variant::Secondary | Variant::Link => ActionKind::Plain,
    };
    let mut action = controls::action(theme, cell.text.clone(), kind, press);
    if let Some(logo) = logo {
        action = action.icon(logo);
    }
    action.surface(theme, "card-button").small().into()
}

/// The picture a button wears before its words, once it has come: a
/// service's logo on a link.
fn logo(paint: Paint<'_>, cell: &Cell) -> Option<image::Handle> {
    if cell.src.is_empty() {
        return None;
    }
    paint
        .images
        .get(&image_key(paint.plugin, &cell.src))
        .cloned()
        .flatten()
}

/// A link's words, or a button drawn as one: the accent's ink, lit under
/// the pointer.
fn link_words<'a, M: Clone + 'a>(
    theme: &Theme,
    cell: &'a Cell,
    press: Option<M>,
) -> Element<'a, M> {
    let accent = theme.accent;
    let lit = theme.text;
    button(
        text(cell.text.clone())
            .size(14)
            .color(accent)
            .wrapping(text::Wrapping::None),
    )
    .padding(0)
    .on_press_maybe(press)
    .style(controls::ink_style(accent, lit))
    .into()
}

/// How wide a field, a drop-down or a slider is drawn: wide enough to use,
/// narrow enough to sit beside another cell.
const SLIDER_WIDTH: f32 = 200.0;
/// The widest a row of choices draws.
const SEGMENTED_WIDTH: f32 = 420.0;

/// The option at `index`, or nothing: what a disabled row of choices sends
/// when pressed, which changes nothing.
fn value_of(options: &[String], index: usize) -> String {
    options.get(index).cloned().unwrap_or_default()
}
const FIELD_WIDTH: f32 = 200.0;
/// A drop-down with pictures, whose names start further in.
const PICTURED_FIELD_WIDTH: f32 = 260.0;

/// What a badge shows and how: its words (empty for an icon alone), its
/// colour, its words' own colour, its look and its icon.
pub struct BadgeFace<'w> {
    pub words: &'w str,
    pub ink: Color,
    pub words_ink: Option<Color>,
    pub look: yapfast_plugin_api::message::BadgeLook,
    pub icon: Option<crate::icons::Icon>,
    /// Beside a name in a list rather than on a message's author line: a
    /// platform mark is drawn 3 smaller there ([`Icon::platform_side`]).
    pub small: bool,
}

/// A plugin's badge drawn as one of Yapfast's own after a name: solid as
/// the APP tag (`looks::tag`, its words white or black, whichever reads on
/// its colour), tinted as a faint ground of its colour, or plain words in its
/// colour, 12 px semibold as the time is; an icon before the words, or alone
/// at 16 px as a role's icon beside a name.
pub fn badge_face<'a, M: 'a>(look: Look<'a>, face: BadgeFace<'_>) -> Element<'a, M> {
    use yapfast_plugin_api::message::BadgeLook;
    let BadgeFace {
        words,
        ink,
        words_ink,
        look: shape,
        icon,
        small,
    } = face;
    if words.is_empty() {
        return match icon {
            Some(icon) => look
                .glyph(icon, icon.platform_side(small).unwrap_or(16), ink)
                .into(),
            None => Space::new().into(),
        };
    }
    let words_ink = words_ink.unwrap_or(match shape {
        BadgeLook::Solid => on(ink),
        BadgeLook::Tint | BadgeLook::Plain => ink,
    });
    let shown: Element<'a, M> = match icon {
        Some(icon) => row![
            look.glyph(icon, 12, words_ink),
            text(words.to_owned()).color(words_ink).size(10).font(BOLD)
        ]
        .spacing(3)
        .align_y(Alignment::Center)
        .into(),
        None => text(words.to_owned()).into(),
    };
    match (shape, icon) {
        (BadgeLook::Plain, _) => match icon {
            Some(icon) => row![
                look.glyph(icon, 14, words_ink),
                text(words.to_owned())
                    .size(12)
                    .font(crate::fonts::SEMIBOLD)
                    .color(words_ink)
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .into(),
            None => text(words.to_owned())
                .size(12)
                .font(crate::fonts::SEMIBOLD)
                .color(words_ink)
                .into(),
        },
        (BadgeLook::Solid | BadgeLook::Tint, Some(_)) => {
            let fill = if shape == BadgeLook::Solid {
                ink
            } else {
                Color { a: 0.18, ..ink }
            };
            container(shown)
                .padding([0, 4])
                .height(16)
                .align_y(Alignment::Center)
                .style(move |_| style::rounded(fill, 4))
                .into()
        }
        (BadgeLook::Solid, None) => crate::looks::tag(text(words.to_owned()).color(words_ink), ink),
        (BadgeLook::Tint, None) => crate::looks::tag(
            text(words.to_owned()).color(words_ink),
            Color { a: 0.18, ..ink },
        ),
    }
}

/// White or black, whichever reads better on `ground`.
pub fn on(ground: Color) -> Color {
    let lum = |channel: f32| {
        if channel <= 0.039_28 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    let light = 0.2126 * lum(ground.r) + 0.7152 * lum(ground.g) + 0.0722 * lum(ground.b);
    // The luminance at which white and black read alike on it.
    if light > 0.179 {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

/// A control with its label before it, the label taking what the control
/// leaves and wrapping, so the control keeps its size however long it is.
/// A text field, on its sunken ground with no edge at rest as a dialog's and
/// a page's are, or, `beside_drop` a drop-down in its row, with the
/// drop-down's own face and 32 px, so the two read as one pair.
fn input<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    message: &Sender<'a, M>,
    beside_drop: bool,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    let set = {
        let message = message.clone();
        let id = cell.id.clone();
        move |value: String| {
            message(Act::Set {
                id: id.clone(),
                value,
            })
        }
    };
    let id = cell.id.clone();
    let value = paint.local.value(cell);
    let message = message.clone();
    let pressed = id.clone();
    let submitted = set(value.to_owned());
    // Yapfast's own field (`form::field`): on its sunken ground with
    // no edge at rest, as a dialog's and a page's are; only on the
    // plugin's settings page, whose cards can be the field's own
    // colour, a 1 px edge shows where it is.
    let field = if beside_drop {
        // The drop-down's face, from the theme's own tokens: its ground and
        // edge, the field's radius and focus ring, selection and hint.
        let (ground, edge) = (theme.active, theme.wash(0.06));
        let ring = theme.token_colour("focus-ring", theme.accent);
        let (ink, hint, selection) = (
            theme.text,
            theme.token_colour("placeholder", theme.muted),
            theme.token_colour("selection", theme.selection),
        );
        let radius = theme.surface_radius("field", 4.0);
        form::field(theme, format!("plugin-cell-{id}"), &cell.text, value)
            .size(theme.type_size("body", 14.0))
            .line_height(text::LineHeight::Absolute(20.0.into()))
            .padding([6.0, 12.0])
            .style(move |_, status| iced::widget::text_input::Style {
                background: ground.into(),
                border: iced::Border {
                    color: if matches!(status, iced::widget::text_input::Status::Focused { .. }) {
                        style::faded(ring, 0.8)
                    } else {
                        edge
                    },
                    width: 1.0,
                    radius: radius.into(),
                },
                icon: ink,
                placeholder: hint,
                value: ink,
                selection,
            })
    } else if paint.slot == Slot::SettingsPage {
        boxed_field(theme, format!("plugin-cell-{id}"), &cell.text, value)
    } else {
        form::field(theme, format!("plugin-cell-{id}"), &cell.text, value)
    };
    field
        .on_input(move |text| {
            message(Act::Edit {
                id: pressed.clone(),
                value: text,
            })
        })
        .on_submit(submitted)
        .width(Length::Fill)
        .into()
}

fn labelled<'a, M: Clone + 'a>(
    theme: &Theme,
    label: &str,
    control: Element<'a, M>,
) -> Element<'a, M> {
    if label.is_empty() {
        return control;
    }
    row![
        text(label.to_owned())
            .size(14)
            .color(theme.text)
            .width(Length::Fill)
            .wrapping(text::Wrapping::WordOrGlyph),
        control
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .into()
}

/// A control with its label over it, as the kit's forms put a field's.
fn labelled_above<'a, M: Clone + 'a>(
    theme: &Theme,
    label: &str,
    control: Element<'a, M>,
) -> Element<'a, M> {
    if label.is_empty() {
        return control;
    }
    column![
        text(label.to_owned())
            .size(12)
            .font(BOLD)
            .color(theme.muted),
        control
    ]
    .spacing(4)
    .into()
}

/// An icon or an image: the plugin's own picture once it is read, and until
/// then (or for a picture from the web, which the runtime fetches) its room
/// with its label. An icon cell that names one of Yapfast's icons and no
/// picture is that glyph, 16 px (or `width`), in its tone, the secondary
/// ink when plain, as a row's icon is.
fn picture<'a, M: Clone + 'a>(paint: Paint<'a>, cell: &'a Cell) -> Element<'a, M> {
    let square = cell.kind == Kind::Icon;
    if square
        && cell.src.is_empty()
        && let Some(icon) = kit_icon(&cell.icon)
    {
        let theme = paint.look.theme;
        let ink = if cell.tone == Tone::Normal && cell.colour.is_empty() {
            theme.secondary
        } else {
            yapfast_plugin_api::text::colour(&cell.colour)
                .map_or_else(|| tone_colour(theme, cell.tone), crate::style::hex)
        };
        let side = cell.width.unwrap_or(16.0).clamp(8.0, 64.0);
        return paint.look.glyph(icon, side as u32, ink).into();
    }
    let size = if square {
        (16.0, 16.0)
    } else {
        (
            cell.width.unwrap_or(IMAGE_WIDTH),
            cell.height.unwrap_or(IMAGE_HEIGHT),
        )
    };
    picture_at(paint, cell, size, !square)
}

/// [`picture`] at `size`, its placeholder saying the cell's words when
/// `worded` and the picture hasn't come.
fn picture_at<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    (width, height): (f32, f32),
    worded: bool,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    if let Some(shown) = drawn(paint, cell, &cell.src, cell.crop, (width, height)) {
        // Another picture, or another part of this one, while pointed at.
        let hover_src = if cell.hover_src.is_empty() {
            &cell.src
        } else {
            &cell.hover_src
        };
        let hover_crop = cell.hover_crop.or(if cell.hover_src.is_empty() {
            None
        } else {
            cell.crop
        });
        let hovers = !cell.hover_src.is_empty() || cell.hover_crop.is_some();
        if hovers && let Some(over) = drawn(paint, cell, hover_src, hover_crop, (width, height)) {
            // The hover picture replaces the first, never lies over it: a
            // sprite's clear pixels would show both frames at once.
            return Element::new(Swap {
                parts: [shown, over],
            });
        }
        return shown;
    }
    // A round picture that hasn't come (an avatar) is Yapfast's own
    // avatar without one, its initial on its tint, when it has a name.
    if cell.round && !cell.text.trim().is_empty() {
        return initial(theme, cell, width.min(height));
    }
    // A small picture that hasn't come (a role's icon beside its name, an
    // emoji in a line) leaves its room and draws nothing, as Yapfast's own
    // do, not a grey square with no meaning.
    if cell.kind != Kind::Tile && width.max(height) <= 48.0 {
        return Space::new().width(width).height(height).into();
    }
    // A wash that shows on whatever is under it: a card's ground, the
    // chat's, a dialog's.
    let ground = theme.wash(0.08);
    // A picture from the web that hasn't come yet says so, where the plugin
    // gave it no words of its own.
    let loading = !paint
        .images
        .contains_key(&image_key(paint.plugin, &cell.src))
        && matches!(
            yapfast_core::plugins::ui::source(&cell.src),
            Some(yapfast_core::plugins::ui::Source::Web { .. })
        );
    // A small box has no room for words: only its ground shows.
    let label = if !worded || width < 64.0 {
        String::new()
    } else if loading && cell.text.is_empty() {
        "Loading picture…".to_owned()
    } else {
        cell.text.clone()
    };
    // A round picture waits in a circle, as it will show.
    let radius = if cell.round {
        width.min(height) / 2.0
    } else {
        6.0
    };
    container(text(label).size(11).color(theme.muted))
        .width(width)
        .height(height)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .clip(true)
        .style(move |_| style::rounded(ground, radius))
        .into()
}

/// One picture of a cell, from `src`, cut to `crop`, at `size`, pixel-sharp
/// when the cell says; none until the picture is read.
fn drawn<'a, M: 'a>(
    paint: Paint<'a>,
    cell: &Cell,
    src: &str,
    crop: Option<[u32; 4]>,
    (width, height): (f32, f32),
) -> Option<Element<'a, M>> {
    let handle = paint.images.get(&image_key(paint.plugin, src))?.as_ref()?;
    // A picture of another shape than its box sits at the box's left, at the
    // size it fits to, as a picture in an embed does (not centred in a box
    // wider than it): the box only limits it.
    if cell.kind == Kind::Image
        && !cell.round
        && crop.is_none()
        && cell.hover_src.is_empty()
        && cell.hover_crop.is_none()
    {
        let mut shown = image(handle.clone())
            .width(Length::Shrink)
            .height(Length::Shrink)
            .expand(true)
            .content_fit(iced::ContentFit::Contain);
        if cell.pixelated {
            shown = shown.filter_method(image::FilterMethod::Nearest);
        }
        return Some(container(shown).max_width(width).max_height(height).into());
    }
    let mut shown = image(handle.clone())
        .width(width)
        .height(height)
        .content_fit(iced::ContentFit::Contain);
    if cell.pixelated {
        shown = shown.filter_method(image::FilterMethod::Nearest);
    }
    if cell.round {
        shown = shown.border_radius(width.min(height) / 2.0);
    } else if cell.kind == Kind::Item {
        shown = shown.border_radius(if cell.small { 4.0 } else { 8.0 });
    }
    if let Some([x, y, width, height]) = crop {
        shown = shown.crop(iced::Rectangle {
            x,
            y,
            width,
            height,
        });
    }
    Some(shown.into())
}

/// A picture made a button: pressing it reports the cell's id, and a chosen
/// one has an accent ring.
fn pressable<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    shown: Element<'a, M>,
    press: M,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    let (accent, hover) = (theme.accent, theme.row_hover);
    let selected = cell.selected;
    let shown = button(shown)
        .padding(2)
        .on_press_maybe(cell.enabled.then_some(press))
        .style(move |_, status| {
            let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: lit.then_some(iced::Background::Color(hover)),
                border: iced::Border {
                    color: if selected { accent } else { Color::TRANSPARENT },
                    width: if selected { 2.0 } else { 0.0 },
                    radius: 6.0.into(),
                },
                ..button::Style::default()
            }
        });
    if cell.tooltip.is_empty() {
        shown.into()
    } else {
        tooltip(
            shown,
            controls::tip(theme, cell.tooltip.clone()),
            tooltip::Position::Top,
        )
        .into()
    }
}

/// A badge's picture, `side` across: the cell's own picture once it is
/// read, else its icon (one of Yapfast's, in its tone), else its room.
pub fn badge_picture<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    side: f32,
) -> Element<'a, M> {
    if let Some(shown) = drawn(paint, cell, &cell.src, cell.crop, (side, side)) {
        return shown;
    }
    let theme = paint.look.theme;
    match kit_icon(&cell.icon) {
        Some(icon) => {
            let ink = yapfast_plugin_api::text::colour(&cell.colour)
                .map_or_else(|| tone_colour(theme, cell.tone), crate::style::hex);
            // A platform mark has its own size, centred in the badge's room.
            match icon.platform_side(false) {
                Some(own) => paint.look.glyph(icon, own, ink).boxed(side).into(),
                None => paint.look.glyph(icon, side as u32, ink).into(),
            }
        }
        None => Space::new().width(side).height(side).into(),
    }
}

/// The width a tile is when its cell gives none.
const TILE_WIDTH: f32 = 96.0;

/// A tile: its picture over its label, centred, in one card of a fixed
/// width, so a grid of them lines up; a button, on the chosen ground when
/// chosen, as the picker's chosen tab and a lit row are.
fn tile<'a, M: Clone + 'a>(paint: Paint<'a>, cell: &'a Cell, press: Option<M>) -> Element<'a, M> {
    let theme = paint.look.theme;
    let width = cell.width.unwrap_or(TILE_WIDTH);
    let side = cell.height.unwrap_or(width - 16.0).max(8.0);
    let label = text(cell.text.clone())
        .size(12)
        .color(if cell.selected {
            theme.text
        } else {
            theme.secondary
        })
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .wrapping(text::Wrapping::WordOrGlyph);
    let face: Element<'a, M> = match kit_icon(&cell.icon) {
        Some(icon) if cell.src.is_empty() => container(paint.look.glyph(
            icon,
            (side * 0.5).round().clamp(12.0, 64.0) as u32,
            if cell.selected {
                theme.text
            } else {
                theme.secondary
            },
        ))
        .center_x(width - 16.0)
        .center_y(side)
        .into(),
        _ => picture_at(paint, cell, (width - 16.0, side), false),
    };
    // A round picture chosen is ringed in the accent, as Yapfast's own
    // avatar choices are, with no ground behind it; any other tile's
    // choice is its lighter ground, as a picker tab's.
    let ringed = cell.round && cell.selected;
    let face: Element<'a, M> = if ringed {
        let accent = theme.accent;
        let ring = container(face).padding(2).style(move |_| container::Style {
            border: iced::Border {
                color: accent,
                width: 2.0,
                radius: ((width - 16.0).min(side) / 2.0 + 2.0).into(),
            },
            ..container::Style::default()
        });
        container(ring).center_x(width - 16.0).into()
    } else {
        face
    };
    let card = column![face, label]
        .spacing(6)
        .width(width - 8.0)
        .align_x(Alignment::Center);
    let (active, hover) = (theme.active, theme.row_hover);
    let selected = cell.selected && !ringed;
    let card = button(card)
        .padding(4)
        .width(width)
        .on_press_maybe(press.filter(|_| cell.enabled))
        .style(move |_, status| {
            let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if selected {
                    Some(active.into())
                } else {
                    lit.then(|| hover.into())
                },
                border: iced::Border::default().rounded(8),
                ..button::Style::default()
            }
        });
    if cell.tooltip.is_empty() {
        card.into()
    } else {
        tooltip(
            card,
            controls::tip(theme, cell.tooltip.clone()),
            tooltip::Position::Top,
        )
        .into()
    }
}

/// The largest an image cell draws: wide enough to read a chart, small
/// enough for a card.
pub const IMAGE_WIDTH: f32 = 240.0;
pub const IMAGE_HEIGHT: f32 = 135.0;

/// A number field with steppers: the typed text shows at once, and the
/// plugin hears a number once it is one and in range.
fn number<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    message: &Sender<'a, M>,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    let id = cell.id.clone();
    let value = paint.local.value(cell);
    let ranged = cell.min < cell.max && !(cell.min == 0.0 && cell.max == 1.0);
    let clamp = move |number: f64| {
        if ranged {
            number.clamp(f64::from(cell.min), f64::from(cell.max))
        } else {
            number
        }
    };
    let step = if cell.step > 0.0 {
        f64::from(cell.step)
    } else {
        1.0
    };
    let now = value.trim().parse::<f64>().ok();
    // What the steppers and Enter make is what the field holds from then
    // on, as typing is (`Act::Edit`): a `Set` keeps no text for the field to
    // show, so the number stayed as it was until the plugin drew again.
    let stepped = |by: f64| {
        let next = clamp(now.unwrap_or(0.0) + by);
        cell.enabled.then(|| {
            message(Act::Edit {
                id: id.clone(),
                value: trim(next),
            })
        })
    };
    let (down, up) = (stepped(-step), stepped(step));
    let edit = {
        let message = message.clone();
        let id = id.clone();
        move |typed: String| {
            // Only what could become a number is kept.
            let typed: String = typed
                .chars()
                .filter(|c| c.is_ascii_digit() || matches!(c, '-' | '.'))
                .collect();
            message(Act::Edit {
                id: id.clone(),
                value: typed,
            })
        }
    };
    let submitted = now.map(|number| {
        message(Act::Edit {
            id: id.clone(),
            value: trim(clamp(number)),
        })
    });
    let mut field =
        boxed_field(theme, format!("plugin-number-{id}"), "0", value).width(Length::Fixed(96.0));
    if cell.enabled {
        field = field.on_input(edit);
        if let Some(submitted) = submitted {
            field = field.on_submit(submitted);
        }
    }
    let control = row![
        controls::action(theme, "\u{2212}", ActionKind::Plain, down).small(),
        field,
        controls::action(theme, "+", ActionKind::Plain, up).small(),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    labelled(theme, &cell.text, control.into())
}

/// A few colours to choose with one click, beside the code's field.
const SWATCHES: [u32; 8] = [
    0xe5_484d, 0xf7_6b15, 0xf5_d90a, 0x46_a758, 0x12_a594, 0x00_90ff, 0x8e_4ec6, 0x8b_8d98,
];

/// A colour: its swatch, the code's field, and a row of colours to pick.
fn colour<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    message: &Sender<'a, M>,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    let id = cell.id.clone();
    let typed = paint.local.value(cell);
    let parsed = parse_colour(typed);
    let shown = parsed.map_or(theme.sunken, argb);
    let edit = {
        let message = message.clone();
        let id = id.clone();
        move |typed: String| {
            message(Act::Edit {
                id: id.clone(),
                value: typed,
            })
        }
    };
    let edge = theme.line;
    let swatch = container(Space::new())
        .width(24)
        .height(24)
        .style(move |_| iced::widget::container::Style {
            background: Some(shown.into()),
            border: style::edge(edge, 6.0),
            ..Default::default()
        });
    let wrong = !typed.is_empty() && parsed.is_none();
    let mut field = boxed_field(theme, format!("plugin-colour-{id}"), "#rrggbb", typed)
        .width(Length::Fixed(100.0));
    if cell.enabled {
        field = field.on_input(edit);
        if let Some(colour) = parsed {
            field = field.on_submit(message(Act::Set {
                id: id.clone(),
                value: hex(colour),
            }));
        }
    }
    let mut picks = row![].spacing(4);
    for rgb in SWATCHES {
        let colour = argb(0xff00_0000 | rgb);
        let chosen = parsed.is_some_and(|value| value & 0x00ff_ffff == rgb);
        let ring = if chosen {
            theme.text
        } else {
            Color::TRANSPARENT
        };
        let code = format!("#{rgb:06x}");
        picks = picks.push(
            button(Space::new().width(16).height(16))
                .padding(0)
                .on_press_maybe(cell.enabled.then(|| {
                    message(Act::Set {
                        id: id.clone(),
                        value: code.clone(),
                    })
                }))
                .style(move |_, _| button::Style {
                    background: Some(colour.into()),
                    border: iced::Border {
                        color: ring,
                        width: 2.0,
                        radius: 4.0.into(),
                    },
                    ..Default::default()
                }),
        );
    }
    let mut body = column![
        row![swatch, field, picks]
            .spacing(8)
            .align_y(Alignment::Center)
    ]
    .spacing(2);
    if wrong {
        body = body.push(text("Not a colour").size(12).color(theme.danger));
    }
    labelled_above(theme, &cell.text, body.into())
}

/// An ARGB colour as iced's.
fn argb(colour: u32) -> Color {
    let [a, r, g, b] = colour.to_be_bytes();
    Color::from_rgba8(r, g, b, f32::from(a) / 255.0)
}

/// An ARGB colour as the `#rrggbb` a plugin reads.
fn hex(colour: u32) -> String {
    format!("#{:06x}", colour & 0x00ff_ffff)
}

/// Something going on: eight dots turning, beside what is going on.
fn spinner<'a, M: Clone + 'a>(theme: &Theme, words: &str, ink: Color) -> Element<'a, M> {
    let (faint, lit) = (
        theme.line,
        if ink == theme.text { theme.accent } else { ink },
    );
    let started = *SPUN;
    let turning = crate::widgets::gauge(Duration::from_millis(100), move |renderer, bounds| {
        use iced::advanced::{Renderer as _, renderer::Quad};
        const DOTS: usize = 8;
        let lead = (started.elapsed().as_millis() / 100) as usize % DOTS;
        let centre = bounds.center();
        let radius = bounds.width.min(bounds.height) / 2.0 - 2.0;
        for dot in 0..DOTS {
            let angle = dot as f32 / DOTS as f32 * std::f32::consts::TAU;
            let behind = (lead + DOTS - dot) % DOTS;
            let colour = if behind == 0 {
                lit
            } else {
                style::faded(lit, 1.0 - behind as f32 / DOTS as f32 * 0.8)
            };
            let colour = if behind > DOTS / 2 { faint } else { colour };
            renderer.fill_quad(
                Quad {
                    bounds: iced::Rectangle {
                        x: centre.x + radius * angle.cos() - 1.5,
                        y: centre.y + radius * angle.sin() - 1.5,
                        width: 3.0,
                        height: 3.0,
                    },
                    border: style::round(2),
                    ..Default::default()
                },
                colour,
            );
        }
    })
    .width(16)
    .height(16);
    if words.is_empty() {
        return turning.into();
    }
    row![turning, text(words.to_owned()).size(13).color(theme.muted)]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
}

/// When the spinners started, so every one turns in step.
static SPUN: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

/// A table: its column names over its rows, each cell markdown.
fn table<'a, M: Clone + 'a>(theme: &Theme, cell: &'a Cell, ink: Color) -> Element<'a, M> {
    let columns = cell
        .header
        .len()
        .max(cell.table.iter().map(Vec::len).max().unwrap_or(0))
        .max(1);
    let mut lines = column![].width(Length::Fill);
    if !cell.header.is_empty() {
        let mut names = row![].spacing(8).width(Length::Fill);
        for index in 0..columns {
            let name = cell.header.get(index).cloned().unwrap_or_default();
            names = names.push(
                text(name)
                    .size(12)
                    .font(BOLD)
                    .color(theme.muted)
                    .width(Length::FillPortion(1)),
            );
        }
        lines = lines.push(container(names).padding([6, 10]));
    }
    for (index, values) in cell.table.iter().enumerate() {
        let mut line = row![].spacing(8).width(Length::Fill);
        for column_index in 0..columns {
            let value = values.get(column_index).map_or("", String::as_str);
            line = line.push(
                container(prose(theme, value, 13.0, ink, false)).width(Length::FillPortion(1)),
            );
        }
        // Every other row on the hover ground, so a wide table reads across.
        let striped = index % 2 == 1;
        let stripe = theme.hover;
        lines = lines.push(
            container(line)
                .padding([6, 10])
                .width(Length::Fill)
                .style(move |_| {
                    if striped {
                        style::fill(stripe)
                    } else {
                        iced::widget::container::Style::default()
                    }
                }),
        );
    }
    let ground = theme.raised;
    container(lines)
        .width(Length::Fill)
        .clip(true)
        .style(move |_| style::rounded(ground, 8))
        .into()
}

/// Tabs: a row of their labels, the chosen one underlined, over the chosen
/// tab's rows. Which one is chosen is the window's to keep.
fn tabs<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    message: &Sender<'a, M>,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    let key = format!("tab:{}", cell.id);
    let chosen = paint
        .local
        .shown(&key)
        .unwrap_or(0)
        .min(cell.tabs.len().saturating_sub(1));
    // Yapfast's own tabs (`controls::tab`, as a full profile's): their words,
    // bold and in the text's ink with a 2 px bar under them while chosen,
    // the muted ink otherwise, 20 px apart.
    let mut labels = row![].spacing(20).align_y(Alignment::End);
    for (index, pane) in cell.tabs.iter().enumerate() {
        labels = labels.push(controls::tab(
            controls::Tab {
                label: pane.label.as_str(),
                chosen: index == chosen,
                ink: theme.text,
                rest: theme.muted,
                bar: theme.text,
                height: 30.0,
                rest_font: crate::fonts::MEDIUM,
                reduced_motion: theme.reduced_motion,
            },
            message(Act::Local {
                key: key.clone(),
                value: index,
            }),
        ));
    }
    let line = theme.line;
    let body = cell.tabs.get(chosen).map_or_else(
        || Space::new().into(),
        |pane| rows_view(paint, &pane.rows, message),
    );
    column![
        column![
            labels.wrap(),
            container(Space::new())
                .width(Length::Fill)
                .height(1)
                .style(move |_| style::fill(line)),
        ],
        body
    ]
    .spacing(8)
    .width(Length::Fill)
    .into()
}

/// A section: its heading, which folds it, over its rows while it is open.
fn section<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    message: &Sender<'a, M>,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    let key = format!("fold:{}", cell.id);
    let open = paint
        .local
        .shown(&key)
        .map_or(!cell.collapsed, |open| open == 1);
    // In the sidebar, a channel list's category: its words 14 px semibold
    // in the read channel's ink, the chevron after them, 12 px.
    if matches!(
        paint.slot,
        Slot::VoicePanel | Slot::AccountPanel | Slot::SidebarBanner | Slot::AccountIdentity
    ) {
        let ink = theme.channel_read;
        let heading = button(
            row![
                text(cell.text.clone())
                    .size(14)
                    .font(crate::fonts::SEMIBOLD)
                    .color(ink)
                    .wrapping(text::Wrapping::None),
                paint.look.glyph(
                    if open {
                        crate::icons::Icon::ChevronDown
                    } else {
                        crate::icons::Icon::ChevronRight
                    },
                    12,
                    ink,
                ),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([4, 0])
        .on_press(message(Act::Local {
            key,
            value: usize::from(!open),
        }))
        .style(controls::ink_style(ink, theme.secondary));
        let mut drawn = column![heading].spacing(4).width(Length::Fill);
        if open {
            drawn = drawn.push(rows_view(paint, &cell.rows, message));
        }
        return drawn.into();
    }
    let mark = paint.look.glyph(
        if open {
            crate::icons::Icon::ChevronDown
        } else {
            crate::icons::Icon::ChevronRight
        },
        14,
        theme.muted,
    );
    let heading = button(
        row![
            container(mark).width(14),
            text(cell.text.clone())
                .size(14)
                .font(BOLD)
                .color(theme.text)
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([4, 0])
    .width(Length::Fill)
    .on_press(message(Act::Local {
        key,
        value: usize::from(!open),
    }))
    .style(controls::ink_style(theme.text, theme.text));
    let mut drawn = column![heading].spacing(6).width(Length::Fill);
    if open {
        drawn = drawn.push(row![
            Space::new().width(20),
            rows_view(paint, &cell.rows, message)
        ]);
    }
    drawn.into()
}

/// A text cell: markdown, as the API says (`ui::Cell::text`), drawn in the
/// app's own markdown with bold, italic, struck and code runs; a link's
/// words show in the accent, since a slot's links are its link cells.
/// It wraps at words at the width its row gives it.
fn prose<'a, M: Clone + 'a>(
    theme: &Theme,
    words: &str,
    size: f32,
    ink: Color,
    heading: bool,
) -> Element<'a, M> {
    let body = crate::markdown::parse(words, &[], 0, "plugin", |_| false);
    // Words with no styling are plain text, which finds and reads as such.
    let plain = body.parts.len() == 1
        && body.parts[0]
            .runs
            .iter()
            .all(|run| !(run.bold || run.italic || run.strike || run.code || run.link.is_some()));
    if plain {
        return text(body.plain())
            .size(size)
            .color(ink)
            .font(if heading { BOLD } else { REGULAR })
            .wrapping(text::Wrapping::WordOrGlyph)
            .into();
    }
    let mut spans: Vec<text::Span<'static, (), iced::Font>> = Vec::new();
    for (index, part) in body.parts.iter().enumerate() {
        if index > 0 {
            spans.push(text::Span::new("\n"));
        }
        for run in &part.runs {
            let mut face = if run.code {
                iced::Font::MONOSPACE
            } else if run.bold || heading {
                BOLD
            } else if run.italic {
                ITALIC
            } else {
                REGULAR
            };
            if run.italic && (run.bold || heading || run.code) {
                face.style = font::Style::Italic;
            }
            let mut span = text::Span::new(run.text.clone())
                .font(face)
                .color(if run.link.is_some() {
                    theme.accent
                } else {
                    ink
                })
                .strikethrough(run.strike);
            if run.link.is_some() {
                span = span.underline(true);
            }
            // Inline code on its ground, as a message's is.
            if run.code {
                span = span
                    .background(theme.token_colour("code", theme.panel))
                    .border(style::round(3))
                    .padding(iced::Padding::from([0, 2]));
            }
            spans.push(span);
        }
    }
    rich_text(spans)
        .size(size)
        .wrapping(text::Wrapping::WordOrGlyph)
        .into()
}

/// A text cell's words, with the custom emoji they name by Discord's markup
/// drawn as their pictures (`<:name:id>`, `<a:name:id>`), once each has come
/// from the CDN; `:name:` stands in until then. Words with no emoji are
/// [`prose`] as they were.
fn prose_with_emoji<'a, M: Clone + 'a>(
    paint: Paint<'a>,
    cell: &'a Cell,
    size: f32,
    ink: Color,
    heading: bool,
) -> Element<'a, M> {
    let theme = paint.look.theme;
    if cell.emoji_pictures.is_empty() {
        return prose(theme, &cell.text, size, ink, heading);
    }
    let found = yapfast_core::plugins::ui::emoji_markup(&cell.text);
    if found.is_empty() {
        return prose(theme, &cell.text, size, ink, heading);
    }
    // A message's emoji are a little taller than its words.
    let side = (size * 1.375).round();
    let mut line = iced::widget::Row::new()
        .spacing(2)
        .align_y(Alignment::Center);
    let mut from = 0;
    for emoji in found {
        let before = cell.text[from..emoji.range.start].trim();
        if !before.is_empty() {
            line = line.push(prose(theme, before, size, ink, heading));
        }
        let handle = paint
            .images
            .get(&image_key(paint.plugin, &emoji.url))
            .and_then(Option::as_ref);
        line = line.push(match handle {
            Some(handle) => {
                let picture: Element<'a, M> =
                    crate::widgets::Pic::square(handle.clone(), side).into();
                picture
            }
            None => text(format!(":{}:", emoji.name))
                .size(size)
                .color(ink)
                .into(),
        });
        from = emoji.range.end;
    }
    let after = cell.text[from..].trim();
    if !after.is_empty() {
        line = line.push(prose(theme, after, size, ink, heading));
    }
    line.wrap().into()
}

/// A number as a plugin reads it: no trailing zeros.
fn trim(value: f64) -> String {
    let text = format!("{value:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A colour a plugin gave words, moved toward the theme's text until it
/// reads on the theme's ground (4.5:1, as `ui::READABLE`): a plugin can't know
/// whether the theme is light or dark, so a pastel stays a pastel on a dark
/// theme and darkens on a light one.
pub fn readable(theme: &Theme, colour: Color) -> Color {
    let ground = theme.chat;
    let mut shown = colour;
    for step in 1..=10 {
        if contrast(shown, ground) >= 4.5 {
            break;
        }
        shown = crate::theme::mix(theme.text, colour, step as f32 / 10.0);
    }
    Color {
        a: colour.a,
        ..shown
    }
}

/// The contrast of two colours, as WCAG reckons it.
fn contrast(a: Color, b: Color) -> f32 {
    let lum = |colour: Color| {
        let channel = |value: f32| {
            if value <= 0.039_28 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(colour.r) + 0.7152 * channel(colour.g) + 0.0722 * channel(colour.b)
    };
    let (light, dark) = {
        let (x, y) = (lum(a), lum(b));
        if x > y { (x, y) } else { (y, x) }
    };
    (light + 0.05) / (dark + 0.05)
}

/// A cell's tone as the theme's colour; the warning tone, which some light
/// themes make a pale orange, made readable on the ground ([`readable`]).
pub fn tone_colour(theme: &Theme, tone: Tone) -> Color {
    match tone {
        Tone::Normal => theme.text,
        Tone::Muted => theme.muted,
        Tone::Accent => theme.accent,
        Tone::Success => theme.live,
        Tone::Warning => readable(theme, theme.loud),
        Tone::Danger => theme.danger,
        Tone::Link => theme.link,
        Tone::StatusOnline => theme.live,
        Tone::StatusIdle => crate::style::hex(crate::paint::IDLE),
        Tone::StatusDnd => crate::style::hex(crate::paint::DND),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A text cell's markdown is drawn styled: the asterisks a plugin wrote
    /// are its bold and italic, not characters on screen.
    #[test]
    fn a_text_cell_draws_its_markdown_without_the_marks() {
        let body = crate::markdown::parse(
            "Your **three** channels, and what's *new*.",
            &[],
            0,
            "plugin",
            |_| false,
        );
        let plain = body.plain();
        assert!(!plain.contains('*'), "{plain}");
        let runs = &body.parts[0].runs;
        assert!(runs.iter().any(|run| run.bold && run.text == "three"));
        assert!(runs.iter().any(|run| run.italic && run.text == "new"));
    }

    /// What the window keeps of a drawing: a typed draft is the plugin's to
    /// hear of, a chosen tab isn't, and a choice closes its list.
    #[test]
    fn local_state_keeps_drafts_tabs_and_folds() {
        let mut local = Local::default();
        assert!(local.apply(&Act::Edit {
            id: "name".into(),
            value: "Ad".into()
        }));
        assert_eq!(local.drafts["name"], "Ad");
        assert!(!local.apply(&Act::Local {
            key: "tab:pages".into(),
            value: 2
        }));
        assert_eq!(local.shown("tab:pages"), Some(2));
        local.apply(&Act::Local {
            key: "open:pick".into(),
            value: 1,
        });
        assert!(local.apply(&Act::Set {
            id: "pick".into(),
            value: "b".into()
        }));
        assert_eq!(local.shown("open:pick"), None, "a choice closes its list");
        let tree = Tree::parse(
            r#"{ "rows": [{ "cells": [{ "kind": "textarea", "id": "notes", "value": "one\ntwo" }] }] }"#,
        )
        .unwrap();
        local.prepare(&tree);
        assert_eq!(local.areas["notes"].text(), "one\ntwo");
        local.prepare(&Tree::default());
        assert!(local.areas.is_empty(), "an area gone takes its editor");
    }

    /// A select, a switch or a slider shows what was chosen in it at once, and
    /// the plugin's value again when it answers with another; a plugin that
    /// draws again for other reasons leaves the choice shown.
    #[test]
    fn a_choice_shows_until_the_plugin_settles_on_a_value_of_its_own() {
        let drawn = |kind: &str, value: &str, checked: bool| {
            std::sync::Arc::new(
                Tree::parse(&format!(
                    r#"{{ "rows": [{{ "cells": [{{ "kind": "{kind}", "id": "pick", "options": ["a", "b", "c"], "value": "{value}", "checked": {checked} }}] }}] }}"#
                ))
                .unwrap(),
            )
        };
        let shown = |local: &Local, tree: &Tree| local.choice(tree.cells()[0]).to_owned();
        let mut local = Local::default();
        let first = drawn("dropdown", "a", false);
        local.follow(&first);
        assert_eq!(shown(&local, &first), "a");
        local.apply(&Act::Set {
            id: "pick".into(),
            value: "b".into(),
        });
        assert_eq!(shown(&local, &first), "b", "the choice shows at once");
        let again = drawn("dropdown", "a", false);
        local.follow(&again);
        assert_eq!(shown(&local, &again), "b", "an unrelated drawing leaves it");
        let answered = drawn("dropdown", "b", false);
        local.follow(&answered);
        assert!(local.picked.is_empty(), "the plugin's value took over");
        local.apply(&Act::Set {
            id: "pick".into(),
            value: "b".into(),
        });
        let other = drawn("dropdown", "c", false);
        local.follow(&other);
        assert_eq!(shown(&local, &other), "c", "the plugin chose another");
        // A switch the plugin keeps without drawing again.
        let off = drawn("toggle", "", false);
        local.follow(&off);
        local.apply(&Act::Set {
            id: "pick".into(),
            value: "true".into(),
        });
        assert!(local.checked(off.cells()[0]));
        local.follow(&drawn("toggle", "", true));
        assert!(local.picked.is_empty());
    }

    #[test]
    fn colours_read_and_write_as_a_plugin_does() {
        let red = parse_colour("#ff0000").unwrap();
        assert_eq!(hex(red), "#ff0000");
        assert_eq!(argb(red), Color::from_rgb8(255, 0, 0));
    }
}

/// Two pictures in one place, only one of them drawn: the second while the
/// pointer is over it, the first otherwise. `iced::widget::hover` draws the
/// second over the first, which shows both where the second is clear.
struct Swap<'a, M> {
    parts: [Element<'a, M>; 2],
}

/// Whether the pointer was over a [`Swap`] when it last looked.
#[derive(Default)]
struct Pointed(bool);

/// Which of a swap's two parts is drawn.
fn swap_shown(pointed: bool) -> usize {
    usize::from(pointed)
}

impl<M> iced::advanced::Widget<M, iced::Theme, iced::Renderer> for Swap<'_, M> {
    fn size(&self) -> iced::Size<Length> {
        self.parts[0].as_widget().size()
    }

    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<Pointed>()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(Pointed::default())
    }

    fn children(&self) -> Vec<iced::advanced::widget::Tree> {
        self.parts
            .iter()
            .map(iced::advanced::widget::Tree::new)
            .collect()
    }

    fn diff(&self, tree: &mut iced::advanced::widget::Tree) {
        tree.diff_children(&self.parts);
    }

    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        let [first, second] = &mut self.parts;
        let first = first
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        // The second takes the first's room, so the swap never moves a thing.
        let room = iced::advanced::layout::Limits::new(iced::Size::ZERO, first.size());
        let second = second
            .as_widget_mut()
            .layout(&mut tree.children[1], renderer, &room);
        iced::advanced::layout::Node::with_children(first.size(), vec![first, second])
    }

    fn update(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, M>,
        _viewport: &iced::Rectangle,
    ) {
        if let iced::Event::Mouse(_) = event {
            let pointed = cursor.is_over(layout.bounds());
            let state = tree.state.downcast_mut::<Pointed>();
            if state.0 != pointed {
                state.0 = pointed;
                shell.request_redraw();
            }
        }
    }

    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        let shown = swap_shown(cursor.is_over(layout.bounds()));
        if let Some(part) = layout.children().nth(shown) {
            self.parts[shown].as_widget().draw(
                &tree.children[shown],
                renderer,
                theme,
                style,
                part,
                cursor,
                viewport,
            );
        }
    }
}

#[cfg(test)]
mod swap_tests {
    use super::*;

    #[test]
    fn a_hover_picture_replaces_the_first_rather_than_lying_over_it() {
        assert_eq!(swap_shown(false), 0, "the first while not pointed at");
        assert_eq!(swap_shown(true), 1, "only the second while pointed at");
    }

    #[test]
    fn a_swap_takes_the_first_pictures_size() {
        let swap: Swap<'_, ()> = Swap {
            parts: [
                Space::new().width(40).height(30).into(),
                Space::new().width(90).height(90).into(),
            ],
        };
        let size = iced::advanced::Widget::<(), iced::Theme, iced::Renderer>::size(&swap);
        assert_eq!(
            size,
            iced::Size::new(Length::Fixed(40.0), Length::Fixed(30.0))
        );
    }
}

/// A field of a plugin's, as Settings' own with a 1 px edge: a plugin's
/// fields sit on cards whose fill can be the field's own (bonfire's sunken
/// is its card's colour), where an edgeless field reads as loose text.
pub fn boxed_field<'a, M: Clone + 'a>(
    theme: &Theme,
    id: impl Into<iced::widget::Id>,
    placeholder: &'a str,
    value: &str,
) -> iced::widget::text_input::TextInput<'a, M> {
    let edge = theme.line;
    let ringed = crate::controls::field_style(theme, theme.sunken, true);
    form::field(theme, id, placeholder, value).style(move |iced_theme, status| {
        let mut style = ringed(iced_theme, status);
        if style.border.width == 0.0 {
            style.border.width = 1.0;
            style.border.color = edge;
        }
        style
    })
}

#[cfg(test)]
mod person_key_tests {
    use super::*;

    fn cell(text: &str, src: &str, id: &str) -> Cell {
        serde_json::from_value(serde_json::json!({ "text": text, "src": src, "id": id }))
            .expect("a cell")
    }

    #[test]
    fn one_person_is_one_key_whatever_the_row_says() {
        let src = "https://cdn.discordapp.com/avatars/123456789012345678/abc.png?size=64";
        let said = person_key(&cell("bo left", src, ""), "bo left");
        let again = person_key(&cell("bo changed status to offline", src, ""), "bo changed");
        assert_eq!(said, "123456789012345678");
        assert_eq!(said, again);
    }

    #[test]
    fn a_servers_user_avatar_is_the_person_not_the_server() {
        let src = "https://cdn.discordapp.com/guilds/111111111111111111/users/222222222222222222/avatars/h.png";
        assert_eq!(
            person_key(&cell("Ada", src, ""), "Ada"),
            "222222222222222222"
        );
    }

    #[test]
    fn without_a_picture_address_the_id_then_the_first_word_is_the_key() {
        assert_eq!(
            person_key(&cell("Ada", "", "open.333333333333333333"), "Ada"),
            "333333333333333333"
        );
        assert_eq!(
            person_key(&cell("Bo (offline)", "", "row"), "Bo (offline)"),
            "Bo"
        );
    }
}
