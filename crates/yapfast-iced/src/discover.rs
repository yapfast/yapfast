//! Discord Server Discovery screen: category tabs, search field, and public
//! server cards with icons, splashes, member counts, and Join/Joined actions.

use iced::{
    Alignment, Element, Length, Padding, Task,
    widget::{Space, column, container, row, text},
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
    widgets::scroll_view,
};

pub const SEARCH_FIELD: &str = "discover-search";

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
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let act = match event {
        Event::Category(category) => Action::DiscoverCategory(category),
        Event::Query(query) => Action::DiscoverQuery(query),
        Event::Search => Action::DiscoverSearch,
        Event::More => Action::DiscoverMore,
        Event::Open(id) => Action::OpenDiscoveredServer(id),
    };
    app.client.dispatch(act);
    app.sync()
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
        // Two cards per row when wide enough, otherwise one column.
        let wide = ctx.look.window.width >= 1040.0;
        if wide {
            for pair in discover.guilds.chunks(2) {
                let mut r = row![].spacing(12);
                for guild in pair {
                    r = r.push(container(server_card(ctx, guild)).width(Length::FillPortion(1)));
                }
                if pair.len() == 1 {
                    r = r.push(Space::new().width(Length::FillPortion(1)));
                }
                list = list.push(r);
            }
        } else {
            for guild in &discover.guilds {
                list = list.push(server_card(ctx, guild));
            }
        }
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

    let body = column![search_row, cats, list]
        .spacing(14)
        .padding(20)
        .width(Length::Fill);

    scroll_view(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(scrollbar(theme))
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
        Some(handle) => container(crate::widgets::Pic::new(
            handle,
            iced::Size::new(420.0, 100.0),
        ))
        .width(Length::Fill)
        .height(100)
        .clip(true)
        .into(),
        None => container(Space::new().width(Length::Fill).height(64))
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
        details = details.push(
            text(guild.description.as_str())
                .size(13)
                .color(theme.secondary),
        );
    }

    container(column![banner, details])
        .width(Length::Fill)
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
