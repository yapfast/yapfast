//! Settings → Plugins → Browse: the marketplace's plugins as cards, narrowed
//! by a search and a category. A card's button installs its plugin, and a
//! press anywhere else on it opens the plugin's page.

use iced::widget::{column, row};

use super::*;

/// How far the cards are apart, and the least a card is wide: as many go
/// across as the page has room for, up to three.
const CARD_GAP: f32 = 12.0;
const CARD_MIN: f32 = 280.0;
const CARD_MOST: usize = 3;
/// A card's padding, and its edge.
const CARD_PAD: f32 = 14.0;
const CARD_EDGE: f32 = 1.0;
/// Two lines of a description, and the line a warning takes: every card is
/// given the same room for its words, so a row of them ends level.
const DESCRIPTION: f32 = 36.0;
const CAUTION: f32 = 18.0;
/// How wide the drop-down that orders them is.
const SORT_WIDTH: f32 = 180.0;
/// How many categories show before More: those with the most plugins.
const CATEGORIES: usize = 8;
/// How many cards stand in while the marketplace is read.
const SKELETONS: usize = 6;

impl<'a> Page<'a> {
    pub(super) fn browse_tab(
        self,
        theme: &'a Theme,
        view: &page::View,
    ) -> Vec<Element<'a, Message>> {
        let look = self.cx.look;
        let mut parts = Vec::new();
        match &view.catalog {
            Catalog::Unloaded | Catalog::Loading => {
                parts.push(self.browse_bar(theme, view, 0));
                parts.push(
                    column((0..SKELETONS / 2).map(|_| {
                        row![
                            theme_kit::skeleton(theme, 124.0),
                            theme_kit::skeleton(theme, 124.0)
                        ]
                        .spacing(CARD_GAP)
                        .into()
                    }))
                    .spacing(CARD_GAP)
                    .into(),
                );
            }
            Catalog::Failed(error) => parts.push(theme_kit::notice(
                look,
                Icon::TriangleAlert,
                theme.danger,
                "The marketplace couldn't be read",
                Some(error.clone()),
                vec![
                    controls::action(
                        theme,
                        "Try again",
                        ActionKind::Primary,
                        Some(plugin_message(PluginEvent::Retry)),
                    )
                    .small()
                    .into(),
                ],
            )),
            Catalog::Ready(listings) if listings.is_empty() => {
                parts.push(form::note(theme, "No plugins are listed yet."));
            }
            Catalog::Ready(listings) => {
                let page = &self.s.plugins;
                let matching = matching_listings(
                    listings,
                    page.category.as_deref(),
                    &page.search,
                    MarketSort::of(&self.cx.layout.plugin_market_sort),
                );
                let pickable = if page.selecting {
                    matching
                        .iter()
                        .filter(|listing| pickable(view, &listing.id))
                        .count()
                } else {
                    0
                };
                parts.push(self.browse_bar(theme, view, pickable));
                parts.push(self.categories(theme, listings));
                if matching.is_empty() {
                    parts.push(theme_kit::notice(
                        look,
                        Icon::Search,
                        theme.secondary,
                        "No plugins match",
                        Some(
                            "The search looks at names, descriptions and tags, and at what a \
                             plugin is called in Vencord, Equicord or BetterDiscord."
                                .to_owned(),
                        ),
                        vec![
                            controls::action(
                                theme,
                                "Show all plugins",
                                ActionKind::Primary,
                                Some(plugin_message(PluginEvent::ClearBrowse)),
                            )
                            .small()
                            .into(),
                        ],
                    ));
                } else {
                    parts.push(grid(look, self.tiles(&matching, view)));
                }
            }
        }
        parts
    }

    /// The search, the order, and Select; while plugins are being ticked,
    /// what ends that.
    fn browse_bar(self, theme: &Theme, view: &page::View, pickable: usize) -> Element<'a, Message> {
        let search = container(self.search_box(
            theme,
            MARKET_SEARCH,
            "Search plugins, or a Vencord plugin's name",
            &self.s.plugins.search,
            PluginEvent::Search,
        ))
        .width(Length::Fill);
        if self.s.plugins.selecting {
            return self.picking_bar(theme, search.into(), pickable);
        }
        let sort = MarketSort::of(&self.cx.layout.plugin_market_sort);
        const SORT: &str = "market-sort";
        let ready = matches!(view.catalog, Catalog::Ready(_));
        let rest = row![
            form::dropdown(
                MarketSort::ALL
                    .iter()
                    .map(|sort| sort.label().to_owned())
                    .collect(),
                MarketSort::ALL.iter().position(|each| *each == sort),
                self.s.plugins.dropdown.as_deref() == Some(SORT),
                toggle_menu(self.s, SORT),
                |index| {
                    plugin_message(PluginEvent::SortMarket(
                        MarketSort::ALL.get(index).copied().unwrap_or_default(),
                    ))
                },
            )
            .height(36.0)
            .width(Length::Fixed(SORT_WIDTH))
            .view(self.cx.look),
            controls::action(
                theme,
                "Select",
                ActionKind::Plain,
                ready.then(|| plugin_message(PluginEvent::Select(true))),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        self.beside_search(search, rest)
    }

    /// The categories as chips, one on at a time, each with how many plugins
    /// it has: the ones with the most, and the rest behind More.
    fn categories(self, theme: &'a Theme, listings: &[Listing]) -> Element<'a, Message> {
        let page = &self.s.plugins;
        let all = categories(listings);
        let chosen = page.category.as_deref();
        let mut chips = row![chip(theme, "All".to_owned(), None, chosen.is_none(), {
            PluginEvent::Category(None)
        })]
        .spacing(6);
        for (at, category) in all.iter().enumerate() {
            let on = chosen == Some(category.key.as_str());
            // The one chosen stays in sight after Less.
            if at >= CATEGORIES && !page.all_categories && !on {
                continue;
            }
            chips = chips.push(chip(
                theme,
                category.label.clone(),
                Some(category.count),
                on,
                PluginEvent::Category((!on).then(|| category.key.clone())),
            ));
        }
        if all.len() > CATEGORIES {
            let more = !page.all_categories;
            chips = chips.push(chip(
                theme,
                if more { "More" } else { "Less" }.to_owned(),
                None,
                false,
                PluginEvent::AllCategories(more),
            ));
        }
        chips.wrap().vertical_spacing(6).into()
    }

    /// The listings shown, each with what its card draws.
    pub(super) fn tiles(self, listings: &[&Listing], view: &page::View) -> Vec<Tile> {
        let page = &self.s.plugins;
        listings
            .iter()
            .map(|listing| {
                let installed = view.plugin(&listing.id);
                Tile {
                    id: listing.id.clone(),
                    name: listing.name.clone(),
                    byline: byline(listing),
                    description: about(&listing.description).to_owned(),
                    icon: listing
                        .icon
                        .as_deref()
                        .and_then(|url| self.cx.picture(url, ICON, ICON, true)),
                    enabled: installed.map(|plugin| plugin.enabled),
                    update: installed.is_some_and(|plugin| plugin.update.is_some()),
                    progress: view.progress.get(&listing.id).cloned(),
                    picking: (page.selecting && pickable(view, &listing.id))
                        .then(|| page.picked.contains(&listing.id)),
                    selecting: page.selecting,
                    caution: page::caution(&listing.capabilities, &listing.network),
                    capabilities: listing.capabilities.clone(),
                    network: listing.network.clone(),
                }
            })
            .collect()
    }
}

/// A category's chip: filled while it's the one chosen.
fn chip<'a>(
    theme: &'a Theme,
    label: String,
    count: Option<usize>,
    on: bool,
    press: PluginEvent,
) -> Element<'a, Message> {
    let ink = if on { theme.on_accent } else { theme.secondary };
    let count = count.map(|count| {
        text(count.to_string()).size(12).color(Color {
            a: ink.a * 0.7,
            ..ink
        })
    });
    button(
        container(
            row![text(label).size(13).font(crate::fonts::MEDIUM).color(ink)]
                .push(count)
                .spacing(5)
                .align_y(Alignment::Center),
        )
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .padding([0, 10])
    .height(28)
    .on_press(plugin_message(press))
    .style(if on {
        controls::lit_style(Some(theme.accent), theme.accent_hover, 14.0)
    } else {
        controls::lit_style(Some(theme.button_default), theme.button_default_hover, 14.0)
    })
    .into()
}

/// The cards, as many across as fit.
fn grid<'a>(look: crate::look::Look<'a>, tiles: Vec<Tile>) -> Element<'a, Message> {
    iced::widget::responsive(move |size| {
        let at = card_columns(size.width);
        let words = card_words(size.width);
        let mut grid = column![].spacing(CARD_GAP);
        for line in tiles.chunks(at) {
            // A warning in one gives the whole line room for it.
            let warned = line.iter().any(|tile| tile.caution.is_some());
            let mut across = row![].spacing(CARD_GAP);
            for tile in line {
                across = across
                    .push(container(tile.card(look, words, warned)).width(Length::FillPortion(1)));
            }
            for _ in line.len()..at {
                across = across.push(Space::new().width(Length::FillPortion(1)));
            }
            grid = grid.push(across);
        }
        grid.into()
    })
    .height(Length::Shrink)
    .into()
}

/// How many cards go across `width`.
fn card_columns(width: f32) -> usize {
    (((width + CARD_GAP) / (CARD_MIN + CARD_GAP)).floor() as usize).clamp(1, CARD_MOST)
}

/// The width a card's description has in a grid `width` wide: the card's,
/// inside its edge and padding.
fn card_words(width: f32) -> f32 {
    let across = card_columns(width) as f32;
    let card = (width - CARD_GAP * (across - 1.0)) / across;
    (card - 2.0 * (CARD_EDGE + CARD_PAD)).max(0.0)
}

/// A marketplace entry as its card draws it, owned so a grid can be drawn
/// again at each width it is given.
#[derive(Clone)]
pub(super) struct Tile {
    id: String,
    pub(super) name: String,
    pub(super) byline: String,
    description: String,
    pub(super) icon: Option<iced::widget::image::Handle>,
    /// Whether it is on, once it's installed.
    enabled: Option<bool>,
    /// It's installed and the registry lists a newer one.
    update: bool,
    /// Where its install or update is, while one is on its way.
    progress: Option<Progress>,
    /// The box on it while plugins are being ticked: `Some(ticked)` for one
    /// that can be.
    picking: Option<bool>,
    selecting: bool,
    /// The access worth a warning on its card.
    caution: Option<(&'static str, Tone)>,
    /// What it asks for.
    pub(super) capabilities: Vec<String>,
    network: Vec<String>,
}

impl Tile {
    /// What it can do as small icons, each with its words in a tooltip, and a
    /// chip in the danger tone when a permission is a powerful one: what the
    /// review of several shows of each.
    pub(super) fn icons<'a>(&self, look: crate::look::Look<'a>) -> Option<Element<'a, Message>> {
        let theme = look.theme;
        let mut strip = row![].spacing(6).align_y(Alignment::Center);
        let mut any = false;
        for kind in page::permission_groups(&self.capabilities, &self.network) {
            if kind.reach == Reach::Other {
                continue;
            }
            let ink = if kind.danger() {
                theme.danger
            } else {
                theme.muted
            };
            strip = strip.push(with_tip(
                theme,
                container(look.glyph(reach_icon(kind.reach), 16, ink)),
                reach_title(kind.reach),
                kind.lines.into_iter().map(|(text, _)| text),
            ));
            any = true;
        }
        let powerful = page::powerful_lines(&self.capabilities);
        if !powerful.is_empty() {
            let chip = row![
                look.glyph(Icon::TriangleAlert, 12, theme.danger),
                text("Powerful").size(11).font(BOLD).color(theme.danger),
            ]
            .spacing(4)
            .align_y(Alignment::Center);
            strip = strip.push(with_tip(
                theme,
                chip,
                "Asks for a powerful permission",
                powerful,
            ));
            any = true;
        }
        any.then(|| strip.into())
    }

    /// Install, or its switch once it's installed, Update when there is one,
    /// and what it's doing while either is on its way.
    fn action<'a>(&self, theme: &Theme) -> Option<Element<'a, Message>> {
        if let Some(busy) = installed::busy(self.progress.as_ref(), self.enabled.is_some()) {
            return Some(
                controls::action(theme, busy, ActionKind::Plain, None)
                    .small()
                    .into(),
            );
        }
        if self.selecting {
            return None;
        }
        Some(match self.enabled {
            Some(_) if self.update => controls::action(
                theme,
                "Update",
                ActionKind::Plain,
                Some(plugin_message(PluginEvent::Update(self.id.clone()))),
            )
            .small()
            .into(),
            Some(enabled) => form::toggle(
                theme,
                enabled,
                Some(plugin_message(PluginEvent::SetEnabled {
                    id: self.id.clone(),
                    enabled: !enabled,
                })),
            ),
            None => controls::action(
                theme,
                "Install",
                ActionKind::Plain,
                Some(plugin_message(PluginEvent::Install(self.id.clone()))),
            )
            .small()
            .into(),
        })
    }

    /// Its card: its icon, its name over its category and where it's from,
    /// and its button; two lines of what it does, and a warning when it asks
    /// for access that needs one. `words` is the room its words have, and
    /// `warned` keeps the warning's line whether it has one or not.
    fn card<'a>(
        &self,
        look: crate::look::Look<'a>,
        words: f32,
        warned: bool,
    ) -> Element<'a, Message> {
        let theme = look.theme;
        let head = row![
            face(theme, self.icon.as_ref(), &self.name, ICON),
            column![
                crate::elide::elide(self.name.clone())
                    .size(15)
                    .font(BOLD)
                    .color(theme.text),
                crate::elide::elide(self.byline.clone())
                    .size(13)
                    .color(theme.muted),
            ]
            .spacing(1)
            .width(Length::Fill),
        ]
        .push(self.action(theme))
        .push(self.picking.map(|ticked| look.checkbox(ticked, false)))
        .spacing(12)
        .align_y(Alignment::Center);
        let failure = match &self.progress {
            Some(Progress::Failed(why)) => Some(format!("Couldn't install: {why}")),
            _ => None,
        };
        let description = container(
            text(super::super::super::theme_page::two_lines(
                failure.as_deref().unwrap_or(&self.description),
                words,
            ))
            .size(13)
            .line_height(iced::widget::text::LineHeight::Absolute(18.0.into()))
            .color(if failure.is_some() {
                theme.danger_text
            } else {
                theme.secondary
            }),
        )
        .height(DESCRIPTION)
        .clip(true);
        let mut body = column![head, description].spacing(10);
        if warned {
            body = body.push(
                container(self.caution.map(|(words, tone)| caution(look, words, tone)))
                    .height(CAUTION)
                    .align_y(Alignment::Center),
            );
        }
        // Only its edge lights: a lit ground would swallow Install's own.
        let style = controls::outlined_lit_style(
            theme.raised,
            theme.raised,
            theme.raised_line,
            crate::theme::mix(theme.text, theme.raised, 0.3),
            theme.radius(12.0),
        );
        // While plugins are ticked, a press ticks one that can be, and does
        // nothing to one that can't.
        let press = match (self.selecting, self.picking) {
            (false, _) => Some(PluginEvent::Show(self.id.clone())),
            (true, Some(_)) => Some(PluginEvent::Pick(self.id.clone())),
            (true, None) => None,
        };
        button(body)
            .padding(CARD_PAD + CARD_EDGE)
            .width(Length::Fill)
            .on_press_maybe(press.map(plugin_message))
            .style(style)
            .into()
    }
}

/// A warning in a line: what a plugin's access could do.
pub(super) fn caution<'a>(
    look: crate::look::Look<'a>,
    words: impl text::IntoFragment<'a>,
    tone: Tone,
) -> Element<'a, Message> {
    let ink = tone_colour(look.theme, tone);
    row![
        look.glyph(Icon::TriangleAlert, 14, ink),
        text(words).size(13).color(ink)
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

/// A category of the marketplace: its lowercase name, the name it shows, and
/// how many plugins it has.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Category {
    key: String,
    label: String,
    count: usize,
}

/// The plugins' categories, those with the most first and then by name; one
/// written in two cases is one, by the first way it's written.
fn categories(listings: &[Listing]) -> Vec<Category> {
    let mut found: Vec<Category> = Vec::new();
    for listing in listings
        .iter()
        .filter(|listing| listing.kind == page::Kind::Plugin)
    {
        let label = listing.category.trim();
        let key = label.to_lowercase();
        if key.is_empty() {
            continue;
        }
        match found.iter_mut().find(|category| category.key == key) {
            Some(category) => category.count += 1,
            None => found.push(Category {
                key,
                label: label.to_owned(),
                count: 1,
            }),
        }
    }
    found.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.key.cmp(&b.key)));
    found
}

/// The plugin listings of `category` (all of them for none) that a search
/// finds, in `sort`'s order; a search puts those it finds by name first.
pub(super) fn matching_listings<'l>(
    listings: &'l [Listing],
    category: Option<&str>,
    query: &str,
    sort: MarketSort,
) -> Vec<&'l Listing> {
    let mut found: Vec<&Listing> = listings
        .iter()
        .filter(|listing| listing.kind == page::Kind::Plugin)
        .filter(|listing| {
            category.is_none_or(|category| listing.category.trim().to_lowercase() == category)
        })
        .filter(|listing| listing.matches(query))
        .collect();
    let searching = !query.trim().is_empty();
    found.sort_by_cached_key(|listing| {
        (
            searching && !listing.named(query),
            match sort {
                MarketSort::Name => 0,
                MarketSort::Reach => listing.capabilities.len() + listing.network.len(),
            },
            listing.name.to_lowercase(),
        )
    });
    found
}

/// A plugin's small line: its category, and the client it was ported from.
pub(super) fn byline(listing: &Listing) -> String {
    let from = listing
        .ported_from
        .iter()
        .find_map(|original| original.family)
        .map(|family| format!("from {}", family.name()));
    let category = listing.category.trim();
    [(!category.is_empty()).then(|| category.to_owned()), from]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

/// What a plugin does, without the sentence most ports end with ("Port of
/// Vencord's ViewIcons."): its page and its small line say that apart.
pub(super) fn about(description: &str) -> &str {
    let description = description.trim();
    match description.rsplit_once(" Port of ") {
        Some((said, port)) if !port.trim_end_matches('.').contains(". ") => said.trim_end(),
        _ => description,
    }
}

pub(super) fn reach_icon(reach: Reach) -> Icon {
    match reach {
        Reach::Reads => Icon::Eye,
        Reach::Sends => Icon::Send,
        Reach::Network => Icon::Globe,
        Reach::Sound => Icon::Volume,
        Reach::Camera => Icon::Video,
        Reach::Files => Icon::File,
        Reach::Other => Icon::Shield,
    }
}

pub(super) fn reach_title(reach: Reach) -> &'static str {
    match reach {
        Reach::Reads => "Messages",
        Reach::Sends => "Sending",
        Reach::Network => "Network",
        Reach::Sound => "Sound and voice",
        Reach::Camera => "Camera and screen",
        Reach::Files => "Files",
        Reach::Other => "Other",
    }
}

/// `content` with a tooltip of `lines` under it, in the window's tooltip look.
pub(super) fn with_tip<'a>(
    theme: &Theme,
    content: impl Into<Element<'a, Message>>,
    title: &'a str,
    lines: impl IntoIterator<Item = String>,
) -> Element<'a, Message> {
    let mut words = column![text(title).size(13).font(BOLD).color(theme.text)].spacing(2);
    for line in lines {
        words = words.push(text(line).size(13).color(theme.text));
    }
    let tip = container(words)
        .padding([8, 10])
        .max_width(300)
        .style(controls::tip_style(theme));
    iced::widget::tooltip(
        content.into(),
        controls::tip_wrap(theme, tip),
        iced::widget::tooltip::Position::Bottom,
    )
    .gap(6)
    .into()
}

#[cfg(test)]
mod tests {
    use yapfast_core::plugins::bring::{Family, Original};

    use super::*;

    fn listing(name: &str, category: &str) -> Listing {
        Listing {
            id: format!("org.example.{}", name.to_lowercase()),
            name: name.into(),
            category: category.into(),
            ..Listing::default()
        }
    }

    fn names(found: Vec<&Listing>) -> Vec<&str> {
        found.iter().map(|listing| listing.name.as_str()).collect()
    }

    #[test]
    fn the_cards_go_across_as_far_as_the_room_goes() {
        assert_eq!(card_columns(300.0), 1);
        assert_eq!(card_columns(571.0), 1);
        assert_eq!(card_columns(572.0), 2);
        assert_eq!(card_columns(form::COLUMN), 2);
        assert_eq!(card_columns(4000.0), CARD_MOST);
        assert_eq!(card_words(572.0), 250.0);
    }

    #[test]
    fn a_category_written_two_ways_is_one_and_a_themes_is_none() {
        let mut theme = listing("Night", "Look");
        theme.kind = page::Kind::Theme;
        let all = [
            listing("A", "Chat"),
            listing("B", "Voice"),
            listing("C", "chat "),
            listing("D", ""),
            theme,
        ];
        let found: Vec<(String, usize)> = categories(&all)
            .into_iter()
            .map(|category| (category.label, category.count))
            .collect();
        assert_eq!(found, [("Chat".into(), 2), ("Voice".into(), 1)]);
        assert_eq!(
            names(matching_listings(&all, Some("chat"), "", MarketSort::Name)),
            ["A", "C"]
        );
    }

    #[test]
    fn a_search_puts_what_it_finds_by_name_first() {
        let mut described = listing("Alpha", "Chat");
        described.description = "Shows a timer over a call.".into();
        let mut ported = listing("Call Length", "Voice");
        ported.ported_from = vec![Original {
            family: Some(Family::Vencord),
            name: "CallTimer".into(),
        }];
        let all = [described, ported, listing("Zed's Timer", "Fun")];
        assert_eq!(
            names(matching_listings(&all, None, "timer", MarketSort::Name)),
            ["Call Length", "Zed's Timer", "Alpha"]
        );
        assert_eq!(byline(&all[1]), "Voice \u{b7} from Vencord");
        assert_eq!(byline(&all[0]), "Chat");
    }

    #[test]
    fn a_description_leaves_out_what_it_was_ported_from() {
        assert_eq!(
            about("Renames files. Port of Vencord's AnonymiseFileNames."),
            "Renames files."
        );
        assert_eq!(
            about("Port of Vencord's Moyai."),
            "Port of Vencord's Moyai."
        );
        assert_eq!(
            about("A Port of call. Then more. And more"),
            "A Port of call. Then more. And more"
        );
    }
}
