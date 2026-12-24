//! Connected Apps, as Discord's settings have it under Games & Apps: the
//! accounts on other services linked to this one, with a grid to link more,
//! then the apps it authorized; and what their buttons do. See "Connected
//! Apps" in docs/discord/people.md.

use iced::{
    Alignment, Element, Length,
    widget::{Space, column, container, row, text},
};
use yapfast_core::i18n::{self, tr};
use yapfast_core::{
    application::{Action, account_key},
    chat::{ADDABLE_SERVICES, AuthorizedApp, LinkedAccount, service_colour, service_name},
};

use crate::settings::{Event, Page, Settings};
use crate::{
    app::Message,
    controls::{Kind, action},
    ctx::Cx,
    fonts::{BOLD, SEMIBOLD},
    form::{self, switch},
    look::Look,
    pictures::Icon,
};

/// The search field over the authorized apps.
const SEARCH: &str = "settings-apps-search";
/// A service's tile in the grid, and in a linked account's card.
const TILE: f32 = 44.0;
const CARD_TILE: f32 = 32.0;

/// What the page keeps of its own: the search, the app opened to show
/// what it may do, and the account or app whose unlinking or
/// deauthorizing asks to be sure.
#[derive(Default)]
pub struct AppsView {
    pub search: String,
    pub expanded: Option<String>,
    /// A linked account's [`account_key`] or an app's id.
    pub confirming: Option<String>,
}

#[derive(Clone, Debug)]
pub enum AppsEvent {
    Link(String),
    Remove {
        kind: String,
        id: String,
    },
    OnProfile {
        kind: String,
        id: String,
        on: bool,
    },
    Activity {
        kind: String,
        id: String,
        on: bool,
    },
    Search(String),
    Expand(String),
    /// Ask to be sure before unlinking the account or deauthorizing the
    /// app with this key, as Discord's client does; or, with none, don't.
    Confirm(Option<String>),
    Deauthorize(String),
    Retry,
    Open(String),
}

fn message(event: AppsEvent) -> Message {
    crate::app::settings(Event::Apps(event))
}

impl Settings {
    pub(in crate::settings) fn apps_event(&mut self, event: AppsEvent, cx: &mut Cx<'_>) {
        let action = match event {
            AppsEvent::Link(kind) => Action::LinkAccount(kind),
            AppsEvent::Remove { kind, id } => {
                self.apps.confirming = None;
                Action::RemoveLinkedAccount { kind, id }
            }
            AppsEvent::OnProfile { kind, id, on } => Action::SetLinkedAccount {
                kind,
                id,
                on_profile: Some(on),
                show_activity: None,
            },
            AppsEvent::Activity { kind, id, on } => Action::SetLinkedAccount {
                kind,
                id,
                on_profile: None,
                show_activity: Some(on),
            },
            AppsEvent::Search(search) => {
                self.apps.search = search;
                return;
            }
            AppsEvent::Expand(id) => {
                self.apps.expanded = (self.apps.expanded.as_ref() != Some(&id)).then_some(id);
                return;
            }
            AppsEvent::Confirm(key) => {
                self.apps.confirming = key;
                return;
            }
            AppsEvent::Deauthorize(id) => {
                self.apps.confirming = None;
                Action::Deauthorize(id)
            }
            AppsEvent::Retry => Action::LoadConnectedApps,
            AppsEvent::Open(url) => {
                crate::browser::open(&url);
                return;
            }
        };
        cx.dispatch(action);
    }
}

/// A service's mark on its brand colour, with initials for unknown services.
fn tile<'a>(look: Look<'_>, kind: &str, side: f32) -> Element<'a, Message> {
    let icon = Icon::for_connection(kind);
    let face: Element<'a, Message> = if icon == Icon::Chain {
        let initials: String = service_name(kind)
            .split([' ', '.'])
            .filter_map(|word| word.chars().next())
            .take(2)
            .collect();
        text(initials)
            .size(side * 0.36)
            .font(BOLD)
            .color(iced::Color::WHITE)
            .into()
    } else {
        look.glyph(icon, (side * 0.55).round() as u32, iced::Color::WHITE)
            .into()
    };
    let [r, g, b] = {
        let colour = service_colour(kind);
        [(colour >> 16) as u8, (colour >> 8) as u8, colour as u8]
    };
    let ground = iced::Color::from_rgb8(r, g, b);
    container(face)
        .center_x(side)
        .center_y(side)
        .style(move |_| crate::style::rounded(ground, side * 0.25))
        .into()
}

impl<'a> Page<'a> {
    /// Two cards: Connections, with what they're for, the services to
    /// link and the accounts linked, a row each; and the authorized apps
    /// under their search.
    pub(in crate::settings) fn connected_apps_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let page = &self.cx.state.connected_apps;
        let mut about = column![form::note(
            theme,
            tr("These are accounts from other platforms. Connecting them here can unlock new features on Discord, like the ability to share what you're currently listening to, get paid safely and securely, and more."),
        )]
        .spacing(form::TIGHT);
        if let Some(error) = page.error.as_deref() {
            about = about.push(
                row![
                    container(form::error(theme, error)).width(Length::Fill),
                    action(
                        theme,
                        tr("Try again"),
                        Kind::Plain,
                        Some(message(AppsEvent::Retry))
                    )
                    .small()
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        }
        let mut add = column![
            text(tr("Add a new connection"))
                .size(14)
                .font(SEMIBOLD)
                .color(theme.text),
            self.service_grid(),
        ]
        .spacing(form::TIGHT);
        if let Some(kind) = page.linked_in_browser.as_deref() {
            add = add.push(form::note(
                theme,
                i18n::fill(tr("Finish linking {} in your browser, signed in to Discord there. It shows here once Discord has it."), &[&(service_name(kind))]),
            ));
        }
        let mut connections = form::section(tr("Connections"))
            .push(form::padded(about))
            .push(form::padded(add));
        if page.loading && page.accounts.is_empty() && page.apps.is_empty() {
            connections = connections.push(form::padded(form::note(theme, tr("Loading..."))));
            return form::sections(connections.view(look));
        }
        if page.accounts.is_empty() {
            connections = connections.push(form::padded(
                column![
                    text(tr("No Connections"))
                        .size(15)
                        .font(SEMIBOLD)
                        .color(theme.text),
                    form::note(
                        theme,
                        tr("Connect your accounts to unlock special Discord integrations")
                    ),
                ]
                .spacing(4),
            ));
        }
        for account in &page.accounts {
            connections = connections.push(self.account_card(account));
        }
        let mut apps_card = form::section(tr("Authorized apps")).push(form::padded(
            column![
                form::note(
                    theme,
                    tr("These include third-party services you've given permission to access your Discord account. You can review what each app can do and revoke access anytime."),
                ),
                form::field(theme, SEARCH, tr("Search installed apps"), &self.s.apps.search)
                    .on_input(|search| message(AppsEvent::Search(search))),
            ]
            .spacing(form::GAP),
        ));
        let search = self.s.apps.search.trim().to_lowercase();
        let apps: Vec<&AuthorizedApp> = page
            .apps
            .iter()
            .filter(|app| search.is_empty() || app.name.to_lowercase().contains(&search))
            .collect();
        if apps.is_empty() {
            apps_card = apps_card.push(form::padded(form::note(
                theme,
                if page.apps.is_empty() {
                    tr("You haven't authorized any apps.")
                } else {
                    tr("No apps match your search.")
                },
            )));
        }
        for app in apps {
            apps_card = apps_card.push(self.app_card(app));
        }
        form::sections(
            connections
                .view(look)
                .into_iter()
                .chain(apps_card.view(look)),
        )
    }

    /// The services to link, as Discord's client lays them out, those
    /// already linked last, each naming itself under the pointer.
    fn service_grid(self) -> Element<'a, Message> {
        let page = &self.cx.state.connected_apps;
        let linking = page.linking.as_deref();
        let mut kinds: Vec<&str> = ADDABLE_SERVICES.to_vec();
        kinds.sort_by_key(|kind| page.accounts.iter().any(|account| account.kind == *kind));
        let mut grid = row![].spacing(8);
        for kind in kinds {
            let ask = linking
                .is_none()
                .then(|| message(AppsEvent::Link(kind.to_owned())));
            let face = container(tile(self.cx.look, kind, TILE)).padding(4);
            grid = grid.push(
                self.cx
                    .look
                    .face_button(face, TILE + 8.0, service_name(kind), ask),
            );
        }
        grid.wrap().vertical_spacing(8).into()
    }

    fn account_card(self, account: &'a LinkedAccount) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let busy = self
            .cx
            .state
            .connected_apps
            .busy
            .contains(&account_key(&account.kind, &account.id));
        let (kind, id) = (account.kind.clone(), account.id.clone());
        let key = account_key(&account.kind, &account.id);
        let confirming = self.s.apps.confirming.as_deref() == Some(key.as_str());
        let remove = (!busy && !confirming).then(|| message(AppsEvent::Confirm(Some(key))));
        let mut name = row![
            self.cx.cover(
                crate::privacy::Detail::Profiles,
                text(account.name.as_str())
                    .size(16)
                    .font(SEMIBOLD)
                    .color(theme.text)
                    .wrapping(text::Wrapping::None)
            )
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        if account.verified {
            name = name.push(self.cx.look.glyph(Icon::Check, 14, theme.secondary));
        }
        let head = row![
            tile(self.cx.look, &account.kind, CARD_TILE),
            column![
                container(name).width(Length::Fill).clip(true),
                text(service_name(&account.kind))
                    .size(13)
                    .color(theme.secondary)
            ]
            .spacing(2)
            .width(Length::Fill),
            self.cx
                .look
                .icon_button(Icon::X, tr("Disconnect"), remove)
                .size(28.0, 16),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        let mut body = column![head].spacing(12);
        if confirming {
            let service = service_name(&account.kind);
            let unlink = (!busy).then(|| {
                message(AppsEvent::Remove {
                    kind: kind.clone(),
                    id: id.clone(),
                })
            });
            body = body.push(self.confirm(
                i18n::fill(tr("Unlink {}"), &[&service]),
                i18n::fill(tr("You will no longer be able to access features of the \"{}\" connection on your Discord account. You will also be removed from servers that require it."), &[&service]),
                tr("Unlink"),
                unlink,
            ));
        }
        if account.revoked {
            body = body.push(form::error(
                theme,
                tr("Discord no longer trusts this link. Remove it and link the account again."),
            ));
        }
        let profile = {
            let (kind, id, on) = (kind.clone(), id.clone(), !account.on_profile);
            (!busy).then(|| message(AppsEvent::OnProfile { kind, id, on }))
        };
        body = body
            .push(switch(tr("Display on profile"), account.on_profile, profile).view(self.cx.look));
        if account.has_activity {
            let status = (!busy).then(|| {
                message(AppsEvent::Activity {
                    kind,
                    id,
                    on: !account.show_activity,
                })
            });
            body = body.push(
                switch(
                    i18n::fill(
                        tr("Display {} as your status"),
                        &[&(service_name(&account.kind))],
                    ),
                    account.show_activity,
                    status,
                )
                .view(self.cx.look),
            );
        }
        form::padded(body)
    }

    fn app_card(self, app: &'a AuthorizedApp) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let expanded = self.s.apps.expanded.as_deref() == Some(app.id.as_str());
        let busy = self.cx.state.connected_apps.busy.contains(&app.id);
        let confirming = self.s.apps.confirming.as_deref() == Some(app.id.as_str());
        let authorized = yapfast_core::clock::day(app.authorized_ms / 1000);
        let head = row![
            self.cx
                .avatar(app.icon.as_deref(), &app.name, 40.0, 12.0, 1.0),
            column![
                text(app.name.as_str())
                    .size(16)
                    .font(SEMIBOLD)
                    .color(theme.text)
                    .wrapping(text::Wrapping::None),
                text(i18n::fill(tr("Authorized on {}"), &[&authorized]))
                    .size(13)
                    .color(theme.secondary)
            ]
            .spacing(2)
            .width(Length::Fill),
            self.cx
                .look
                .icon_button(
                    if expanded {
                        Icon::ChevronDown
                    } else {
                        Icon::Ellipsis
                    },
                    if expanded { tr("Less") } else { tr("More") },
                    message(AppsEvent::Expand(app.id.clone())),
                )
                .size(32.0, 18),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        let mut body = column![head].spacing(12);
        if expanded {
            if !app.description.is_empty() {
                body = body.push(form::heading(theme, tr("About")));
                body = body.push(text(app.description.as_str()).size(14).color(theme.text));
            }
            let mut links = row![].spacing(8);
            for (label, url) in [
                (tr("Terms of Service"), app.terms_url.as_ref()),
                (tr("Privacy Policy"), app.privacy_url.as_ref()),
            ] {
                if let Some(url) = url {
                    links = links.push(
                        action(
                            theme,
                            label,
                            Kind::Ghost,
                            Some(message(AppsEvent::Open(url.clone()))),
                        )
                        .small(),
                    );
                }
            }
            if app.terms_url.is_some() || app.privacy_url.is_some() {
                body = body.push(links);
            }
            let count = app.permissions.len();
            body = body.push(form::heading(
                theme,
                i18n::trn(
                    "Permissions: {n} permission enabled",
                    "Permissions: {n} permissions enabled",
                    count,
                ),
            ));
            let mut permissions = column![].spacing(6);
            for permission in &app.permissions {
                permissions = permissions.push(
                    row![
                        self.cx.look.glyph(Icon::Check, 14, theme.secondary),
                        text(permission.as_str()).size(14).color(theme.text)
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
            }
            body = body.push(permissions);
            body = body.push(row![
                Space::new().width(Length::Fill),
                action(
                    theme,
                    if busy {
                        tr("Deauthorizing...")
                    } else {
                        tr("Deauthorize")
                    },
                    Kind::Danger,
                    (!busy && !confirming)
                        .then(|| message(AppsEvent::Confirm(Some(app.id.clone())))),
                )
                .small()
            ]);
            if confirming {
                body = body.push(self.confirm(
                    tr("Deauthorize Application").to_owned(),
                    i18n::fill(
                        tr("This action will remove the link between your Discord account and {}"),
                        &[&app.name],
                    ),
                    tr("Deauthorize"),
                    (!busy).then(|| message(AppsEvent::Deauthorize(app.id.clone()))),
                ));
            }
        }
        form::padded(body)
    }

    /// The question Discord's client asks before unlinking or
    /// deauthorizing, in the card: its title, what it means, Cancel and
    /// the red button that does it.
    fn confirm(
        self,
        title: String,
        words: String,
        label: &'static str,
        sure: Option<Message>,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        column![
            text(title).size(16).font(SEMIBOLD).color(theme.text),
            form::note(theme, words),
            row![
                Space::new().width(Length::Fill),
                action(
                    theme,
                    tr("Cancel"),
                    Kind::Ghost,
                    Some(message(AppsEvent::Confirm(None)))
                )
                .small(),
                action(theme, label, Kind::Danger, sure).small(),
            ]
            .spacing(8),
        ]
        .spacing(8)
        .into()
    }
}
