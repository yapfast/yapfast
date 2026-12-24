//! Discord Server Discovery screen: category tabs, search field, and public
//! server cards with icons, splashes, member counts, and Join/Joined actions.

use iced::{
    Alignment, ContentFit, Element, Length, Padding, Task,
    widget::{
        Space, column, container, image, operation, row, scrollable::AbsoluteOffset, text, tooltip,
    },
};
use yapfast_core::i18n::{self, later, tr};
use yapfast_core::{application::Action, chat::DiscoverableServer, discord};

use crate::{
    app::{App, Message},
    controls::{self, Kind, action},
    ctx::Ctx,
    elide::elide,
    fonts::{BOLD, MEDIUM, SEMIBOLD},
    pictures::Icon,
    style::{rounded, scrollbar},
    sync::Scroll,
    widgets::{Rows, scroll_view},
};

pub const SEARCH_FIELD: &str = "discover-search";
const LIST: &str = "discover-servers";
const CARD_HEIGHT: f32 = 242.0;
const GAP: f32 = 12.0;
const ROW: f32 = CARD_HEIGHT + GAP;

const CATEGORIES: [(u32, &str); 6] = [
    (0, later("All")),
    (1, later("Gaming")),
    (2, later("Music")),
    (3, later("Entertainment")),
    (5, later("Science & Tech")),
    (6, later("Education")),
];

#[derive(Clone, Debug)]
pub enum Event {
    Category(u32),
    Query(String),
    Search,
    More,
    Open(String),
    Scrolled(Scroll),
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let reset = match &event {
        Event::Search => true,
        Event::Category(category) => app
            .client
            .state()
            .discover
            .as_ref()
            .is_some_and(|discover| {
                discover.category != *category || discover.loading || discover.guilds.is_empty()
            }),
        _ => false,
    };
    let act = match event {
        Event::Category(category) => Action::DiscoverCategory(category),
        Event::Query(query) => Action::DiscoverQuery(query),
        Event::Search => Action::DiscoverSearch,
        Event::More => Action::DiscoverMore,
        Event::Open(id) => Action::OpenDiscoveredServer(id),
        Event::Scrolled(scroll) => {
            app.friends.discover_scroll = Some(scroll);
            sync_pictures(app);
            return app.ask();
        }
    };
    app.client.dispatch(act);
    if reset {
        app.friends.discover_scroll = None;
        return Task::batch([
            operation::scroll_to(
                LIST,
                AbsoluteOffset {
                    x: None,
                    y: Some(0.0),
                },
            ),
            app.sync(),
        ]);
    }
    app.sync()
}

pub fn columns(width: f32) -> usize {
    if width >= 1040.0 { 2 } else { 1 }
}

/// Use the same range for building rows and asking for their pictures.
fn visible_rows(ctx: Ctx<'_>, count: usize) -> (usize, std::ops::Range<usize>) {
    let columns = columns(ctx.look.window.width);
    let rows = count.div_ceil(columns);
    let scroll = ctx
        .friends
        .discover_scroll
        .unwrap_or(Scroll::new(ctx.look.window.height));
    let (first, last) = scroll.within(rows as f32 * ROW).range(rows, ROW, 0.0);
    (columns, first..last)
}

pub fn pictures(ctx: Ctx<'_>) -> impl Iterator<Item = &str> {
    ctx.state.discover.iter().flat_map(move |discover| {
        let (columns, rows) = visible_rows(ctx, discover.guilds.len());
        let len = discover.guilds.len();
        discover.guilds[(rows.start * columns).min(len)..(rows.end * columns).min(len)]
            .iter()
            .flat_map(|guild| guild.icon.iter().chain(&guild.splash).map(String::as_str))
    })
}

/// Release Discovery pictures that left the viewport, or all of them when
/// leaving the directory. Another visible view may share a server icon.
pub fn sync_pictures(app: &mut App) {
    let showing =
        crate::friends::dm_screen(app) == Some(yapfast_core::application::DmScreen::Discover);
    if !showing {
        app.friends.discover_scroll = None;
        if app.friends.discover_pictures.is_empty() {
            return;
        }
    } else {
        let current = &app.friends.discover_pictures;
        let mut count = 0;
        let same = pictures(app.ctx()).all(|url| {
            count += 1;
            current.contains(url)
        });
        if same && count == current.len() {
            return;
        }
    }
    let mut previous = std::mem::take(&mut app.friends.discover_pictures);
    if showing {
        app.friends.discover_pictures = pictures(app.ctx())
            .map(|url| previous.take(url).unwrap_or_else(|| url.to_owned()))
            .collect();
    }
    if !previous.is_empty() {
        let shown = app.pictures_shown(false);
        let gone = previous
            .into_iter()
            .filter(|url| !shown.contains(url))
            .collect();
        app.client.dispatch(Action::ReleasePictures(gone));
        app.win.pictures.prune();
    }
}

pub fn view<'a>(ctx: Ctx<'a>) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let Some(discover) = ctx.state.discover.as_ref() else {
        return container(
            text(tr("Loading discoverable servers..."))
                .size(14)
                .color(theme.muted),
        )
        .padding(24)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    };

    let search_field = controls::field(
        theme,
        SEARCH_FIELD,
        tr("Explore communities"),
        &discover.query,
        false,
        true,
    )
    .size(15)
    .padding([8, 12])
    .on_input(|q| Message::Discover(Event::Query(q)))
    .on_submit(Message::Discover(Event::Search));

    let search_row = row![
        container(search_field).width(Length::Fill),
        action(
            theme,
            tr("Search"),
            Kind::Primary,
            (!discover.loading).then_some(Message::Discover(Event::Search)),
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut cats = row![].spacing(6).align_y(Alignment::Center);
    for (id, label) in CATEGORIES {
        let active = discover.category == id;
        cats = cats.push(action(
            theme,
            tr(label),
            if active { Kind::Primary } else { Kind::Plain },
            Some(Message::Discover(Event::Category(id))),
        ));
    }

    let mut list = column![].spacing(12);
    if let Some(error) = &discover.error {
        list = list.push(crate::form::error(theme, error.as_str()));
    }
    if discover.loading && discover.guilds.is_empty() {
        list = list.push(
            container(
                text(tr("Loading public servers..."))
                    .size(14)
                    .color(theme.muted),
            )
            .padding([24, 0]),
        );
    } else if !discover.loading && discover.guilds.is_empty() && discover.error.is_none() {
        list = list.push(
            container(
                text(tr("No servers matched your search."))
                    .size(14)
                    .color(theme.muted),
            )
            .padding([24, 0]),
        );
    } else {
        let (columns, visible) = visible_rows(ctx, discover.guilds.len());
        let height = (discover.guilds.len().div_ceil(columns) as f32 * ROW - GAP).max(0.0);
        let mut rows = Rows::new(height);
        for index in visible {
            let start = index * columns;
            let guilds = &discover.guilds[start..(start + columns).min(discover.guilds.len())];
            let mut cards = row![].spacing(GAP);
            for guild in guilds {
                cards = cards.push(server_card(ctx, guild));
            }
            if guilds.len() < columns {
                cards = cards.push(Space::new().width(Length::Fill));
            }
            rows.push(
                crate::app::key(&guilds[0].id),
                index as f32 * ROW,
                CARD_HEIGHT,
                cards,
            );
        }
        list = list.push(rows);
        if (discover.guilds.len() as u64) < discover.total {
            list = list.push(
                container(action(
                    theme,
                    if discover.loading {
                        tr("Loading...")
                    } else {
                        tr("Load more servers")
                    },
                    Kind::Plain,
                    (!discover.loading).then_some(Message::Discover(Event::More)),
                ))
                .padding(Padding::ZERO.top(4)),
            );
        }
    }

    let list = scroll_view(list)
        .id(iced::widget::Id::new(LIST))
        .on_vertical_viewport(|offset, height| {
            Message::Discover(Event::Scrolled(Scroll { offset, height }))
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .style(scrollbar(theme));
    column![search_row, cats, list]
        .spacing(14)
        .padding(20)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn server_card<'a>(ctx: Ctx<'a>, guild: &'a DiscoverableServer) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let joined = ctx
        .state
        .servers
        .iter()
        .any(|server| server.id == discord::server_id(&guild.id));

    let banner: Element<'a, Message> = match guild
        .splash
        .as_deref()
        .and_then(|url| ctx.picture(url, 420, 110, true))
    {
        Some(handle) => image(handle)
            .width(Length::Fill)
            .height(100)
            .content_fit(ContentFit::Cover)
            .into(),
        None => container(Space::new().width(Length::Fill).height(100))
            .style(move |_| container::Style {
                background: Some(theme.raised.into()),
                ..Default::default()
            })
            .into(),
    };

    let icon: Element<'a, Message> = match guild
        .icon
        .as_deref()
        .and_then(|url| ctx.picture(url, 44, 44, true))
    {
        Some(handle) => crate::widgets::Pic::new(handle, iced::Size::new(44.0, 44.0))
            .radius(12.0)
            .into(),
        None => container(
            text(crate::pictures::initials(&guild.name))
                .size(15)
                .font(SEMIBOLD)
                .color(theme.text),
        )
        .width(44)
        .height(44)
        .center_x(44)
        .center_y(44)
        .style(move |_| rounded(theme.raised, 12))
        .into(),
    };

    let mut title_row = row![
        elide(guild.name.as_str())
            .size(15)
            .font(BOLD)
            .color(theme.text)
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if guild.verified || guild.partnered {
        title_row = title_row.push(ctx.look.glyph(Icon::Verified, 14, theme.live));
    }

    let stats = row![
        container(Space::new().width(8).height(8)).style(move |_| rounded(theme.live, 4)),
        text(i18n::fill(tr("{} Online"), &[&guild.online]))
            .size(12)
            .font(MEDIUM)
            .color(theme.muted),
        Space::new().width(8),
        container(Space::new().width(8).height(8)).style(move |_| rounded(theme.faint, 4)),
        text(i18n::fill(tr("{} Members"), &[&guild.members]))
            .size(12)
            .font(MEDIUM)
            .color(theme.muted),
    ]
    .spacing(5)
    .align_y(Alignment::Center);

    let mut details = column![
        row![
            icon,
            column![title_row, stats].spacing(4).width(Length::Fill),
            action(
                theme,
                if joined { tr("Open") } else { tr("Join") },
                if joined { Kind::Plain } else { Kind::Success },
                Some(Message::Discover(Event::Open(guild.id.clone()))),
            ),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    ]
    .spacing(8)
    .padding(14);

    if !guild.description.is_empty() {
        let description = container(
            text(guild.description.as_str())
                .size(13)
                .color(theme.secondary),
        )
        .height(Length::Fill)
        .clip(true);
        details = details.push(tooltip(
            description,
            controls::tip_wrap(theme, text(guild.description.as_str()).width(320)),
            tooltip::Position::Top,
        ));
    }

    container(column![banner, details])
        .width(Length::Fill)
        .height(CARD_HEIGHT)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(theme.panel.into()),
            border: iced::Border {
                color: theme.line,
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        })
        .into()
}
